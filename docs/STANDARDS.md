# Formats et standards : liste d'attente

La liste des formats et standards que le Core (réception, émission, générateur) et la sonde
doivent prendre en charge, d'après la fiche technique de référence fournie. Chaque point porte son
état :

- **fait** : pris en charge et testé ;
- **partiel** : une partie seulement (le détail le dit) ;
- **à faire** : pas encore.

L'ordre des sections ne dit pas l'ordre de réalisation : il se décide au fur et à mesure.

## Transport et réseau

| Standard | Objet | État |
|---|---|---|
| SMPTE ST 2022-6 | SDI encapsulé sur IP | à faire |
| SMPTE ST 2022-7 | redondance sur deux réseaux | fait (réception et émission 2110) |
| SMPTE ST 2110-10 | système, horodatage | fait |
| SMPTE ST 2110-20 | vidéo non compressée | fait (YCbCr 4:2:2 10 bits, progressif, entrelacé — une trame par horodatage — et PsF ; envoi en `PM=2110BPM`, `RANGE=NARROW`, colorimétrie BT.601 en SD et BT.709 au-delà, horodatage sur les époques de MTL, dernière image répétée quand la source est en retard) ; les autres échantillonnages et profondeurs de la norme (4:2:0, 4:4:4, RGB, 8 / 12 / 16 bits) sont refusés à la connexion avec un message : à faire |
| SMPTE ST 2110-22 | vidéo compressée JPEG XS | partiel (réception et émission ; profondeurs 12 et 14 bits à vérifier) |
| SMPTE RP 2110-25 | mesures de timing | partiel (reçu : écart RTP → arrivée ; envoyé : compteurs de MTL, TRoffset, TRS et VRX appliqués) ; à faire : profil mesuré d'un émetteur reçu (narrow / wide), CMAX |
| SMPTE ST 2110-30 | son PCM (AES67) | partiel (16 et 24 bits, 48 kHz, paquets de 1 ms ou 125 µs, 1 à 64 canaux) ; à faire : 44,1 / 88,2 / 96 / 192 kHz (refusés à la connexion avec un message) |
| SMPTE ST 2110-31 | AES3 sur IP (PCM ou Dolby) | à faire |
| SMPTE ST 2110-40 | données auxiliaires | fait (timecode ATC, sous-titres, AFD, SCTE 104 lus) |
| SMPTE ST 2110-41 | métadonnées rapides | à faire |
| VSF TR-07 | JPEG XS dans un TS MPEG-2 | à faire |
| VSF TR-08 | JPEG XS en ST 2110 | partiel (avec ST 2110-22) |
| VSF TR-10-0/1/2/3/4/7/11/12 | IPMX | partiel (signalisation, RTCP) ; suite : tâche IPMX (PEP, HDCP, IS-11, BCP-004) |
| IEEE 1588v2, SMPTE ST 2059-2 | PTP (multicast, profil SMPTE mixte sans négociation) | fait (multicast) ; à faire : mode mixte sans négociation |
| AMWA NMOS IS-04 / IS-05 | découverte, connexion | fait |
| AMWA NMOS IS-07 / IS-09 | événements et tally, paramètres système | à faire |

## Mesures réseau par flux (sonde)

| Mesure | État |
|---|---|
| Erreurs RTP : paquets manquants par patte, perdus après 2022-7, rejetés (SSRC, type de charge) | fait |
| IAT (écart entre paquets) : moyenne, min / max | partiel : débit de paquets (moyenne, min / max) ; l'écart paquet par paquet n'est pas remonté par MTL (DPDK) |
| Débit : moyenne, min / max | fait |
| Délai RTP → arrivée (horloge PTP) : moyenne, min / max | fait |
| Débit de paquets moyen | fait |
| DSCP (QoS) par flux | à faire (non remonté par MTL : demande une lecture des en-têtes IP) |
| TTL des paquets par flux | à faire (même raison) |

## Formats vidéo

Colonnes : format, échantillonnage, profondeur, cadences.

