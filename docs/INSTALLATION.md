# Installer un serveur Strata

Sur Ubuntu 24.04 (x86-64), en SSH :

```bash
curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh | sudo bash
```

`install.sh` télécharge l'installateur (`strata-install`) de la dernière release, vérifie son
empreinte et le lance. Un écran plein terminal, au clavier :

1. **Système** : Ubuntu 24.04, processeur, mémoire, disque, internet, systemd, droits.
2. **Serveur** : nom d'usage (« Régie A »), nom DNS, fuseau. S'il n'est pas résolu, l'installateur
   donne les deux enregistrements à créer (le nom et `*.le nom`).
3. **Applis** : dépôts GitHub (`owner/repo`) ou archives, installées et activées.
4. **Matériel** :
   - **DeckLink** : le pilote Desktop Video de Blackmagic n'est pas redistribuable. L'installateur
     donne la marche à suivre (le télécharger sur son ordinateur, le copier par `scp` avec la
     commande exacte) et l'attend : l'archive telle que téléchargée (`.tar.gz`), son dossier
     déballé, ou ce qu'elle contient (`.deb`, installateur `.sh`). Il installe le pilote avec DKMS.
   - **NDI** : à mettre sur *Oui*. Le SDK NDI est téléchargé (ou pris sur le serveur s'il y a été
     copié : `Install_NDI_SDK_v6_Linux.tar.gz`, pour un serveur sans internet), puis sa licence
     s'affiche : **A** pour l'accepter, **R** pour la refuser. La bibliothèque n'est installée
     qu'une fois la licence acceptée.
   - **GPU** : le pilote NVIDIA recommandé par Ubuntu (`ubuntu-drivers`, avec NVENC/NVDEC), exclu avec le noyau des mises à jour automatiques (`/etc/apt/apt.conf.d/51strata-no-auto-gpu`) : un pilote mis à jour sans redémarrage ne marche plus. Ils se mettent à jour ensemble depuis le Core, avec le redémarrage (Réglages › Mises à jour › Système : à la demande, ou à un créneau) ;
     VA-API pour Intel et AMD (`intel-media-va-driver-non-free` ou `mesa-va-drivers`, `vainfo`).
   - **Secure Boot** actif : les modules Blackmagic et NVIDIA doivent être signés ; au redémarrage,
     enrôlez la clé MOK (écran bleu « Perform MOK management »).
5. **Réglages** : ouvrir les ports 80 et 443 si ufw est actif.
6. **Compte administrateur**.
7. **Récapitulatif**, puis l'installation, une ligne par étape.

Journal complet : `/var/log/strata-install.log`.

Une carte qui n'apparaît pas, un pilote qui ne se charge pas : voir la [FAQ](FAQ.md).

## Dans une machine virtuelle (Proxmox, VMware…)

Le Core tourne dans une machine virtuelle, à ces conditions :

