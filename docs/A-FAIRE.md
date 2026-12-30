# À faire plus tard

## Lignes parasites au retour du Kairos (ST 2110)

Constat du 2026-12-25 : de petites lignes blanches discontinues dans la mire du générateur de Probe.
Un paquet revient avec l'image d'un autre endroit. Mesuré dans la VM : 9 lignes fausses en 36 s au
retour, aucune au départ ; notre envoi était propre pour ces images (trous sous 0,1 ms, rien de perdu).
Pas exclu : la carte réseau du serveur, à l'envoi ou à la réception.

- [ ] Regarder la mire sur le Kairos lui-même (multiview, sortie SDI ou HDMI), une à deux minutes.
  Lignes visibles : à la réception du Kairos ou avant. Aucune : à sa sortie 2110 ou à notre réception.
- [ ] Relever les erreurs que le Kairos signale sur cette entrée, et sa version.
- [ ] Relancer la mesure jusqu'au bout et garder son bilan.

## Images perdues ou répétées (boucle ST 2110)

- [ ] Relire le résultat d'une heure avec les cœurs de la VM fixés, puis rendre ce réglage permanent
  ou l'annuler (il disparaît quand la VM s'éteint).
- [ ] Sur place : essayer DPDK (SR-IOV) dans Proxmox.

## Nouveaux plugins

- [ ] Prompteur : un plugin à part, retiré de Studio (texte de l'émission ou du conducteur Newsroom, vitesse,
  suivi de la voix, écran devant la caméra).
- [ ] Production : la réalisation avec un mélangeur intégré.
