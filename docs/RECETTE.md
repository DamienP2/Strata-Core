# Recette d'un serveur Strata

À dérouler sur le vrai serveur (Ubuntu 24.04, DeckLink, Intel E810, GPU). Chaque point dit quoi
faire et ce qu'on doit voir. Ce qui ne va pas : noter le numéro, ce qu'on a vu, et joindre
l'export des journaux (*Réglages › Santé › Journaux › Exporter*) ou
`journalctl -u strata-core --since "-30 min"`.

Les essais sans appli passent par `strata-core test`, sous le compte du service (les flux MXL
sont à lui) :

```bash
sudo -u strata strata-core test bars sdi/<carte>/<connecteur>     # mire + bip sur une sortie SDI
sudo -u strata strata-core test bars 2110/<flux> --format 1080i50 # mire sur un flux 2110 envoyé
sudo -u strata strata-core test tone 2110/<flux> --channels 8     # bip sur un flux de son envoyé
sudo -u strata strata-core test level sdi/<carte>/<connecteur>    # niveau du son d'une entrée
sudo -u strata strata-core test level 2110/<flux>                 # niveau d'un flux de son reçu
sudo -u strata strata-core test timecode 2110/<flux>              # timecode ATC sur un flux de données envoyé
sudo -u strata strata-core test data 2110/<flux>                  # paquets ANC d'un flux de données reçu
```

`<carte>` est l'identifiant de la carte (*Flux › SDI › Réglages*, ou `cards[].id` de
`/api/hardware/shared`), `<flux>` celui du flux 2110 (`flow-1`…). Le bip est un 1 kHz à
-18 dBFS crête : un afficheur RMS lit -21. La mire fait un éclair blanc chaque seconde, et le bip
se tait pendant cette image : sur un afficheur, l'éclair et le trou du son doivent tomber
ensemble.

## 1. Installation

| | Faire | Attendu |
| --- | --- | --- |
| 1.1 | `curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh \| sudo bash` | Toutes les étapes vertes ; `/var/log/strata-install.log` sans erreur |
| 1.2 | Desktop Video (DKMS), NDI, pilote GPU pendant l'installation ; redémarrer (MOK si Secure Boot) | `lsmod \| grep blackmagic`, `nvidia-smi` ou `vainfo` répondent |
| 1.3 | Ouvrir `http://<nom DNS>` | Écran de connexion, puis le cockpit |
| 1.4 | *Ce serveur › HTTPS* : Strata ou certificat d'entreprise | Le cadenas ; `http://` renvoie vers `https://` |
| 1.5 | `sudo reboot` | Le Core, ses applis, ses entrées et sorties reviennent seuls |

## 2. Cartes DeckLink