| | Requis | Pourquoi |
| --- | --- | --- |
| **Processeur** | Type **`host`** (Proxmox : *Hardware › Processors › Type*, ou `qm set <id> --cpu host`), à défaut `x86-64-v3` ; puis arrêt complet de la VM et démarrage (pas un simple redémarrage depuis l'intérieur) | Le type par défaut (« kvm64 », « QEMU Virtual CPU ») cache AVX2 et AVX-512 : MXL, MTL et les conversions d'images en ont besoin pour aller vite. `grep -o -w 'avx2\|avx512f' /proc/cpuinfo` doit les montrer. `host` empêche la migration à chaud vers un hôte d'un autre processeur ; `x86-64-v3` la garde |
| **Cœurs** | 8 vCPU au moins (4 au strict minimum) ; pour du ST 2110, des cœurs réservés (Proxmox : *CPU affinity*) | MTL garde des cœurs occupés en continu pour cadencer les paquets |
| **Mémoire** | 16 Go au moins pour du ST 2110 (8 Go sinon), **sans ballooning** (Proxmox : *Ballooning Device* décoché) | Les hugepages réservées par le Core ne doivent pas être reprises par l'hôte |
| **Disque** | 40 Go, VirtIO SCSI | Le Core, les applis, les journaux, les sauvegardes |
| **Réseau de gestion** | Une carte VirtIO, ponts de l'hôte | Le cockpit, SSH, les mises à jour |
| **ST 2110 (Intel E810)** | Pour DPDK : une **VF** de la carte (SR-IOV), voir [DPDK dans une VM Proxmox : SR-IOV](#dpdk-dans-une-vm-proxmox--sr-iov-recommandé) ; sinon la carte passée à la VM en **PCI passthrough** (Proxmox : *Hardware › Add › PCI Device*, « All Functions », « PCI-Express »), machine `q35`, et pour DPDK le **vIOMMU** ([DPDK dans une VM Proxmox](#dpdk-dans-une-vm-proxmox)) | Une carte réseau virtuelle (VirtIO) ne tient pas le débit ni le cadencement ST 2110 ; DPDK et AF_XDP veulent la vraie carte |
| **PTP** | Avec une VF : tenu par l'hôte, lu par la VM avec `ptp_kvm` (« Hôte (ptp_kvm) »). Avec la carte en passthrough : le port PTP passé comme la E810 (horloge matérielle) | Une carte virtuelle n'a pas d'horloge PTP matérielle : l'heure serait trop imprécise pour le ST 2110 |
| **Cartes DeckLink** | Passées en **PCI passthrough** (PCI-Express, « All Functions ») ; le pilote Desktop Video s'installe dans la VM | Le pilote Blackmagic parle directement à la carte |
| **GPU** | En passthrough s'il encode ou décode (NVENC, VA-API) | Un GPU virtuel n'a pas les encodeurs matériels |
| **Secure Boot** | Désactivé dans l'UEFI de la VM, ou les modules (Blackmagic, NVIDIA) signés avec MOK | Sinon les pilotes ne se chargent pas |
| **Horloge** | L'agent QEMU installé ; la VM ne règle pas son heure sur l'hôte quand le PTP est utilisé | C'est le Core (chrony, ptp4l) qui tient l'heure |

L'installateur le vérifie (ligne *Instructions* : il prévient s'il manque AVX2 dans une VM). Si
une bibliothèque plante malgré tout (instruction absente), le Core démarre sans elle et un bandeau
dit quelles fonctions manquent.

Des cartes DeckLink dans une VM qui n'apparaissent pas (passthrough, firmware à mettre à jour) :
voir la [FAQ](FAQ.md#dans-une-vm-proxmox).

## Ce qui est posé

| | |
| --- | --- |
| `/opt/strata/bin/strata-core` | le Core (au compte du service : il se met à jour lui-même) ; `strata-core` dans le PATH |
| `/var/lib/strata-core` | ses données |
| `strata-core.service` | le service, sous le compte `strata` (groupes `video` et `render` : cartes et GPU), port 80 (et 443, 161, 10540-10541) |
| `strata-ptp4l.service` | ptp4l, démarré seulement si le PTP est réglé (Système › Synchro) et tenu par le noyau (pas en DPDK sur un port média : MTL le tient) |
| `strata-phc2sys.service` | phc2sys, démarré avec ptp4l : donne l'heure PTP à chrony une fois ptp4l synchronisé (carte avec horloge matérielle) |
| `/etc/strata/`, `/etc/chrony/conf.d/strata.conf` | ce que le Core écrit pour l'heure |
| `/etc/chrony/strata-main.conf` | le fichier principal de chrony de Strata, sans les serveurs NTP d'Ubuntu (lu avec `-f`, ajouté à `DAEMON_OPTS` dans `/etc/default/chrony`) : l'heure vient du PTP ou du NTP, jamais des deux |
| `ffmpeg` (paquet Ubuntu) | les flux réseau (SRT, RTMP, HLS, RTSP…) reçus et envoyés par le Core |
| `yt-dlp` (dans le dossier de données, tenu à jour chaque jour) et `nodejs` | les directs YouTube reçus par le Core |
| `cloud-guest-utils` (growpart) et `lvm2` | agrandir un volume de données depuis Ce serveur › Disques (service `strata-disks`, en root, autorisé par polkit) |
| (rien de plus) | créer le dossier d'une appli sur un volume de données qui n'est pas au compte du service (Réglages › une appli › Fichiers ; service `strata-folders`, en root, autorisé par polkit) |
| `cifs-utils`, `nfs-common` | monter les serveurs de fichiers SMB et NFS (service `strata-mounts`, en root, autorisé par polkit ; voir *Serveurs de fichiers*) |
| `/opt/strata/lib` | MXL (`libmxl.so`), et sous `mtl/` Intel Media Transport Library avec DPDK (ST 2110) |
| `strata-media.service` | en root, au démarrage et quand le Core le demande : réserve les hugepages et passe les ports média en DPDK (`/etc/strata/media.json`), seulement si le Core tient le ST 2110 |
| `strata-sysupdate.service` | en root, quand le Core le demande (Réglages › Mises à jour › Système) : rafraîchit les listes d'apt, ou met à jour ensemble le pilote NVIDIA, ses modules et le noyau (même retenus par `apt-mark hold`, retenus de nouveau ensuite), vérifie que le pilote a son module pour le noyau qui démarrera, puis redémarre le serveur ; ou le redémarre seulement ; ou repose les fichiers du système d'une nouvelle version du Core (voir plus bas). Le Core ne dépose que l'une de ces demandes (`/etc/strata/sysupdate.json`) ; bilan et journal dans `/var/log/strata-sysupdate.json` et `.log` (`/var/log/strata-sysfiles.json` et `.log` pour les fichiers du système) |
| `strata-mtl-manager.service`, `/usr/lib/strata/mtl-manager/` | MTL Manager (ST 2110 en AF_XDP) : le démon root de MTL qui charge son programme XDP sur les ports média et passe les sockets AF_XDP au Core (par `/run/imtl/mtl_manager.sock`, au seul groupe `strata`). Pris dans l'archive du Core et copié à root ; jamais démarré avec le serveur : le Core le démarre en AF_XDP et l'arrête dans les autres modes |
| `/usr/lib/strata/strata-media-setup`, `/usr/lib/strata/system-files.version` | la copie à root du Core que lancent ces services, et la version des fichiers du système posés |
| `/etc/polkit-1/rules.d/50-strata-core.rules` | le compte `strata` peut relancer chrony, ptp4l, phc2sys, strata-media, strata-mtl-manager, strata-net, strata-disks, strata-folders et strata-mounts, et démarrer strata-sysupdate, rien d'autre |
| `/etc/sysctl.d/60-strata.conf` | des tampons réseau larges (flux UDP) |

Le service du Core a aussi les droits du ST 2110 par MTL : sockets brutes et AF_XDP
(`CAP_NET_RAW`, `CAP_NET_ADMIN`, `CAP_BPF`), mémoire verrouillée (`CAP_IPC_LOCK`,
`LimitMEMLOCK=infinity`), priorités (`CAP_SYS_NICE`, `LimitRTPRIO=20`).

Avec ces droits, les fils de cadence du Core tournent en temps réel (`SCHED_FIFO`) : sorties et
entrées SDI et envois ST 2110 à la priorité 10 (les fils de cadence des plugins : 5 au plus). Les
mires et la réception et l'envoi NDI calculent chaque image : ils restent à nice −10, sinon ils
prennent le processeur aux fils de MTL et, en cadencement logiciel, MTL jette les trames ST 2110
en retard (`STRATA_PACED_REALTIME=1` les remet en temps réel, à 8). Sa mémoire est verrouillée (`mlockall`, pages touchées
seulement). Sans eux (un lancement à la main), tout marche à la priorité ordinaire et le journal
le dit une fois (« real-time priority not permitted », « memory not locked »). À vérifier :
`ps -eLo cls,rtprio,ni,comm -p $(pidof strata-core) | grep -E 'sdi|ndi|2110|pattern|witness'`
(`FF 10` sur `sdi-out-*` et `sdi-*`), et `machine.realtime` de `GET /api/hardware/fluidity`.
`STRATA_NO_REALTIME=1` et `STRATA_NO_MLOCK=1` (dans l'unité) les coupent.

Sur une machine virtuelle (Proxmox), ce que le Core ne peut pas régler lui-même : processeur
`host`, vCPU épinglés (`affinity`) sur des cœurs que l'hôte ne donne à personne d'autre, pas de
ballooning, pas de sauvegarde par instantané à l'antenne. `machine.stealPercent` (le temps de
processeur volé par l'hôte) et `machine.normal.maxUs` / `machine.realtime.maxUs` (le retard d'un
réveil à échéance fixe) de `GET /api/hardware/fluidity` disent ce qu'il en est : 0 % et moins
d'une milliseconde sur un hôte bien réglé.

## Mises à jour du Core et fichiers du système

Le Core se met à jour depuis le cockpit (Réglages › Mises à jour, ou la Bibliothèque) sans droits :
il ne remplace que `/opt/strata/bin`. Ce qu'une nouvelle version apporte en root (services systemd,
règle polkit, `strata-media-setup`, fichiers de /etc) suit tout seul : une minute après son
redémarrage, le nouveau Core demande `system-files` à `strata-sysupdate.service`, qui en root :

1. prend la version demandée, `x.y.z` stricte (sinon celle de `strata-core --version`, lancé sous
   le compte `strata`), et refuse une version plus ancienne que celle des fichiers déjà posés
   (`/usr/lib/strata/system-files.version`) : pas de retour en arrière ;
2. télécharge, depuis l'adresse fixe des releases de `DamienP2/Strata-Core` (jamais une adresse
   donnée par le Core), `SHA256SUMS` et l'installateur `strata-install-<version>-linux-x86_64` dans
   un dossier neuf à root seul (`/usr/lib/strata/.sysfiles-…`, 0700, effacé ensuite), et vérifie son
   empreinte (et la signature de `SHA256SUMS`, dès qu'une clé de signature est livrée) ;
3. lance `strata-install --system-files --yes`, rien d'autre : l'installateur prend le Core de sa
   propre release (empreinte de `release.json`) dans un dossier à root seul, en tire les services et
   la copie à root, rejoue l'étape *Fichiers du système*, et écrit la version posée. Le Core en place
   n'est ni remplacé ni relancé ; si `strata-core.service` a changé, le bandeau demande de redémarrer
   le Core.

Réglages › Mises à jour montre l'état (*Fichiers du système* : à jour, en cours, échec avec le
journal et un nouvel essai). Le Core ne choisit que la version ; la demande (`/etc/strata/sysupdate.json`)
est lue sans suivre de lien et n'accepte ni chemin ni argument.

