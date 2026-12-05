# FAQ

Les questions qui reviennent sur le terrain. L'installation pas à pas est dans
[INSTALLATION.md](INSTALLATION.md).

- [Cartes DeckLink](#cartes-decklink)
  - [Quelles cartes sont prises en charge ?](#quelles-cartes-sont-prises-en-charge-)
  - [Ma carte n'apparaît pas dans Cartes SDI](#ma-carte-napparaît-pas-dans-cartes-sdi)
  - [Firmware à mettre à jour (PLEASE_UPDATE)](#firmware-à-mettre-à-jour-please_update)
  - [Le pilote est installé mais le Core ne voit rien](#le-pilote-est-installé-mais-le-core-ne-voit-rien)
  - [Le module blackmagic_io ne se charge pas](#le-module-blackmagic_io-ne-se-charge-pas)
  - [Dans une VM Proxmox](#dans-une-vm-proxmox)
- [PTP : pertes de paquets au démarrage](#ptp--pertes-de-paquets-au-démarrage)
  - [PTP seul : le NTP ne règle plus l'heure](#ptp-seul--le-ntp-ne-règle-plus-lheure)
  - [Le 2110 coupe toutes les 10 à 12 secondes pendant la stabilisation](#le-2110-coupe-toutes-les-10-à-12-secondes-pendant-la-stabilisation)
- [Machine virtuelle : AVX2 absent](#machine-virtuelle--avx2-absent)
- [Plugins : dépôt GitHub privé](#plugins--dépôt-github-privé)
- [Probe : erreurs TR 101 290 sur un flux UDP](#probe--erreurs-tr-101-290-sur-un-flux-udp)
- [SRT : lire l'état du lien](#srt--lire-létat-du-lien)

## Cartes DeckLink

### Quelles cartes sont prises en charge ?

Toutes les DeckLink que le pilote Blackmagic Desktop Video voit : le Core passe par la bibliothèque
de Blackmagic (SDK 12), il ne parle pas à la carte lui-même. Pour huit modèles, la page Cartes SDI
dessine la plaque arrière avec ses vrais connecteurs : DeckLink Quad 2, 8K Pro, Duo 2, SDI 4K, Mini
Monitor, Mini Monitor 4K, Mini Recorder et Mini Recorder 4K. Les autres s'affichent avec une plaque
générique, un connecteur par entrée ou sortie que le pilote annonce, et fonctionnent de la même
façon.

En capture, le Core prend les formats jusqu'à l'UHD 2160p. Le DCI 4K et le 8K ne sont pas pris en
charge, même sur une 8K Pro.

### Ma carte n'apparaît pas dans Cartes SDI

La page Cartes SDI fait le diagnostic toute seule : quand une carte est là mais invisible, un encadré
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
Core garde l'ancien réglage. La page Horloge montre le fichier `/etc/strata/phc2sys.env` quand il est
en place.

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

## Machine virtuelle : AVX2 absent

Avec le type de processeur par défaut de Proxmox (« kvm64 »), la VM ne voit ni AVX2 ni AVX-512.
MXL, MTL et les conversions d'images en ont besoin pour aller vite. Mettez le type **`host`**
(*Hardware › Processors › Type*, ou `qm set <id> --cpu host`), puis arrêtez complètement la VM et
redémarrez-la. `grep -o -w 'avx2\|avx512f' /proc/cpuinfo | sort -u` doit les montrer.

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