| | Faire | Attendu |
| --- | --- | --- |
| 2.1 | *Flux › SDI › Réglages* | Chaque carte avec son modèle, ses connecteurs ; version de Desktop Video |
| 2.2 | Connecteurs en entrée ; brancher une source 1080i50 puis 1080p50, 720p50, 2160p50 (carte 12G) | Le signal et son format suivis d'eux-mêmes, aperçu juste, timecode de la source |
| 2.3 | Débrancher, rebrancher une entrée | « Pas de signal », puis l'image revient seule ; charge du processeur basse sans signal |
| 2.4 | Source avec son embarqué (8 ou 16 canaux) ; `test level sdi/<carte>/<n>` | Le niveau des canaux de la source, le bon nombre de canaux |
| 2.5 | Connecteur en sortie ; `test bars sdi/<carte>/<n>` ; regarder sur un moniteur avec afficheur audio | La mire, 10 bits ; « avec le son » sur la tuile ; -21 RMS sur les canaux 1-2, rien ailleurs ; l'éclair et le trou du son ensemble |
| 2.6 | Couper la commande | Noir sur la sortie au bout d'une seconde, silence |
| 2.7 | Référence (black burst ou tri-level) sur la carte ; *Genlock* activé, décalage réglé | « REF verrouillée », « sorties calées dessus » ; sortie verrouillée sur un oscilloscope ; le décalage déplace bien la phase |
| 2.8 | Quatre entrées et deux sorties en même temps, 10 min | Aucune image perdue (compteurs), processeur raisonnable (*Santé › Ressources*) |
| 2.9 | Fluidité, une heure à l'antenne : la ligne *Fluidité* de chaque sortie et entrée (fenêtre du flux), ou `GET /api/hardware/fluidity` (administrateur) | Avec la REF des cartes et le PTP du même générateur : `slips` ne bouge pas, `device.referenceLocked` vrai et `device.driftPpm` à moins de 1 ppm sur chaque sortie SDI, `clock.source` « PTP » et `clock.ptpLocked` vrai ; `read.tooOld` à 0 ; `wake.maxUs` sous une demi-période, `wake.realtime` vrai ; `machine.stealPercent` à 0 (machine virtuelle) ; `mxl.historyMs` à 500. Sinon, la cause se lit dans le point : `read.late` / `read.holes` (la source écrit en retard, ou saute des images), `read.ahead` et `skipped` (dérive d'horloge), `device.repeats` / `missedTicks` / `wake.over` (le fil de sortie réveillé en retard ; `device.catchUps` : des images rattrapées sans rien répéter, `device.late` / `dropped` ou `catchUpOk` faux : la carte veut plus d'avance, essayer `STRATA_SDI_QUEUE=4`), `input.lost` (le fil d'entrée), `input.dropped` / `holes` (la source ne suit pas l'heure du serveur). Une alerte part au-delà de 5 glissements en dix minutes, ou de 5 ppm de dérive |

## 3. Horloge

| | Faire | Attendu |
| --- | --- | --- |
| 3.1 | *Système › Réseau › Interfaces* : rôle PTP, domaine du grand maître ; source PTP dans *Système › Synchro* | ptp4l verrouillé (écart < 1 µs), chrony le suit |
| 3.2 | PTP coupé | Repli NTP, une alerte |
| 3.3 | Timecode maison | Égal à celui d'un appareil verrouillé sur le même PTP (ST 2059) |

## 4. ST 2110 (Intel E810)

| | Faire | Attendu |
| --- | --- | --- |
| 4.1 | *Système › Réseau › Interfaces* : rôles des ports (Gestion, 2110 A, 2110 B, PTP) | Les ports E810 avec leur vitesse (25/100G) et leur lien |
| 4.2 | Flux reçus et envoyés par le Core : **Noyau** | Un flux reçu (2110-20 1080i50 d'un appareil de la régie) : image dans l'aperçu, 0 paquet perdu |
| 4.3 | Même chose en **AF_XDP**, puis **DPDK** (IOMMU actif, adresses des ports données, redémarrage du Core demandé) | Idem ; en AF_XDP, `systemctl status strata-mtl-manager` actif et `journalctl -u strata-mtl-manager` dit « Loaded xdp prog succ » par port ; de retour en Noyau ou DPDK (Core redémarré), le service est arrêté ; en DPDK, les ports média quittent le noyau (`ip link` ne les montre plus), le port de gestion jamais |
| 4.4 | Flux en 2022-7 (rouge + bleu) ; débrancher le câble rouge, puis le rebrancher et débrancher le bleu | Aucune image perdue ; l'état montre la patte coupée |
| 4.5 | Flux vidéo envoyé ; `test bars 2110/<flux>` ; le recevoir sur un appareil ou un analyseur | Image juste, cadencement 2110-21 accepté (pas d'erreur de buffer côté récepteur) |
| 4.6 | Flux de son envoyé (L24 1 ms, 8 canaux) ; `test tone 2110/<flux> --channels 8` | Reçu par un appareil AES67/2110-30 à -21 RMS |
| 4.7 | Flux de son reçu ; `test level 2110/<flux>` | Le niveau de la source |
| 4.7b | Flux de données envoyé (2110-40, format 1080i50) ; `test timecode 2110/<flux>` ; le recevoir sur un appareil ou un analyseur | Le timecode ATC (l'heure du serveur) lu par le récepteur |
| 4.7c | Flux de données reçu (un appareil qui envoie du timecode ou des sous-titres) ; `test data 2110/<flux>` | Les paquets (DID/SDID) une fois par image, le timecode s'il y en a |
| 4.8 | *ST 2110 › Ports média* | Débit mesuré proche de ce que demandent les flux ; place restante crédible ; alerte au-delà de 90 % |
| 4.9 | Couper un flux, en ajouter un | Les autres flux ne bougent pas (pas d'image perdue) |
| 4.10 | Flux vidéo envoyé (DPDK) reçu par un récepteur 2110 (mélangeur, moniteur) ; l'appli source arrêtée puis relancée | Image stable, sans saut ; source arrêtée : dernière image répétée à la même cadence ; `sourceLate` monte, `missedSlots` et `mtlTx.dropped` restent à 0 |
| 4.11 | Flux envoyé : réseau A seul, B seul, puis A + B ; lire le SDP | Le flux sort sur le ou les ports choisis ; SDP à une patte, ou deux avec `a=group:DUP` |
| 4.12 | Créer un flux envoyé | Préconfiguration (Complet : une vidéo, deux sons, une ANC ; Vidéo + audio ; Vidéo ; Audio), essences ajustables ; coupé au départ |
| 4.13 | Créer 6 flux reçus complets en 2022-7 (DPDK), redémarrer le Core si demandé | Tous reçus ; *Système › Réseau › ST 2110* montre les files prises et la place restante ; au-delà de la carte, la page le dit |
| 4.14 | Sortie SDI dont la source est un flux 2110 reçu (vidéo + deux sons) | Le son des deux essences sur la sortie SDI (canaux 1-2 puis 3-4) |

## 5. NMOS avec Bitfocus Buttons

| | Faire | Attendu |
| --- | --- | --- |
| 5.1 | *Système › Réseau › NMOS* activé ; Buttons sur le même réseau | Buttons voit le serveur (découverte mDNS, sans registre) |
| 5.2 | Si Buttons ne le voit pas | **À me signaler** : s'il ne sait lire qu'un registre (IS-04 Query API), j'ajoute l'inscription à un registre, en option |
| 5.3 | Brancher un récepteur du Core sur un émetteur depuis Buttons | Le flux reçu change ; badge « NMOS » dans *ST 2110* ; les autres flux ne bougent pas |
| 5.4 | Couper / rallumer un émetteur du Core depuis Buttons | Le flux s'arrête puis repart |
| 5.5 | Contrôleurs autorisés : mettre l'adresse de Buttons seule | Buttons continue ; une autre machine reçoit un refus |

## 6. GPU

| | Faire | Attendu |
| --- | --- | --- |
| 6.1 | *Système › GPU* | Modèle, pilote, encodage et décodage (NVENC/NVDEC ou VA-API) |
| 6.2 | Une sortie réseau encodée (H.264 puis HEVC, encodeur automatique) | L'encodeur matériel est choisi ; charge du GPU dans *Santé* |

## 7. Flux réseau et NDI

| | Faire | Attendu |
| --- | --- | --- |
| 7.1 | Entrée SRT (ou RTMP, HLS, RTSP) | Image et son dans l'aperçu ; reprise seule après une coupure de la source |
| 7.1 bis | Entrée YouTube (l'adresse d'un direct, ou le /live d'une chaîne) | Image et son dans l'aperçu ; « the live has not started » pour un direct à venir ; avec les cookies d'un compte si YouTube demande de prouver qu'on n'est pas un robot |
| 7.1 ter | Ce serveur › Disques | Chaque volume avec la part du Core et de chaque appli ; sur un disque LVM ou une dernière partition avec de la place libre, « La donner à ce volume » l'agrandit sans couper les applis |
| 7.2 | Sortie SRT encodée d'une entrée ; la lire avec VLC ou ffplay | Image et son ; noir et silence quand rien n'arrive |
| 7.3 | Entrées › NDI › Nouvelle entrée NDI : choisir des sources de la régie, Enregistrer | Toutes les sources du réseau sont proposées avec leur aperçu ; seules les choisies sont dans Entrées et Routage |

## 8. Santé, alertes, SNMP

| | Faire | Attendu |
| --- | --- | --- |
| 8.1 | *Envoi des alertes* : webhook ou e-mail ; débrancher une entrée SDI | Une alerte, puis sa fin au rebranchement ; dans *Journal › Alertes*, en cours puis terminée |
| 8.2 | SNMP activé ; `snmpwalk -v2c -c <communauté> <serveur>` | État du serveur, des applis, alertes |
| 8.3 | *Envoi des alertes › Seuils de remplissage* : attention à 1 % de moins que le remplissage du disque système | Alerte d'attention après le délai, jauge orange dans *Stockage* ; seuil remonté : l'alerte retombe |
| 8.4 | Un plugin qui enregistre (avec `full` dans sa fiche), *Arrêt des enregistrements* à 1 % de moins que le remplissage de son disque | Ses enregistrements s'arrêtent proprement (fichiers lisibles), l'alerte « enregistrements arrêtés : disque plein » part ; seuil remonté : il peut de nouveau enregistrer |
| 8.5 | *Serveurs de fichiers* : un export NFS, et un partage SMB avec *Monter sur ce serveur* ; Vitesse ; un espace d'un plugin sur chacun | « Monté » sur la carte (`findmnt /mnt/strata/<id>`) ; un espace qui écrit sans pause refusé tant que la vitesse n'est pas mesurée ou trop faible ; NAS débranché : espace en défaut et alerte, rien n'est écrit sur le disque local ; rebranché : remonté seul dans la minute ; après un redémarrage du serveur, remonté |

## 9. Applis et mises à jour

| | Faire | Attendu |
| --- | --- | --- |
| 9.1 | *Bibliothèque* : installer une appli depuis GitHub | Installée, activée, ouverte depuis le cockpit |
| 9.2 | L'appli lit une entrée SDI et écrit une sortie (MXL) | Image et son de bout en bout |
| 9.3 | *Mises à jour* : mettre à jour le Core | Redémarrage, nouvelle version ; entrées et sorties reviennent |
| 9.3 bis | *Mises à jour › Système* (serveur mis à jour par l'installateur) : pilote NVIDIA et noyau en attente ; « Mettre à jour et redémarrer » | Avertissement si une sortie est à l'antenne ; le serveur redémarre ; ensuite « À jour », *Système › GPU* sans « mismatch », dernière opération réussie et son journal ; les paquets retenus le restent (`apt-mark showhold`) |
| 9.4 | Couper le courant pendant 30 s, rallumer | Tout revient sans intervention |

## Ce qu'il me faut en retour

Les numéros qui ne passent pas, avec : ce qu'on a vu, le modèle exact du matériel concerné, et
l'export des journaux. Pour le ST 2110, en plus : `ethtool -i <port>` et la sortie de
*ST 2110 › Ports média*.