Un serveur installé avant ce service relance une dernière fois l'installateur ; la page le dit
(*Installateur à relancer*) avec la commande :

```bash
curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh | sudo bash -s -- --update
```

Ensuite, plus aucune opération manuelle sur le serveur pour les mises à jour du Core. Un Core mis à
jour depuis une archive, sur un serveur sans internet, ne peut pas télécharger son installateur :
l'état passe en échec, et l'installateur se relance avec la même archive (`--update --package …`).

## ST 2110 avec une Intel E810

*Système › Réseau › Interfaces* : le rôle de chaque port (2110 A, 2110 B, PTP : les étiquettes de sa
ligne) et son adresse, puis *Système › Réseau › ST 2110* : le mode de MTL :

- **Noyau** : rien à préparer. Le Core demande à MTL un fil d'envoi par flux vidéo HD. Pour
  quelques flux HD.
- **AF_XDP** : rien à préparer non plus, bien plus rapide ; le port reste au noyau (son adresse
  aussi). Le Core démarre le service `strata-mtl-manager` (MTL Manager, installé avec lui) avant
  d'ouvrir MTL. À vérifier : `systemctl status strata-mtl-manager` (actif) et
  `journalctl -u strata-mtl-manager` (« Loaded xdp prog succ » par port) ; `sudo xdp-loader status`
  (paquet `xdp-tools`) montre `mtl_dp_filter` et `xsk_def_prog` sur les ports média. Un serveur
  installé avant ce service le reçoit à la mise à jour suivante du Core ; changer de mode demande
  de redémarrer le Core.
