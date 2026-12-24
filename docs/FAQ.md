# FAQ

Les questions qui reviennent sur le terrain. L'installation pas à pas est dans
[INSTALLATION.md](INSTALLATION.md).

- [Cartes DeckLink](#cartes-decklink)
  - [Quelles cartes sont prises en charge ?](#quelles-cartes-sont-prises-en-charge-)
  - [Ma carte n'apparaît pas dans Système › Cartes vidéo](#ma-carte-napparaît-pas-dans-système--cartes-vidéo)
  - [Firmware à mettre à jour (PLEASE_UPDATE)](#firmware-à-mettre-à-jour-please_update)
  - [Le pilote est installé mais le Core ne voit rien](#le-pilote-est-installé-mais-le-core-ne-voit-rien)
  - [Le module blackmagic_io ne se charge pas](#le-module-blackmagic_io-ne-se-charge-pas)
  - [Dans une VM Proxmox](#dans-une-vm-proxmox)
- [PTP : pertes de paquets au démarrage](#ptp--pertes-de-paquets-au-démarrage)
  - [PTP seul : le NTP ne règle plus l'heure](#ptp-seul--le-ntp-ne-règle-plus-lheure)
  - [Le 2110 coupe toutes les 10 à 12 secondes pendant la stabilisation](#le-2110-coupe-toutes-les-10-à-12-secondes-pendant-la-stabilisation)
- [ST 2110 : l'image envoyée saute sur le récepteur](#st-2110--limage-envoyée-saute-sur-le-récepteur)
  - [Combien de flux reçus tient une carte ?](#combien-de-flux-reçus-tient-une-carte-)
- [Machine virtuelle : AVX2 absent](#machine-virtuelle--avx2-absent)
- [DPDK dans une VM](#dpdk-dans-une-vm)
- [Plugins : dépôt GitHub privé](#plugins--dépôt-github-privé)
- [Probe : erreurs TR 101 290 sur un flux UDP](#probe--erreurs-tr-101-290-sur-un-flux-udp)
- [SRT : lire l'état du lien](#srt--lire-létat-du-lien)
- [Routage : une source « en veille », une sortie arrêtée](#routage--une-source--en-veille--une-sortie-arrêtée)

## Cartes DeckLink

### Quelles cartes sont prises en charge ?

Toutes les DeckLink que le pilote Blackmagic Desktop Video voit : le Core passe par la bibliothèque
de Blackmagic (SDK 12), il ne parle pas à la carte lui-même. Pour huit modèles, Système › Cartes vidéo
dessine la plaque arrière avec ses vrais connecteurs : DeckLink Quad 2, 8K Pro, Duo 2, SDI 4K, Mini
Monitor, Mini Monitor 4K, Mini Recorder et Mini Recorder 4K. Les autres s'affichent avec une plaque
générique, un connecteur par entrée ou sortie que le pilote annonce, et fonctionnent de la même
façon.

En capture, le Core prend les formats jusqu'à l'UHD 2160p. Le DCI 4K et le 8K ne sont pas pris en
charge, même sur une 8K Pro.

### Ma carte n'apparaît pas dans Système › Cartes vidéo

Système › Cartes vidéo (un onglet en bas par carte, avec sa référence et le bilan des REF) fait le diagnostic toute seule : quand une carte est là mais invisible, un encadré
dit pourquoi et donne les commandes. Les causes, dans l'ordre où le Core les cherche :

| Ce que le Core voit | Cause | Voir |
| --- | --- | --- |
| La carte répond, son firmware dit `PLEASE_UPDATE` | Firmware plus ancien que le pilote | [Firmware à mettre à jour](#firmware-à-mettre-à-jour-please_update) |
| `/dev/blackmagic/io*` existe, la bibliothèque ne répond pas | Pilote installé après le démarrage du Core | [Le pilote est installé…](#le-pilote-est-installé-mais-le-core-ne-voit-rien) |
| La carte est sur le bus PCI, pas de `/dev/blackmagic` | Module du pilote non chargé | [Le module blackmagic_io…](#le-module-blackmagic_io-ne-se-charge-pas) |
| Rien sur le bus PCI | Carte pas passée à la VM, mal enfichée ou pas alimentée | [Dans une VM Proxmox](#dans-une-vm-proxmox) |

Le diagnostic est refait toutes les 30 s tant que la page est ouverte.

Pour vérifier à la main, en SSH :

```bash
lspci -d bdbd:                          # la carte sur le bus PCI (0xbdbd : Blackmagic)
lsmod | grep blackmagic                 # le module du pilote
ls /dev/blackmagic/                     # io0, io1… : un par sous-appareil
BlackmagicFirmwareUpdater status        # l'état du firmware de chaque carte
```

### Firmware à mettre à jour (PLEASE_UPDATE)

Chaque version de Desktop Video attend un firmware précis. Quand la carte a un firmware plus ancien,
`BlackmagicFirmwareUpdater status` l'indique :

```
0:	/dev/blackmagic/io0 [DeckLink 8K Pro]	0x65	PLEASE_UPDATE
```

Le module est chargé et `/dev/blackmagic/io0` existe, mais la bibliothèque ne liste pas la carte :
rien n'apparaît dans le Core. Pour la mettre à jour :

```bash
sudo BlackmagicFirmwareUpdater update 0
sudo BlackmagicFirmwareUpdater status   # recommencer avec chaque indice encore en PLEASE_UPDATE
```

Une carte à plusieurs sous-appareils (la 8K Pro en montre quatre, `io0` à `io3`) n'a souvent besoin
que d'une mise à jour : regardez à nouveau `status` avant de lancer les suivantes.

Puis **éteignez complètement** le serveur et rallumez-le. Un redémarrage ne suffit pas : la carte
ne recharge son firmware qu'à la mise sous tension. Dans une VM, c'est **l'hôte physique** qu'il
faut éteindre : arrêter la VM ne coupe pas l'alimentation de la carte. Au démarrage, le Core voit la
carte.

L'installateur fait la même vérification : il le signale à la fin de l'installation (ou par un
avertissement, sans écran).

### Le pilote est installé mais le Core ne voit rien

Le Core charge la bibliothèque Blackmagic une seule fois, à son démarrage. Si Desktop Video a été
installé ou mis à jour pendant que le Core tournait, il ne la voit pas :

```bash
sudo systemctl restart strata-core
```

### Le module blackmagic_io ne se charge pas

La carte est sur le bus PCI mais `/dev/blackmagic` n'existe pas.

- **Secure Boot actif** : DKMS signe le module avec la clé MOK du serveur. Au redémarrage qui suit
  l'installation du pilote, un écran bleu « Perform MOK management » demande de l'enrôler (*Enroll
  MOK*, puis le mot de passe demandé à l'installation, s'il y en a eu un). Si cet écran est passé,
  le module est refusé : `sudo mokutil --import /var/lib/shim-signed/mok/MOK.der` remet la demande
  pour le prochain démarrage. `mokutil --sb-state` dit si Secure Boot est actif ;
  `sudo dmesg | grep -i blackmagic` montre le refus. Autre solution : désactiver Secure Boot dans
  l'UEFI.
- **Après une mise à jour du noyau** : DKMS reconstruit le module, sauf si les en-têtes du nouveau
  noyau manquent. Réinstallez Desktop Video (relancez l'installateur), ou
  `sudo apt install linux-headers-$(uname -r)` puis `sudo dkms autoinstall`.
- Pour le charger à la main : `sudo modprobe blackmagic_io`.

### Dans une VM Proxmox

La carte doit être donnée à la VM en **PCI passthrough** : *Hardware › Add › PCI Device*, la
DeckLink, cases **All Functions** et **PCI-Express** cochées, machine `q35`. IOMMU doit être actif
sur l'hôte (`intel_iommu=on iommu=pt` ou `amd_iommu=on`). Le pilote Desktop Video s'installe dans la
VM, pas sur l'hôte. Le tableau complet des réglages d'une VM est dans
[INSTALLATION.md](INSTALLATION.md#dans-une-machine-virtuelle-proxmox-vmware).

Si `lspci -d bdbd:` ne montre rien dans la VM, la carte n'est pas passée. Sur l'hôte, `lspci -nn | grep
-i blackmagic` doit la montrer, et `lspci -k` doit dire qu'elle est tenue par `vfio-pci`.

Pour une mise à jour du firmware, rappel : éteindre l'**hôte**, pas seulement la VM.

## PTP : pertes de paquets au démarrage

Les flux 2110 cadencent leurs paquets sur l'heure du système. Avant le Core 0.5.88, chrony suivait
l'horloge de la carte réseau dès le démarrage de ptp4l, même quand celle-ci n'était pas encore calée
sur le grandmaster. L'heure du système faisait alors un saut, puis rattrapait l'écart en accélérant
de quelques pour cent. Pendant une à deux minutes, les flux perdaient des paquets.

Depuis 0.5.88, un service `strata-phc2sys` attend que ptp4l soit synchronisé avant de donner l'heure
PTP à chrony. **Relancez l'installateur** (mise à jour) pour qu'il pose ce service ; sans lui, le
Core garde l'ancien réglage. La page Système › Synchro montre le fichier `/etc/strata/phc2sys.env`
quand il est en place. En DPDK, quand le port PTP est un port média, ni ptp4l ni phc2sys : MTL tient
le PTP et le Core donne son heure à chrony (même ligne SHM2) une fois calé ; voir
[INSTALLATION.md](INSTALLATION.md#st-2110-avec-une-intel-e810).

Si les pertes continuent, en SSH :

```bash
systemctl status strata-ptp4l strata-phc2sys
chronyc sources -v            # la ligne PTP (SHM2) doit être marquée « * »
chronyc tracking              # « System time » : quelques microsecondes une fois calé
journalctl -u chrony -b | grep -i -E "step|jump"
```

Un saut de l'heure du système au démarrage de la machine (avant le PTP) est normal ; un saut à
chaque démarrage de ptp4l ne l'est pas.

### PTP seul : le NTP ne règle plus l'heure

L'heure vient d'une seule source, réglée dans Synchro : **PTP seulement** ou **NTP seulement**.

Avec le PTP, les serveurs NTP sont seulement mesurés (`noselect` dans chrony). Ils servent à montrer
l'écart du grandmaster à la vraie heure, mais ne règlent jamais l'heure. Si le PTP est perdu, l'heure
continue sur sa lancée, comme celle des autres appareils du réseau : quelques ms de dérive en dix
minutes, sans saut au retour du grandmaster. Le bilan le signale. Si le PTP ne revient pas, passez la
source sur NTP. Pour une vraie redondance, prévoyez un second grandmaster : le PTP bascule seul.

Les serveurs NTP d'Ubuntu (le pool, ceux du DHCP) sont dans le fichier principal de chrony, hors de
portée du Core. **Relancez l'installateur** (mise à jour) : il fait lire à chrony le fichier de Strata
`/etc/chrony/strata-main.conf` (option `-f` dans `/etc/default/chrony`), sans ces serveurs, où l'heure
saute plutôt que de glisser au-delà de 0,5 s. La désinstallation rend le fichier d'Ubuntu. Sans cette
étape, le bilan affiche une information.

### Le 2110 coupe toutes les 10 à 12 secondes pendant la stabilisation

Chrony ne fait sauter l'heure qu'à ses trois premières mises à l'heure. Passé ce délai, si le PTP
arrive à plusieurs secondes de l'heure du système, chrony rattrape l'écart en la faisant glisser,
jusqu'à 8 % trop vite. Cela arrive quand chrony a d'abord pris l'heure du NTP, ou quand l'horloge de
la carte n'était pas encore en TAI. Les images reçues sont posées sur cette heure : leurs horodatages
s'en écartent d'une seconde toutes les 12 s environ, et le flux coupe à chaque fois, pendant des
minutes.

Depuis 0.5.90, quand ptp4l est calé et que l'heure du système est à plus d'une seconde du PTP, le
Core relance chrony, au plus une fois toutes les deux minutes. Relancé, chrony fait sauter l'heure
d'un coup : il n'y a plus qu'une coupure. Le journal du Core le note (`system clock … ms away from
PTP: chrony restarted`). Pour vérifier en SSH :

```bash
chronyc tracking | grep "System time"   # au-delà d'une seconde : chrony fait glisser l'heure
journalctl -u strata-core -b | grep "away from PTP"
```

## ST 2110 : l'image envoyée saute sur le récepteur

Un flux envoyé par le Core part à cadence fixe, sur la grille du PTP : chaque image a son créneau
(l'époque de MTL), l'horodatage RTP est celui de ce créneau, et il avance toujours du même pas. Si la
source (l'appli, ou le flux du serveur réglé) n'a pas d'image à temps, la dernière image est répétée
à son créneau ; jamais de rattrapage en rafale. Le SDP annonce ce que MTL envoie (`PM=2110BPM`,
`RANGE=NARROW`, `TP=2110TPN` par défaut).

En **Noyau** et **AF_XDP**, chaque paquet part d'un fil de MTL : le Core en demande un par flux
vidéo HD envoyé (au plus le débit du plus gros flux, 1 400 Mb/s au moins), sur les cœurs ordinaires.
Un seul fil pour plusieurs flux HD ne suit pas : le journal dit « frames fall behind: move sessions
off this scheduler » et les images sont jetées (Jetées). Tout flux envoyé part en permanence, du
noir sans source : supprimez ceux qui ne servent pas.

Pour un récepteur exigeant (mélangeur 2110…), préférez le mode **DPDK** : le cadencement y est fait
par la carte (étroit, « N »). En **Noyau** et **AF_XDP**, il est fait par le logiciel, et des
paquets peuvent partir groupés (la fenêtre du sender le rappelle).

Les compteurs de chaque flux envoyé, dans la fenêtre du sender (Retards, Sautés, Recalages ;
TRoffset, TRS, VRX, Jetées, Époque, Refusées pour la vidéo) et dans `/api/hardware/flows` (connecté
en administrateur, champ `io` de chaque flux) :

| Compteur | Monte quand |
|---|---|
| `sourceLate` | la source n'avait pas d'image à temps : la précédente est répétée (côté source, pas émission) |
| `missedSlots` | le Core a raté des créneaux (processeur trop chargé) : rien n'est rattrapé |
| `resyncs` | l'heure a sauté de plus d'une seconde (PTP recalé, chrony) |
| `mtlTx.dropped`, `mtlTx.epochDrop`, `mtlTx.epochOnward` | MTL a reçu une image trop tard (jetée, ou envoyée en retard) |
| `mtlTx.badTimestamp`, `mtlTx.troffsetMismatch` | horodatage refusé par MTL, départ décalé du TRoffset |

`mtlTx.troffsetUs`, `mtlTx.trsUs` et `mtlTx.vrx` donnent le cadencement appliqué (ST 2110-21). En
marche normale, seuls `sent` et, si la source hésite, `sourceLate` montent.

Pour mesurer sur le réseau, capturez le flux (en Noyau ou AF_XDP sur le port média ; en DPDK, le
port quitte le noyau : capturez sur un port miroir du switch) :

```bash
sudo tcpdump -i <port média> -j adapter_unsynced --time-stamp-precision=nano -c 200000 -w tx.pcap dst host 239.x.y.z
tshark -r tx.pcap -d udp.port==5004,rtp -T fields -e frame.time_epoch -e rtp.timestamp -e rtp.marker > tx.txt
```

L'horodatage RTP doit avancer d'un pas fixe à chaque image (90 kHz / cadence : 3 600 en 25p, 1 800
par trame en 1080i50), sans retour en arrière ni saut ; entre deux paquets marqués (fin d'image),
l'écart doit être une période d'image, régulier. Pour la conformité ST 2110-21 (N / NL / W, VRX,
CMAX), passez la capture dans EBU LIST.

### Combien de flux reçus tient une carte ?

Chaque patte d'un flux prend une file de la carte réseau : un flux reçu complet (vidéo, deux sons,
ANC) en 2022-7 prend 4 files par port. En DPDK, MTL ouvre ses files au démarrage, selon les flux
réglés (jusqu'à 64 par port, moins si la carte en a moins) ; en AF_XDP, autant que la carte a de
canaux (`ethtool -l <port>`). *Système › Réseau* montre, par port, les files prises et ouvertes et
combien de flux complets tiennent encore. Un flux ajouté au-delà le dit (redémarrer le Core pour
ouvrir plus de files) ; si c'est la carte qui n'en donne pas plus, la page le dit aussi.

## ST 2110 en AF_XDP : « MTL Manager »

En AF_XDP, MTL passe par MTL Manager, son démon root : il charge le programme XDP sur les ports
média et passe les sockets au Core. Il est livré avec le Core (`/usr/lib/strata/mtl-manager/`,
service `strata-mtl-manager`), et le Core le démarre avant d'ouvrir MTL ; dans les modes Noyau et
DPDK, il l'arrête (sinon MTL s'y relierait et lui confierait ses cœurs).

| Message | Que faire |
|---|---|
| *Le service MTL Manager n'est pas installé* | Mettre à jour le Core (Réglages › Mises à jour : les fichiers du système suivent), ou relancer l'installateur (`--update`) |
| *ne démarre pas* | `systemctl status strata-mtl-manager` ; `journalctl -u strata-mtl-manager` |
| *ne répond pas* | `journalctl -u strata-mtl-manager` ; `ls -l /run/imtl` (dossier `root:strata`, 0750) |
| *AF_XDP : voir journalctl -u strata-mtl-manager* | MTL Manager tourne mais a refusé le port (programme XDP, files de la carte) : son journal le dit ; puis redémarrer le Core |

`sudo xdp-loader status` (paquet `xdp-tools`) montre `mtl_dp_filter` et `xsk_def_prog` sur chaque
port média tenu en AF_XDP.

## Machine virtuelle : AVX2 absent

Avec le type de processeur par défaut de Proxmox (« kvm64 »), la VM ne voit ni AVX2 ni AVX-512.
MXL, MTL et les conversions d'images en ont besoin pour aller vite. Mettez le type **`host`**
(*Hardware › Processors › Type*, ou `qm set <id> --cpu host`), puis arrêtez complètement la VM et
redémarrez-la. `grep -o -w 'avx2\|avx512f' /proc/cpuinfo | sort -u` doit les montrer.

## DPDK dans une VM

La procédure complète est dans [INSTALLATION.md](INSTALLATION.md#dpdk-dans-une-vm-proxmox--sr-iov-recommandé) (SR-IOV, recommandé) ; la
carte entière en passthrough : [INSTALLATION.md](INSTALLATION.md#dpdk-dans-une-vm-proxmox).

| Symptôme | Cause | Que faire |
| --- | --- | --- |
| Console Proxmox : « qmp command 'set_password' failed … timeout » | QEMU fige la mémoire de la VM au démarrage (passthrough) | Attendre 2 à 3 minutes après Start |
| `ls /sys/kernel/iommu_groups` donne 0 dans la VM | Pas de vIOMMU | *Machine* : vIOMMU « Intel », puis Shutdown et Start |
| Mode **Noyau** ou **AF_XDP** avec le vIOMMU laissé en place | Le vIOMMU ne sert qu'au DPDK : inutile ici | *Machine* : vIOMMU « None », Shutdown puis Start ; les cartes changent de nom ([retour en arrière](INSTALLATION.md#dpdk-dans-une-vm-proxmox)) |
| `ice_init_hw failed: -5`, la E810 absente de `ip link` | `iommu=pt` dans la VM avec le vIOMMU | Retirer `iommu=pt` (garder `intel_iommu=on`), `update-grub`, redémarrer |
| Plus de SSH, port média absent après le vIOMMU | Les cartes ont changé de nom | Mettre les nouveaux noms dans netplan, `/etc/strata/network.json`, `hardware.json` et le fichier `05-strata-*.network` |
| Aucune image 2110, journal : « MTL pas ouvert : adresse du port média … manquante » | Port média en DPDK sans adresse | *Système › Réseau* : adresse `adresse/masque` du port, Enregistrer, redémarrer le Core |
| Journal : « ICE_INIT: … Failed to load the DDP package », puis « EAL: Failed to probe device » | Paquet DDP de la E810 absent ou seulement compressé (Core < 0.5.163) | `sudo mkdir -p /lib/firmware/updates/intel/ice/ddp && zstd -dc /lib/firmware/intel/ice/ddp/ice.pkg.zst \| sudo tee /lib/firmware/updates/intel/ice/ddp/ice.pkg >/dev/null`, puis redémarrer le Core |
| « port média … introuvable », ou pas de ligne « MTL sur dpdk » | Le port n'est pas tenu par `vfio-pci`, nom changé, ou hugepages manquantes | `lspci -k -s <pci>` ; `grep Huge /proc/meminfo` ; `cat /run/strata-media.json` |
| Journal : « no tx timestamp … PTP cannot sync » (carte entière en passthrough) | La VM n'a pas l'horodatage des envois PTP de la carte | Passer par une VF (SR-IOV), PTP « Hôte (ptp_kvm) » |
| Pas de VF dans Proxmox après un redémarrage de l'hôte | `sriov_numvfs` revenu à 0 | `systemctl status strata-sriov` ; le service passe avant `pve-guests` |
| VF : flux multicast jamais reçus | `trust` ou `spoofchk` de la VF | Sur l'hôte : `ip link set <carte> vf 0 trust on spoofchk off` ; contrôle : `ip link show <carte>` |
| « Hôte (ptp_kvm) » absent de la liste PTP | `ptp_kvm` non chargé | `sudo modprobe ptp_kvm` (l'installateur le charge au démarrage) ; `cat /sys/class/ptp/*/clock_name` |
| `chronyc sources` : `#? PTP` avec ptp_kvm | L'heure de l'hôte pas calée, ou `/dev/ptp_kvm` absent | Sur l'hôte : `pmc -u -b 0 -d 127 'GET TIME_STATUS_NP'`, `journalctl -u strata-host-phc2sys` ; dans la VM : `ls -l /dev/ptp_kvm` |
| Journal : « Failed to add lan txq » / « fail to start Tx queue 8 », ou « ptp_init fail -5 » | La carte, vue par la VM, refuse les files d'envoi ou le cadencement que MTL prend d'habitude | Rien : le Core redémarre seul en **mode sûr** (cadencement processeur, 8 files d'envoi). Il est affiché dans *Système › Réseau › ST 2110* (« Mode sûr ») et noté au journal (« MTL en mode sûr »). « Réessayer sans » le quitte au prochain redémarrage du Core. À la main : `Environment=STRATA_MTL_PACING=tsc` et `Environment=STRATA_MTL_TXQ=8` dans un fichier `/etc/systemd/system/strata-core.service.d/*.conf` |
| Un mélangeur répète une image puis en saute une sur une sortie ST 2110 (modes Noyau et AF_XDP), ou « frames fall behind » au journal | Le fil qui envoie les paquets partageait son cœur avec d'autres programmes : des trames partaient en retard | Rien : le Core lui réserve son cœur dès quatre cœurs (« cœurs réservés à l'envoi ST 2110 » au journal ; un tiers des cœurs au plus) et en écarte les interruptions du matériel et les programmes du système (« écartées des cœurs »). Tant qu'une vidéo part, ce cœur affiche 100 % : voulu, il ne dort plus. Il agrandit aussi la mémoire d'envoi et la file de la carte (`ethtool -g <port>` : TX 4096). Si les retards continuent, donner plus de cœurs à la machine. `STRATA_SHARED_CORES=1` rend tous les cœurs à tout le monde |

## Plugins : dépôt GitHub privé

Un plugin dont le dépôt est privé demande une **clé** à l'installation : un jeton GitHub en lecture
seule sur ce dépôt (*Settings › Developer settings › Fine-grained tokens*, accès *Contents: Read*).
Le Core la garde et s'en sert pour les mises à jour ; elle n'est jamais renvoyée au navigateur.

## Probe : erreurs TR 101 290 sur un flux UDP

Le Core relaie les flux réseau en les remultiplexant : compteurs de continuité, PCR et tables sont
refaits, les flux de données et de sous-titres retirés. L'analyse du transport sur ce relais
mesurerait le Core, pas la source. Pour une entrée UDP ou RTP **multicast** et pour une entrée
**SRT**, le Core donne aussi le flux d'origine octet pour octet, et Probe l'analyse quand il est là :
l'onglet *Flux de paquets* le dit (« Mesuré sur le flux d'origine »). Pour les autres entrées
(RTMP, HLS, UDP unicast), Probe
analyse la copie du Core et l'indique en orange : la structure, les débits et les PTS sont ceux de
la source, mais une erreur de PCR ou de continuité peut venir du remultiplexage.

## SRT : lire l'état du lien

Depuis le Core 0.5.89, le Core reçoit lui-même les entrées SRT (avec la bibliothèque libsrt installée
avec ffmpeg) et les passe ensuite au décodeur. La connexion tient quand la lecture repart, par
exemple quand la source change de format. Probe montre le lien dans l'onglet *Réseau* d'une source
SRT, mesuré chaque seconde :

| Mesure | Ce qu'elle dit |
| --- | --- |
| Aller-retour | Le temps d'un paquet vers l'émetteur et retour |
| Latence (négociée) | Le temps qu'a SRT pour faire renvoyer un paquet perdu. Visez au moins 4 allers-retours ; en dessous, la valeur est en orange |
| Perdus en route / Renvoyés | Les pertes du réseau, et ce que SRT a fait renvoyer. Des pertes toutes renvoyées ne se voient pas à l'image |
| Manquants (trop tard) | Les paquets encore absents à leur heure : l'image ou le son est abîmé. Augmentez la latence de l'entrée |
| Connexions | Plus d'une : le lien est tombé et a été refait |
| Chiffrement | « mauvaise phrase secrète » : les deux bouts n'ont pas la même |

Sans libsrt sur la machine, ffmpeg reçoit l'entrée comme avant, sans ces mesures.

## Routage : une source « en veille », une sortie arrêtée

Ce qui n'est relié à rien ne tourne pas.

| | Non reliée | Reliée |
| --- | --- | --- |
| Source (mire, flux réseau en tirage, receiver 2110, NDI, AES67) | En veille : aperçu à la demande | Active. La sortie garde son image d'avant jusqu'à la première image de la source (quelques secondes pour un flux réseau) |
| Entrée SDI, entrée réseau en écoute (SRT listener, RTMP poussé) | Active | Active |
| Sortie réseau, NDI, sender 2110 | Arrêtée (le sender annonce `master_enable` à faux en NMOS) | Démarrée |
| Sortie SDI qui ne fait que sortir | Noir, calé sur le genlock | Démarrée |

- Une source NDI n'est dans Strata qu'une fois choisie (Entrées › NDI › Nouvelle entrée NDI). Absente du réseau, elle reste listée, « hors ligne », et revient seule.
- Un receiver 2110 sans adresse est listé, inactif : ses adresses se saisissent dans sa fenêtre, ou par NMOS.
- Une source qu'une appli lit sans demander son état au Core reste noire : épinglez-la (Flux › Routage), ou allumez son interrupteur.
- Un connecteur SDI qui peut aussi recevoir n'envoie rien tant qu'il n'est pas relié : il écoute (un signal qui arrive en fait une entrée).
- Un sender 2110 qui doit envoyer du noir sans source : épinglez-le. Ceux qui envoyaient du noir avant la mise à jour sont épinglés d'office.
- Les receivers 2110 qui existaient avant la mise à jour sont épinglés d'office (toujours reçus). Retirez l'épingle pour qu'un receiver passe en veille ; un receiver créé ensuite n'est pas épinglé.
- Ce qu'un contrôleur NMOS a branché ou allumé n'est jamais arrêté par cette règle.