| Format | Échantillonnage | Bits | Cadences | État |
|---|---|---|---|---|
| 480i (NTSC) | YCbCr 4:2:2 | 8 / 10 | 59,94 | partiel (SDI) |
| 576i (PAL) | YCbCr 4:2:2 | 8 / 10 | 25 / 50 | fait (SDI, 2110) |
| 720p | YCbCr 4:2:2 | 8 / 10 / 16 | 23,98 à 60, dont 47,95 et 48 | partiel (10 bits ; 47,95 et 48 à faire) |
| 1080i | YCbCr 4:2:2 | 8 / 10 / 16 | 50 / 59,94 | fait (10 bits) |
| 1080PsF | YCbCr 4:2:2 | 8 / 10 | 23,98 à 30 | à faire |
| 1080p | YCbCr 4:2:2 | 8 / 10 / 16 | 23,98 à 60 | fait (10 bits, sauf 47,95 et 48) |
| 2Kp, 2KPsF | YCbCr 4:2:2 | 8 / 10 | 23,98 à 60 | à faire |
| 720p, 1080p | RGB 4:4:4 | 8 / 10 / 12 / 16 | 23,98 à 60 | à faire |
| 2160p | YCbCr 4:2:2 | 8 / 10 / 16 | 23,98 à 60 | partiel (10 bits, 25 / 50 / 59,94) |
| DCI-4K (4096 × 2160) | YCbCr 4:2:2 | 8 / 10 / 16 | 23,98 à 60 | à faire |
| 2160p, DCI-4K | RGB 4:4:4 | 8 / 10 / 12 / 16 | 23,98 à 60 | à faire |
| Tout format TR-05:2018, jusqu'à 4096 × 2160 à 60 i/s ; 8K à 15 i/s | YCbCr 4:2:2 | 8 / 10 / 16 | jusqu'à 60 | à faire |
| JPEG XS jusqu'à 4096 × 2160 à 60 i/s | YCbCr 4:2:2 | 8 / 10 / 12 / 14 | jusqu'à 60 | partiel |

**Couleur** : Rec. 601, Rec. 709, Rec. 2020, P3-DCI, P3-D65 ; transferts SDR, HDR PQ, HDR HLG,
HDR S-Log3, DCI. État : à faire (lecture de la signalisation SDP et ST 352, affichage, choix
manuel ou automatique dans la sonde).

**Codecs** : Apple ProRes (4444 XQ, 4444, 422 HQ, 422, 422 LT, 422 Proxy), Blackmagic IP10.
État : à faire.

## Formats audio

| Transport | Fréquences | Bits | Dispositions | État |
|---|---|---|---|---|
| ST 2022-6 | 48 kHz | 20 | mono, stéréo, quad, 5.1, 7.1 | à faire |
| ST 2022-6 | 44,1 / 48 / 96 kHz | 24 | mono, stéréo, quad, 5.1, 7.1 | à faire |
| ST 2022-6 | 48 kHz | float 32 (AC-3 / E-AC-3 décodés) | mono, stéréo, 5.1, 7.1 | à faire |
| ST 2110-30 (AES67) | 44,1 / 48 / 96 kHz | 16 / 24 | mono, stéréo, quad, 5.1, 7.1 | partiel (48 kHz, 24 bits) |
| ST 2110-30 (AES67) | 88,2 / 192 kHz | 16 / 24 | mono, stéréo, quad, 5.1, 7.1 | à faire |
| ST 2110-31 (AES3) | 44,1 / 48 / 96 kHz | 16 / 20 / 24 | mono, stéréo, quad, 5.1, 7.1 | à faire |
| ST 2110-31 (AES3) | 48 kHz | float 32 (AC-3 / E-AC-3 décodés) | mono, stéréo, 5.1, 7.1 | à faire |

**Formats codés à l'écoute** (48 kHz, sur ST 2022-6 et ST 2110-31) : AC-3, E-AC-3, E-AC-3 JOC
(Atmos), Dolby E, Dolby ED2. État : à faire.