- **DPDK** : le plus rapide (UHD, nombreux flux), cadencement fait par la carte. Le port média
  quitte le noyau (`ip link` ne le montre plus, il est tenu par `vfio-pci`) : c'est le Core qui
  porte son adresse. **Chaque port média en DPDK doit avoir une adresse fixe** (`adresse/masque`)
  dans *Système › Réseau › Interfaces* ; sans elle, MTL ne s'ouvre pas et la page le dit.

  **L'installateur le prépare** quand il voit une E8xx : sa vérification (ligne « ST 2110 ») dit
  l'état (IOMMU, vIOMMU, `iommu=pt`, paquet DDP, ballooning), puis l'écran **ST 2110 en DPDK**
  propose « Préparer le DPDK » : il règle `GRUB_CMDLINE_LINUX` (`/etc/default/grub`, puis
  `update-grub`) et décompresse le paquet DDP ; la fin dit « Redémarrage nécessaire » si la ligne
  de démarrage a changé. Sur un serveur déjà installé : menu *Installer un pilote ou NDI*. La mise
  à jour et *Réparer* décompressent le paquet DDP, et ne corrigent GRUB que si des ports sont déjà
  en DPDK. Sans écran : `--dpdk`. À la main, si besoin :
  - **serveur physique** : `intel_iommu=on iommu=pt` dans `GRUB_CMDLINE_LINUX`
    (`/etc/default/grub`), puis `sudo update-grub` et redémarrage ;
  - **VM** : voir [DPDK dans une VM Proxmox : SR-IOV](#dpdk-dans-une-vm-proxmox--sr-iov-recommandé) (là, **pas** de
    `iommu=pt`).

  Le pilote DPDK de la E810 a besoin du **paquet DDP** de la carte (`ice.pkg`). Ubuntu ne le
  livre que compressé (`/lib/firmware/intel/ice/ddp/ice.pkg.zst`) : l'installateur, et le Core en
  passant le port en DPDK, le décompressent dans `/lib/firmware/updates/intel/ice/ddp/ice.pkg`.

  Le port qui porte la route par défaut (l'administration) n'est jamais passé en DPDK.

Le Core réserve lui-même les hugepages (2 Go, plus 512 Mo par flux HD et 2 Go par flux UHD, au
plus la moitié de la mémoire) et les rend quand on repasse à « Non ». Si la mémoire est trop
morcelée pour les réserver, redémarrez le serveur.

**PTP en DPDK.** Le noyau ne voit plus un port passé en DPDK : ptp4l ne peut plus y tourner. Quand
le port PTP est l'un des ports média (il est alors proposé comme « MTL (DPDK) »), c'est MTL qui
tient le PTP (son PTP intégré) et l'horloge de la carte, sur laquelle les flux sont cadencés ; ptp4l
et phc2sys sont arrêtés. L'heure du serveur suit toujours chrony : le Core lui donne l'heure de MTL
(en UTC) par la mémoire partagée 2 (`refclock SHM 2:perm=0666 … refid PTP`), une fois le PTP calé.
MTL suit le premier grandmaster qu'il entend, quel que soit son domaine : sur un réseau à plusieurs
domaines, donnez au port PTP un VLAN où n'est que le bon. Le PTP sur une autre carte (que le noyau
voit) reste tenu par ptp4l. Une VF (SR-IOV, dans une VM) ne tient pas le PTP : il vient de
l'hôte (« Hôte (ptp_kvm) »). En Noyau et AF_XDP, rien ne change : ptp4l et phc2sys. En DPDK, MTL s'ouvre au
démarrage du Core même sans flux, pour tenir le PTP. Le suivi en direct (écart, délai), l'état et
les réglages du PTP sont dans *Système › Synchro*.

La carte **Charge des ports média** (même page) suit chaque port en direct : débit reçu et envoyé
mesuré (compteurs du noyau, ou de MTL en DPDK), ce que demandent les flux réglés, la vitesse du
lien, et combien de flux de chaque format y tiennent encore (marge de 10 % ; en 2022-7 le port le
plus chargé décide). Une alerte part si un port dépasse 90 %, si son lien tombe, ou si les flux
réglés demandent plus que le lien.

### DPDK dans une VM Proxmox : SR-IOV (recommandé)

L'hôte garde la E810 (pilote `ice`) et en crée des fonctions virtuelles (VF) ; la VM en reçoit une,
que DPDK tient (pilote `iavf`). Le PTP ne tourne pas sur une VF : l'hôte le tient (ptp4l et phc2sys
sur la carte) et la VM lit son heure par `ptp_kvm`. À faire hors antenne.

Dans les exemples : la carte `enp65s0f0np0` sur l'hôte, la VM `100`, le domaine PTP `127`.

**1. BIOS de l'hôte.** VT-d et SR-IOV activés (et SR-IOV dans les réglages de la carte, s'il y en
a). Contrôle, dans le shell de l'hôte :

```bash
ls /sys/kernel/iommu_groups | wc -l                         # > 0
cat /sys/class/net/enp65s0f0np0/device/sriov_totalvfs       # > 0
```

**2. Les VF, à chaque démarrage de l'hôte** (avant les VM) : une VF, son adresse MAC fixe,
`trust on` (le multicast du ST 2110) et `spoofchk off`. Le fichier
`/etc/systemd/system/strata-sriov.service` :

```ini
[Unit]
Description=E810 : VF pour la VM Strata
After=sys-subsystem-net-devices-enp65s0f0np0.device
Before=network.target pve-guests.service

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/bin/sh -c 'echo 0 > /sys/class/net/enp65s0f0np0/device/sriov_numvfs; echo 1 > /sys/class/net/enp65s0f0np0/device/sriov_numvfs'
ExecStart=/usr/sbin/ip link set enp65s0f0np0 up
ExecStart=/usr/sbin/ip link set enp65s0f0np0 vf 0 mac 02:00:00:21:10:01 trust on spoofchk off

[Install]
WantedBy=multi-user.target
```

```bash
systemctl daemon-reload && systemctl enable --now strata-sriov
ip link show enp65s0f0np0                   # « vf 0 … spoof checking off … trust on »
lspci -nn | grep -i "virtual function"      # l'adresse PCI de la VF (ex. 0000:41:01.0)
```

