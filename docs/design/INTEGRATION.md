# Intégration d'une appli au Core — proposition

Statut : **validé** — navigation **B** (sélecteur en tête du menu), destinations du Core pour Restream,
garde-fou des ressources dans le Core. Le contrat détaillé : `docs/APPLIS.md` (« Les réglages d'une
appli : tous dans le Core »). Maquette : `docs/maquettes/reglages.html`.

## Le principe

Une appli installée sur un Core n'est pas un logiciel autonome : c'est une extension du Core.
Tout ce que le Core sait déjà faire, l'appli ne le refait pas. Elle le **déclare**, et le Core
l'affiche, le règle et le lui transmet.

| Sujet | Avant (dans l'appli) | Après |
|---|---|---|
| Comptes, groupes, SSO | déjà dans le Core | inchangé |
| Groupes et droits de l'appli | pages Groupes / Droits dans l'appli | **Core › réglages de l'appli › Accès et droits** : l'appli déclare ses droits, le Core montre la grille groupes × droits |
| Sources, destinations | déjà dans le Core | l'appli choisit parmi celles du Core (Restream : plus de liste de destinations à lui) |
| Disques, volumes, extension | page Stockage de LiveCut | **Core › Disques** seulement |
| Dossiers où l'appli écrit | choisis dans l'appli (aide root de LiveCut) | **donnés par le Core** : un dossier par espace déclaré, créé par le Core, à l'appli seule |
| Limites d'espace, conservation | page Stockage de l'appli | **Core › réglages de l'appli › Stockage** |
| Serveurs de fichiers (envois de clips) | liste propre à LiveCut | **serveurs de stockage du Core** ; l'appli confie le fichier au Core, qui fait la copie |
| Réglages propres (délai, garde-fou…) | pages de l'appli | **déclarés** par l'appli, **affichés** par le Core avec ses composants |
| Lien « Réglages » dans l'appli | ouvre ses pages | admin seulement, **redirige** vers `/reglages/applis/<id>` du Core |

## Les réglages dans le Core

Deux propositions de navigation (maquette, barre du bas) :

- **A · rail d'icônes** : une colonne étroite à gauche du menu : le Core, puis chaque appli
  installée (pastille d'état), puis « + » (Bibliothèque). Le menu change selon ce qui est choisi.
- **B · sélecteur** : un bouton en tête du menu (« Strata Core ▾ / Strata LiveCut ▾ ») qui ouvre la
  liste du Core et des applis.

Le menu d'une appli a toujours la même forme :

1. **Commun à toutes les applis**, fourni par le Core : Vue d'ensemble (service, version, journal,
   désinstaller), Accès et droits, Stockage (si l'appli déclare des espaces ou des envois).
2. **Propre à l'appli** : les sections qu'elle déclare.

## Ce que l'appli déclare (`strata-app.toml`)

```toml
[[storage]]                 # un espace où elle écrit
id = "loops"
name = "Enregistrements"
local = true                # écriture continue : un disque de ce serveur, jamais un serveur distant
keep = "programmedKeepDays" # facultatif : le réglage de conservation qui va avec (dans ses réglages)

[[storage]]
id = "clips"
name = "Clips"
local = true

[sends]                     # elle envoie des fichiers vers les serveurs de stockage du Core
name = "Envois de clips"

[[rights]]                  # ses droits, par groupe
id = "clips.create"
group = "Clips"
name = "Créer des clips"

[scopes]
sources = true              # ses droits peuvent être limités par source du Core
```

Ses réglages propres : `GET /strata/settings` renvoie les sections et leurs champs (interrupteur,
nombre avec unité, liste, durée, texte, secret, et des choix pris dans le Core : source, destination,
serveur de stockage, groupe), avec leurs valeurs ; `PUT /strata/settings` reçoit les valeurs
modifiées et répond par les erreurs champ par champ. Le Core n'enregistre rien à la place de l'appli.

## Ce que le Core donne à l'appli

- Au lancement : `STRATA_STORAGE_<ID>` = le dossier de chaque espace (créé par le Core, au compte du
  service de l'appli).
- `GET $STRATA_CORE_URL/api/apps/self` : ses espaces (dossier, limite), ses serveurs d'envoi permis,
  la grille des droits. Relu quand le Core signale un changement.
- `X-Strata-Rights` sur chaque requête relayée : les droits de la personne connectée dans cette appli.
- `POST $STRATA_CORE_URL/api/storage/send` : envoyer un fichier vers un serveur de stockage permis
  (file d'attente, progression, reprise, comme les sauvegardes).

L'appli applique elle-même la limite de chaque espace (elle sait quoi supprimer en premier) ; le Core
mesure l'occupation et alerte si elle est dépassée.

## Ordre de travail proposé (après validation)

1. Core : réglages en deux niveaux (rail ou sélecteur), sections communes d'une appli.
2. Core : espaces de stockage (dossiers créés, limites, `STRATA_STORAGE_*`), page Disques › Dossiers
   des applis, envois via les serveurs de stockage.
3. Core : droits déclarés (grille, `X-Strata-Rights`) et réglages déclarés (`/strata/settings`).
4. LiveCut, Restream, Probe : retirer leurs pages de réglages, déclarer ; l'engrenage redirige.