**Mixage à l'écoute** : de et vers mono, stéréo, quad, 5.1, 7.1, 5.1.2, 5.1.4, 7.1.4, 9.1.6,
22.2 ; LFE retiré au mixage réduit ; ordre des canaux d'après les métadonnées AC-3 / E-AC-3, le
SDP NMOS ou l'ordre réglé par flux. Rendu Dolby et S-ADM vers stéréo Lo/Ro, stéréo Lt/Rt ou 5.1,
d'après les métadonnées ou en manuel. État : partiel (écoute d'un canal, d'une paire ou du mixage
de tous) ; le reste à faire.

**ADM série** : ST 2110-31 selon ST 2116 ; S-ADM sur ST 2110-41 selon ST 2127-2. État : à faire.

## Données auxiliaires à décoder

| Spécification | Objet | État |
|---|---|---|
| ST 272 | 1 à 16 canaux audio en SD-SDI | partiel (son SDI lu par la carte) |
| ST 299-1 | 1 à 16 canaux audio en HD-SDI | partiel (son SDI lu par la carte) |
| OP-42 / EN 300 706 | télétexte, sous-titres VBI (SD-SDI) | à faire |
| ST 12-1, ST 12-2 | timecode | fait |
| ST 334-1 | sous-titres CEA-708 (CDP) | partiel (CDP lu, champ 608 décodé ; services DTVCC 708 à faire) |
| CEA-608 | sous-titres | fait (roll-up, pop-on, paint-on ; texte incrusté dans la sonde ; sous-titres de test dans le générateur) |
| ST 352 | identification du signal | à faire |
| ST 2010 | SCTE 104 | partiel (présence détectée) |
| ST 2016-1, ST 2016-3 | AFD et barres | partiel (AFD lu) |
| ST 2031 | données VBI DVB / SCTE, sous-titres EBU | à faire |
| ST 2108-1 | métadonnées HDR / WCG | à faire |
| OP-47 / RDD 8 | sous-titres OP-47 | à faire |
| RP 165 | détection d'erreurs (EDH) | à faire |
| SR Live Metadata | métadonnées HDR SR Live | à faire |
| Privé : DID 53h, SDID 49h | identifiant de service (UTF-8) | à faire |
| ST 337 | données codées dans l'AES3 (Dolby) | à faire |
| ST 337 annexe A | audio codé dans des canaux PCM (AES67, 2110-30/31) | à faire |
| ST 2116 | S-ADM sur ST 2110-31 | à faire |
| ST 2127-2, ST 2127-10 | métadonnées rapides ST 2110-41 | à faire |

## Générateur de mires (appli Strata Probe)

| Format | État |
|---|---|
| ST 2110-20, YCbCr 4:2:2 10 bits : 1080i50 / 59,94 | fait |
| 1080PsF 23,976 / 24 / 25 / 29,97 / 30 | à faire |
| 1080p 23,976 à 60, dont 47,952 et 48 | partiel (sauf 47,952 et 48) |
| 2160p (3840 × 2160) | fait |
| DCI-4K (4096 × 2160) | à faire |
| ST 2110-30 : PCM 16 bits, 1 à 64 canaux par flux ; PCM 24 bits | partiel (24 bits) |
| ST 2110-31 : PCM 24 bits en sous-trames AES3 (AM824), 2 à 40 canaux, mot d'état valide | à faire |
| ST 2110-40 : timecode ST 12-1, depuis l'heure PTP (heure locale, fuseau réglable) | fait |

## Sonde : instruments et vues (appli Strata Probe)

| Élément | État |
|---|---|
| Image en temps réel | fait |
| Bandeau vidéo : transport, codec, format, HDR (auto, SDR, HLG, PQ, S-Log3), espace couleur | partiel (transport, format, choix manuel de la courbe et du gamut) ; lecture automatique à faire |
| Bandeau son : canaux, fréquence | partiel |
| Bandeau ANC : présence | partiel |
| Vumètres RMS et crête, avec maintien | fait (calés sur le son entendu) |
| Tone mapping, fausses couleurs, LUT (PQ → sRGB…), sous-titres incrustés, plein écran | fait (sous-titres : CEA-608) |
| Sonie (EBU R128, ITU-R BS.1770), goniomètre, crête vraie | fait |
| EPG des flux TS (service, programme en cours et suivant) | fait |
| Journal des événements, enregistrement PCAP | partiel (journal) ; PCAP à faire |