Un réseau média en VLAN marqué : ajoutez `vlan <id>` à la dernière ligne `ExecStart`.

**3. Le PTP sur l'hôte.** La carte (ou son interface VLAN) a une adresse sur le réseau PTP
(`/etc/network/interfaces`). `apt install linuxptp`, puis ptp4l en horodatage matériel, et
phc2sys de l'horloge de la carte vers celle de l'hôte. `/etc/linuxptp/strata-ptp4l.conf` :

```ini
[global]
domainNumber            127
slaveOnly               1
time_stamping           hardware
network_transport       UDPv4
delay_mechanism         E2E
logAnnounceInterval     -2
logSyncInterval         -3
logMinDelayReqInterval  -3
announceReceiptTimeout  3
tx_timestamp_timeout    50
dscp_event              46
dscp_general            46

[enp65s0f0np0]
```

`/etc/systemd/system/strata-host-ptp4l.service` :

```ini
[Unit]
Description=PTP de l'hôte (ptp4l)
After=network-online.target strata-sriov.service
Wants=network-online.target

[Service]
ExecStart=/usr/sbin/ptp4l -f /etc/linuxptp/strata-ptp4l.conf
Restart=always
RestartSec=2

[Install]
WantedBy=multi-user.target
```

`/etc/systemd/system/strata-host-phc2sys.service` :

```ini
[Unit]
Description=PTP vers l'heure de l'hôte (phc2sys)
After=strata-host-ptp4l.service
Requires=strata-host-ptp4l.service

[Service]
ExecStart=/usr/sbin/phc2sys -s enp65s0f0np0 -c CLOCK_REALTIME -w -n 127 -R 8
Restart=always
RestartSec=2

[Install]
WantedBy=multi-user.target
```

```bash
systemctl disable --now chrony systemd-timesyncd     # phc2sys seul règle l'heure de l'hôte
systemctl daemon-reload && systemctl enable --now strata-host-ptp4l strata-host-phc2sys
pmc -u -b 0 -d 127 'GET TIME_STATUS_NP' | grep -E "master_offset|gmPresent"   # quelques dizaines de ns ; true
journalctl -u strata-host-phc2sys -n 5               # « CLOCK_REALTIME phc offset … s2 »
```

`-w` : phc2sys attend que ptp4l soit calé et prend le décalage UTC annoncé par le grandmaster
(sinon : `-O -37`). L'heure de l'hôte est en UTC, calée sur le PTP. Ni chrony ni un autre NTP ne
doit la régler en même temps que phc2sys.

**4. La VM (interface de Proxmox › VM › Hardware).**

| Ligne | Réglage |
| --- | --- |
| **PCI Device** (la E810 entière) | *Remove* |
| **PCI Device** (la VF) | *Add › PCI Device › Raw Device* : la VF (« Ethernet Adaptive Virtual Function ») ; « All Functions » **décoché** ; en *Advanced*, « PCI-Express » (`qm set 100 --hostpci0 0000:41:01.0,pcie=1`) |
| **Machine** | `q35`, **vIOMMU : Intel** (vfio en a besoin dans la VM) |
| **Processors** | Type `host` |
| **Memory** | *Ballooning Device* décoché |

Puis **Shutdown**, **Start**, et attendre 2 à 3 minutes avant d'ouvrir la console.

**5. Dans la VM.** L'installateur (installation, mise à jour, *Réparer*) charge `ptp_kvm`, aussi à
chaque démarrage (`/etc/modules-load.d/strata-ptp-kvm.conf`) ; sa ligne « ST 2110 » dit
« Intel E810 (VF) » et « ptp_kvm présent ». À la main : `sudo modprobe ptp_kvm`. Contrôle :

```bash
ls -l /dev/ptp*                         # /dev/ptp_kvm -> ptp0
cat /sys/class/ptp/*/clock_name         # KVM virtual PTP
ip -br link                             # la VF (ex. enp6s16) ; ethtool -i enp6s16 : iavf
```

Dans le Core, *Système › Réseau* : *Interfaces*, rôle **2110 A** sur la VF (« Intel E810 (VF) ») et
son adresse fixe, rôle **PTP** sur la ligne **ptp_kvm** (« Hôte ») ; *ST 2110*, mode **DPDK**. **Enregistrer**, puis redémarrer le
Core. Pas de ptp4l ni de phc2sys dans la VM : chrony suit l'hôte
(`refclock PHC /dev/ptp_kvm poll 0 dpoll -2 trust prefer refid PTP`), MTL prend l'heure du système.

**6. Contrôle.**

```bash
journalctl -u strata-core -b --no-pager | grep -E "MTL sur|MTL pas|mode sûr" | tail
chronyc sources                         # #* PTP
```

« MTL sur dpdk:… » sans « mode sûr » : la VF cadence elle-même les envois. Si la VF refuse la
limitation de débit, le Core passe seul en mode sûr (cadencement par le processeur).

**Retour en arrière.** Dans le Core : PTP et mode comme avant, Enregistrer, redémarrer. Dans
Proxmox : retirer la VF, remettre la carte entière, Shutdown puis Start. Sur l'hôte :

```bash
systemctl disable --now strata-host-phc2sys strata-host-ptp4l strata-sriov
echo 0 > /sys/class/net/enp65s0f0np0/device/sriov_numvfs
systemctl enable --now chrony
```

### DPDK dans une VM Proxmox

La carte entière passée à la VM. À faire hors antenne : la VM est arrêtée. Testé sur Proxmox VE avec noyau 6.8 et 7.0.

**Hôte.** L'IOMMU y est actif par défaut sur les noyaux Proxmox récents : `dmesg | grep "DMAR: DRHD"`
doit afficher des lignes, et `ls /sys/kernel/iommu_groups | wc -l` un nombre > 0. Sinon, ajoutez
`intel_iommu=on` à la ligne de démarrage de l'hôte.

**VM (interface de Proxmox › VM › Hardware).**

| Ligne | Réglage |
| --- | --- |
| **PCI Device** (la E810) | *Edit* : « All Functions » ; en *Advanced*, « PCI-Express » |
| **Machine** | *Advanced* : Type `q35`, **vIOMMU : Intel (AMD Compatible)** (`qm set <id> --machine q35,viommu=intel`) |
| **Processors** | Type `host` |
| **Memory** | *Ballooning Device* décoché |

Puis **Shutdown**, attendre l'arrêt, **Start** (un redémarrage depuis la VM ne suffit pas).
**Attendez 2 à 3 minutes avant d'ouvrir la console** : avec une carte en passthrough, QEMU fige
toute la mémoire de la VM au démarrage, et la console ouverte trop tôt échoue (« qmp command
'set_password' failed … timeout »). `qm status <id> --verbose | grep -E "qmpstatus|uptime"` montre
quand la VM tourne.

**Dans la VM.** L'installateur voit le vIOMMU et le ballooning (ligne « ST 2110 » de sa
vérification) ; « Préparer le DPDK » fait l'étape 1 et le paquet DDP. Sans vIOMMU, il ne le propose
pas et ne touche pas à GRUB. À la main :

1. Ligne de démarrage : `intel_iommu=on` **sans** `iommu=pt`. Avec le vIOMMU, `iommu=pt` empêche le
   pilote de la carte de démarrer (`ice_init_hw failed: -5`, la carte disparaît de `ip link`).
   ```bash
   grep -E "GRUB_CMDLINE_LINUX(_DEFAULT)?=" /etc/default/grub   # pas de iommu=pt
   sudo update-grub && sudo reboot
   ```
2. Vérifier :
   ```bash
   ls /sys/kernel/iommu_groups | wc -l      # > 0
   sudo dmesg | grep "DMAR: DRHD"           # au moins une ligne
   sudo dmesg | grep -w ice | tail -3       # pas de « failed »
   ip -br link
   ```
3. **Les cartes changent de nom** avec le vIOMMU (elles changent d'adresse PCI), par exemple
   `ens18` → `enp6s18` (gestion) et `ens16f0np0` → `enp1s0f0np0` (média). Remplacez l'ancien nom
   par le nouveau dans :
   - `/etc/netplan/*.yaml` (gestion), puis `sudo netplan apply` ;
   - `/etc/strata/network.json` et `/var/lib/strata-core/hardware.json` ;
   - `/etc/systemd/network/05-strata-<ancien nom>.network` (contenu **et** nom du fichier), puis
     `sudo systemctl restart systemd-networkd`.

   Puis `sudo systemctl restart strata-core`.
4. Dans le Core, *Système › Réseau* : mode **DPDK** (*ST 2110*), adresse du port média (*Interfaces*),
   **Enregistrer**, puis redémarrer le Core.
5. Contrôle :
   ```bash
   lspci -k -s <adresse PCI du port> | grep "driver in use"    # vfio-pci
   journalctl -u strata-core -b --no-pager | grep -E "MTL sur|MTL tient le PTP|MTL pas" | tail
   chronyc sources | grep PTP
   ```
   Le journal doit dire « MTL sur dpdk:… » et, si le port PTP est le port média, « MTL tient le PTP
   sur le port média ». « MTL pas … » donne la raison d'un échec (adresse manquante, hugepages…).

**Limites constatées dans une VM.** Avec une E810 en passthrough et le vIOMMU, le DPDK s'ouvre mais
sans deux fonctions matérielles de la carte : la limitation de débit (cadencement par la carte : le
Core passe seul en mode sûr, cadencement par le processeur et 8 files d'envoi) et l'horodatage des
envois PTP (« no tx timestamp … PTP cannot sync » : MTL ne peut pas tenir le PTP). Dans une VM,
passez par une VF ([SR-IOV](#dpdk-dans-une-vm-proxmox--sr-iov-recommandé), le PTP tenu par l'hôte) ; à défaut, le mode **Noyau** (ptp4l,
cadencement logiciel).

**Le vIOMMU ne sert qu'au DPDK.** En mode Noyau ou AF_XDP, laissez-le sur « None ».

**Retour en arrière.** *Système › Réseau › ST 2110* : mode **Noyau**, Enregistrer, redémarrer le Core. Dans
Proxmox, *Machine* : vIOMMU « None », Shutdown puis Start ; les cartes reprennent leurs anciens noms
(refaire l'étape 3 dans l'autre sens).

## NMOS (Bitfocus Buttons, sans registre)

*Système › Réseau › NMOS* : le Core s'annonce en mDNS
(`_nmos-node._tcp`, IS-04 en pair-à-pair) sur l'interface de gestion (ou celle choisie), et
répond sur le port 3212 (IS-04 Node API v1.2/v1.3, IS-05 Connection API v1.1). Le contrôleur doit
être sur le même réseau (mDNS ne traverse pas les routeurs).

- Chaque flux ST 2110 **envoyé** est un émetteur NMOS avec son SDP (`transportfile`). Ses
  adresses restent celles réglées dans *ST 2110* : le contrôleur peut le couper ou le rallumer,
  pas les changer.
- Chaque flux **reçu** est un récepteur : le contrôleur le branche sur un émetteur (SDP ou
  adresses, tout de suite ou à une heure donnée). Le branchement est écrit dans les réglages
  (adresses, format du SDP) et seul ce flux est relancé. Un badge « NMOS » le montre dans
  *ST 2110*.
- L'API n'a pas de mot de passe (comme NMOS le prévoit) : elle ne doit être joignable que depuis
  le réseau de la régie. L'installateur ouvre 3212/tcp et 5353/udp si ufw est actif.

## MOS (rédaction : Saga, iNews, ENPS, Octopus)

*Réglages › Rédaction › Protocole* : le serveur est un appareil MOS 2.8.5 (profils 0, 1 et 2) partagé
par les applis qui le déclarent (Strata Graphics…). Côté rédaction (NRCS), déclarer un appareil MOS :

- **MOS ID** : celui des réglages (`strata.mos` par défaut ; un par serveur s'il y en a plusieurs) ;
  **NCS ID** : celui de la rédaction (laissé vide dans le Core, il prend celui qu'elle envoie).
- **Adresse** : celle du serveur ; **port bas** 10540 (objets, `heartbeat`), **port haut** 10541
  (conducteurs). Codage : UCS-2 / UTF-16 (UTF-8 accepté) ; le Core répond dans celui reçu.
- **Profils** : 0 (connexion), 1 (objets : les modèles des applis, `mosReqAll`), 2 (conducteurs :
  `roCreate`, `roElementAction`…). Activer l'envoi des conducteurs vers cet appareil.
- **Plugin** : l'adresse de la page de plugin HTML5 de chaque appli (copiable dans les réglages
  MOS du Core) se déclare dans l'éditeur de la rédaction.
- **État des éléments** (`roElementStat` : prêt, à l'antenne, fini) : donner l'**adresse de la
  rédaction** et son port haut (10541) dans le Core. Donnée, seules ses connexions sont acceptées.
- **Pare-feu** : l'installateur ouvre 10540-10541/tcp si ufw est actif ; la rédaction doit aussi
  joindre ces ports (et le serveur, son port haut s'il renvoie l'état).

Changer les réglages relance l'écoute aussitôt, sans redémarrer le Core. Les conducteurs reçus
sont gardés (`<données>/mos/`) et relus au démarrage.

## Dante et AES67 (SAP)

Un appareil Dante en **mode AES67** (Dante Controller : *Device Config › AES67 Config*) échange du
son avec le Core en ST 2110-30 (L24, 48 kHz, paquets de 1 ms, multicast, 8 canaux au plus par
flux). SAP sert à se trouver : page *Matériel › Dante*.

- **Recevoir** : créer dans Dante Controller un flux multicast AES67 ; il apparaît dans la page ;
  « Recevoir » crée le flux d'entrée tout réglé (dans *ST 2110 › Entrées*) ; enregistrer. Les applis le lisent en MXL.
- **Émettre** : un flux de son envoyé (L24 · 1 ms, 8 canaux au plus) ; il est annoncé en SAP de
  lui-même dès qu'un appareil Dante/AES67 est entendu sur le réseau (jusqu'à 5 min sans plus rien
  entendre) et apparaît dans Dante Controller comme émetteur ; le router vers l'appareil Dante.
- **Horloge** : le même grand maître PTP des deux côtés (Dante en AES67 : PTP par défaut, domaine
  0 ; le 2110 souvent domaine 127). La page montre l'horloge annoncée par chaque appareil.
- Le Dante natif (hors AES67) demande une licence Audinate : il n'est pas pris en charge.

## Sauvegardes

*Ce serveur › Sauvegardes* : les réglages du Core (comptes, groupes, SSO, nom et HTTPS, cartes
SDI, réseau, flux ST 2110 et réseau, horloge, NDI, NMOS, alertes, SNMP) dans une archive
`.tar.gz`, gardée dans `/var/lib/strata-core/backups`. Une par jour (les 14 dernières), une à la
demande (avec les applis et leurs données si on le veut), et une juste avant chaque restauration.

- **Télécharger** une sauvegarde, l'**envoyer** sur un autre serveur, la **restaurer** : le Core
  redémarre sur les réglages de la sauvegarde, et chacun se reconnecte.
- L'identité du serveur (sa clé, son rattachement au cockpit) n'est restaurée que si on le
  demande : seulement pour le même serveur, réinstallé.
- Les archives contiennent des secrets (empreintes des mots de passe, clés, mots de passe du SSO,
  de l'e-mail et des serveurs de fichiers) : à garder en lieu sûr.
- **Copie vers un serveur de fichiers** : chaque sauvegarde (la quotidienne et celles faites à la
  main) est copiée sur le serveur choisi, dans un dossier au nom du serveur (ou celui qu'on
  donne) ; seules les N dernières y sont gardées (30 par défaut). Une copie ratée est retentée
  toutes les heures ; la dernière copie (réussie ou non, et pourquoi) est montrée sur la page.

## Serveurs de fichiers

*Ce serveur › Stockage* : les serveurs où le Core range des fichiers (aujourd'hui ses
sauvegardes) :

| Type | Outil | Notes |
|---|---|---|
| Partage NAS (SMB 2/3) | `smbclient` ; monté : `mount.cifs` (SMB 3) | partage + dossier ; Windows, Synology, QNAP… ; *Monter sur ce serveur* en fait une place pour les espaces des plugins |
| Export NFS (v4 ou v3) | `mount.nfs` | toujours monté par le Core ; une place pour les espaces des plugins |
| SFTP | `curl` | la clé du serveur est apprise au premier test (« Tester » la réapprend) |
| FTP / FTPS | `curl` | FTPS explicite (par défaut), implicite, ou sans chiffrement |
| WebDAV | `curl` | HTTPS ou HTTP ; Nextcloud : `remote.php/dav/files/<compte>` |
| Dossier du serveur | — | un NAS monté sur le serveur (`/mnt/…`), accessible au compte `strata` |

- **Tester** écrit un petit fichier dans le dossier, puis l'efface ; **Parcourir** liste les
  dossiers pour en choisir un.
- Les mots de passe ne sont jamais montrés ni passés en ligne de commande (fichier lisible du
  seul compte `strata`, le temps d'un envoi) ; un mot de passe gardé ne repart que vers le même
  serveur et le même compte.
- `smbclient`, `cifs-utils`, `nfs-common`, `curl` et `openssh-client` sont installés par
  l'installateur (*Réparer* les ajoute sur un serveur déjà installé ; après une mise à jour du Core
  depuis l'interface, les fichiers du système ajoutent `cifs-utils` et `nfs-common` s'ils manquent).
  S'il en manque un, seul ce type de serveur ne marche pas, et le test le dit.

### Montés par le Core (SMB, NFS)

Un export NFS, et un partage SMB avec *Monter sur ce serveur*, sont montés par le Core sous
`/mnt/strata/<id>`, par le service root `strata-mounts` (le Core n'écrit que la liste voulue,
`/etc/strata/mounts.json`, effacée une fois lue) :

- une unité systemd par serveur, `/etc/systemd/system/mnt-strata-<id>.mount`, activée
  (`remote-fs.target`) : remontée à chaque démarrage, avec `_netdev,nofail` (un NAS absent ne bloque
  jamais le démarrage) ;
- SMB : SMB 3 (`vers=3`), fichiers au compte `strata` (`uid`, `gid`, 0660/0770), utilisateur et mot
  de passe dans `/etc/strata-mounts/<id>.cred` (root, 0600 ; `DOMAINE\utilisateur` donne le
  domaine) ;
- NFS : `hard` (une écriture attend le NAS au lieu d'échouer), TCP ; les droits sont ceux de l'export
  (le compte `strata`, uid du serveur, doit pouvoir y écrire : `all_squash`/`anonuid`, ou un dossier
  à cet uid) ;
- un montage qui manque (NAS éteint, réseau coupé) est réessayé chaque minute ; la carte du serveur
  dit *Monté* ou pourquoi pas ; un espace qui y est rangé est en défaut (et lève une alerte) tant
  qu'il manque — jamais il ne retombe sur le disque local ;
- supprimer le serveur (aucun espace ne doit plus y être) le démonte et retire son unité et ses
  identifiants ; les fichiers restent sur le NAS.

Le Core et les plugins (ses processus enfants) voient ces montages : rien à régler pour eux.

Un plugin qui écrit sans pause (des enregistrements) ne va sur un serveur de fichiers que si
**Vitesse** (sur sa carte) a mesuré, par le montage, un débit d'écriture suffisant (ce que le plugin
demande, 100 Mo/s sinon).

## Remplissage des disques

*Réglages › Envoi des alertes › Seuils de remplissage* : pour chaque disque du serveur, chaque
serveur de fichiers dont la place est connue, et chaque espace de plugin qui a une limite (en % de sa
limite), une alerte au seuil d'attention (80 %) et une au seuil critique (90 %). Chacune retombe
3 points plus bas. Les jauges de *Stockage* passent à l'orange, puis au rouge.

*Arrêt des enregistrements* (activé par défaut) : un disque ou un serveur de fichiers rempli à 97 %,
ou qui n'a plus que 3 Go libres (le premier atteint), et le Core demande aux plugins qui y
enregistrent d'arrêter proprement (ceux qui le prévoient : `full` de leurs espaces, voir
[APPLIS.md](APPLIS.md)) ; l'alerte « enregistrements arrêtés : disque plein » part aussitôt. Rien
n'est effacé, aucun processus n'est tué.

## Recette

La check-list des essais sur le vrai matériel : [RECETTE.md](RECETTE.md). Les essais sans appli
(mire et bip sur une sortie, niveau du son d'une entrée) : `sudo -u strata strata-core test --help`.

## Relancé sur un serveur installé

Il propose : mettre à jour le Core, ajouter des applis, installer DeckLink / NDI, réparer (fichiers
du système et droits), désinstaller (données gardées).

## Sans écran

Les mêmes choix en options (`strata-install --help`) :

```bash
curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh \
  | sudo STRATA_ADMIN_PASSWORD='…' bash -s -- --yes --dns-name strata01.regie.exemple.fr \
      --name "Régie A" --admin admin --apps DamienP2/strata-cut --desktop-video auto
```

- `--package <archive>` : le Core depuis son archive (serveur sans internet) ;
- `--ndi --accept-ndi-license` : la bibliothèque NDI ;
- `--gpu-drivers` : le pilote NVIDIA, ou VA-API, selon les GPU présents ;
- `--update`, `--repair`, `--uninstall [--purge]` ;
- `--system-files` : seulement les fichiers du système de la version de cet installateur (ce que lance
  `strata-sysupdate` après une mise à jour du Core).

## Repartir de zéro

Relancer la commande d'installation sur un serveur installé ouvre un menu : *Désinstaller*
(données gardées) ou *Tout effacer* (données, comptes, applis et le compte `strata`). Les pilotes
(Blackmagic, NDI, NVIDIA) restent. Sans écran :

```bash
curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh | sudo bash -s -- --uninstall --purge
```

## Essai à blanc

`--root <dossier>` : tout est posé sous ce dossier, les commandes du système sont seulement écrites
au journal ; le Core, lui, est vraiment lancé (réglages, compte, applis).
