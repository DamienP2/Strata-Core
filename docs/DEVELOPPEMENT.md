# Développer Strata Core

| Dossier | Contenu |
| --- | --- |
| `packages/ui` | `@strata/ui`, le design commun (banc d'essai : `npm run dev`) |
| `web` | l'interface du Core (cockpit, connexion), faite avec `@strata/ui` |
| `crates/strata-core` | ce que le Core et les applis partagent côté serveur |
| `crates/strata-core-server` | le service `strata-core` |

## Lancer le Core en local

```bash
(cd packages/ui && npm install && npm run build)
(cd web && npm install && npm run build)
cargo run -p strata-core-server -- --data-dir ./data
```

Puis `http://localhost:8080/` : la première visite, depuis la machine elle-même, crée le compte administrateur.

Pour travailler sur l'interface : `cargo run` d'un côté, `cd web && npm run dev` de l'autre (le serveur de Vite relaie `/api` vers le port 8080).

## Une appli de test dans le cockpit

```bash
mkdir -p data/apps/livecut
cat > data/apps/livecut/strata-app.toml <<'TOML'
id = "livecut"
name = "LiveCut"
version = "0.3.0"
icon = "scissors"
port = 8101

[requires]
core = ">=0.1, <1"
TOML
cargo run -p strata-core-server -- app activate livecut --data-dir ./data
```

Sans section `[run]`, le Core ne lance pas l'appli : démarrez-la à part sur son port (`127.0.0.1:8101`),
le Core la relaie. Avec `[run]`, il la lance lui-même (voir [APPLIS.md](APPLIS.md)).

## Ouvrir une appli par son sous-domaine, en local

Le relais choisit l'appli d'après le nom demandé (`livecut.<nom du serveur>`). En local, réglez le nom
du serveur dans `data/config.json` :

```json
{ "name": "Régie A", "dnsName": "strata.test", "scheme": "http" }
```

puis faites pointer `strata.test` et `*.strata.test` vers `127.0.0.1` : une ligne par nom dans
`/etc/hosts` (`127.0.0.1 strata.test livecut.strata.test`), ou dnsmasq
(`address=/strata.test/127.0.0.1`). Le cockpit est alors `http://strata.test:8080/` et LiveCut
`http://livecut.strata.test:8080/`, avec la même connexion.

## Le matériel sans le matériel

Des cartes simulées, pour travailler sur *Réglages › Matériel* :

```bash
STRATA_FAKE_DECKLINK=quad2,8kpro,duo2,minimonitor STRATA_FAKE_NICS=connectx,e810,i350 cargo run -p strata-core-server -- --data-dir ./data
```

Une carte simulée vue pour la première fois a la première moitié de ses connecteurs en entrée
(sur une vraie carte, le rôle suit le signal : un connecteur qui reçoit une image devient une entrée,
les autres sont des sorties). Chaque connecteur simulé en entrée donne une mire animée (720p25, avec timecode), partagée
dans `/dev/shm` comme une vraie entrée (`STRATA_SHARE_DIR` pour un autre dossier). Pour la lire
comme une appli :

```bash
STRATA_APP_ID=livecut cargo run -p strata-share --example read -- /dev/shm/strata-sdi-<carte>-1
```

Les GPU : `STRATA_FAKE_GPU=nvidia,intel,nouveau,amd`.

Les tests (Réglages › Tests) : `STRATA_FAKE_TESTS=1` donne des chiffres simulés à ce qui ne peut pas
tourner sans le matériel (réception et envoi ST 2110, SDI, NDI ; l'encodeur et le décodeur GPU avec
`STRATA_FAKE_GPU`). Sans lui, ces lignes restent « non mesuré ».

La fluidité : `STRATA_SDI_QUEUE` (2 à 8, 3 par défaut) règle la profondeur de la file des sorties
SDI (une image de plus : une période de marge et de latence de plus) ; `STRATA_MXL_HISTORY_MS`
(200 à 2000, 500 par défaut) l'historique des flux MXL ; `STRATA_NO_REALTIME=1` laisse les fils de
cadence à la priorité ordinaire, `STRATA_NO_MLOCK=1` ne verrouille pas la mémoire.

L'horloge : `STRATA_FAKE_CLOCK=ptp` (ou `ntp`, `none`) simule l'état de PTP et de chrony ;
`STRATA_SYSTEM_ROOT=./data/root` fait écrire les fichiers de chrony et ptp4l dans ce dossier au lieu
de `/etc`, sans rien relancer.

Le pont DeckLink (`crates/strata-decklink`) se compile avec g++ ; sans compilateur C++, le Core se
construit sans lui (avertissement). Le pilote Desktop Video n'est nécessaire qu'à l'exécution.

## Plusieurs serveurs en local

Deux Core sur la même machine, chacun son dossier de données et son port, avec deux noms qui
mènent à `127.0.0.1` (`/etc/hosts` : `127.0.0.1 strata.test strata2.test`) réglés dans *Nom et
adresses*. Sur le premier : *Serveurs › Ajouter un serveur* ; sur le second : *Rejoindre un cockpit*
avec `http://strata.test:8090` et le code. Les appels entre serveurs suivent les variables de proxy
(`HTTPS_PROXY`, `NO_PROXY`).

## Le HTTPS en local

*Réglages › Ce serveur › HTTPS › Fait par Strata*, avec un port libre (8443) : le Core fait son autorité
et le certificat de `strata.test` et `*.strata.test`, puis écoute en HTTPS sans redémarrer ; le HTTP
renvoie vers le HTTPS (sauf `localhost`). Pour que le navigateur ne prévienne plus, installez
l'autorité (`/api/https/ca.crt`) dans ses autorités de confiance. Pour revenir au HTTP sans
l'interface : `cargo run -p strata-core-server -- https off --data-dir ./data`, puis relancer.

## Enregistrer et temps réel dans l'interface

Une règle pour toutes les pages des réglages du Core (pas celles des plugins, qui gardent leur
`SaveBar`, docs/APPLIS.md) :

- **Un réglage** (un champ, un objet créé, édité ou supprimé dans une liste) n'est pas envoyé : il
  attend, comme dans AZedit. En haut, « Annuler » et « Enregistrer (n) » ; Enregistrer (ou Ctrl+S)
  ouvre le récapitulatif, une ligne par champ (page › objet › champ : avant → après), chacune
  retirable, puis applique tout. Les changements en attente sont gardés sur le serveur pour chaque
  personne (`GET/PUT /api/me/changes`, `crates/strata-core-server/src/changes.rs`) : ils survivent
  au rechargement et suivent dans un autre onglet, jusqu'à Enregistrer ou Annuler.
  - `web/src/changes/store.ts` : `usePending(kind, key, server, item)` dans une page donne la vue
    (serveur + changements), `set`/`edit`, `changed(...chemin)`, et `mark(chemin)` : le `changed`
    d'un `Field` (ou d'une `Row`) ; seuls les champs changés sont gardés (`edits.ts`, avec la valeur
    du serveur au moment du changement, et la page où ils l'ont été), le reste suit le serveur.
  - Les repères (maquette : docs/maquettes/reperes.html, « Combiné ») : l'ambre (`--unsaved`) ne
    dit que « pas encore enregistré ». Un champ changé : fond ambre pâle, point ambre, « avant :
    ~~valeur~~ » et ↺ qui ne remet que lui (`Field changed`, `Was` de @strata/ui) ; une carte ou une
    ligne : « Modifié » ou « Nouveau » (`ChangeTag`, `RowTag`, `Band dirty/fresh` ; Nouveau : contour
    gris en tirets) ; le menu, ses sections et les onglets : le nombre de changements de la page
    (`pending` de `NavItem`, `NavSection`, des onglets ; `usePendingAt`) ; « Enregistrer (n) » ambre.
  - `web/src/changes/kinds.ts` : pour chaque réglage, comment relire son document et l'écrire, et
    son rang (`order` : le matériel et les flux avant le libellé de leur source, les groupes avant
    les comptes). Un nouveau réglage s'y ajoute ; le document lu doit être celui que la page donne à
    `usePending` (sinon des conflits fantômes).
  - Supprimer un flux n'attend pas : confirmé, il part tout de suite (`settings/deleteFlow.ts`,
    `POST /api/flows/delete`), et `changes/flows.ts` retire les seuls changements qui le visaient. Un
    flux créé, pas encore enregistré (`draftsOf`), est dans les listes (« Nouveau ») et ne se retire
    que du brouillon.
  - `web/src/changes/apply.ts` : en enregistrant, chaque document est relu ; un champ changé
    ailleurs entre-temps est montré dans le récapitulatif (« Modifié ailleurs · valeur ») avant de
    confirmer ; l'écriture part avec la révision lue (`X-Strata-Rev`, `?rev=`) ; un refus reste en
    attente avec son erreur. Supprimer un objet : le champ `$delete` (`remove` du réglage).
  - Une fenêtre d'objet (source, flux) : son bouton OK garde le tout en attente.
  - Les adresses d'une interface (*Système › Réseau*, le réglage `ip`) attendent aussi : écrites
    après le reste, avec le retour arrière automatique du serveur quand on le joint par elle.
- **Un état ou une action en direct** s'applique aussitôt, jamais en attente : démarrer ou arrêter
  (interrupteurs des flux, sources, destinations, mires), prendre une source à l'antenne
  (`/api/destinations/feed`, sorties des plugins), installer, mettre à jour, retirer, télécharger,
  tester, sauvegarder et restaurer, firmware et profil des cartes, heure appliquée, grappe (inviter, rejoindre), serveurs de fichiers (secrets, montage),
  fonctions, comptes, groupes, profils et postes créés (le serveur donne leur id), mots de passe.
  Montré tout de suite,
  commande désactivée pendant l'envoi, remis comme avant avec l'erreur si le serveur refuse, aucun
  message de réussite. Côté serveur, une route qui ne change que lui (`PUT /api/hardware/switch`,
  `PUT /api/sources/enabled`…), jamais tout le document.
- **Une action** (redémarrer, sauvegarder, tester) : un bouton qui montre qu'il travaille.
- **Un redémarrage nécessaire** : le serveur le garde (`s.revs.need_core_restart`,
  `need_app_restart`) et `/api/health` le donne (`restart`) ; le bandeau du haut le dit avec son
  bouton jusqu'à ce qu'il soit fait. Pas de message qui passe.
- **Les messages** (`toast`) : seulement une erreur sans commande où la montrer, la fin d'une action
  longue, un effet invisible (« Copié »). Jamais « Réglages enregistrés ».

Le temps réel : chaque domaine (`users`, `hardware`, `alerts`, `apps`…) a une révision
(`crates/strata-core-server/src/revs.rs`), augmentée à chaque écriture de l'API (d'après
l'adresse, `revs::DOMAINS` et `MAP`) ; ce qui écrit hors de l'API appelle `s.revs.bump(domaine)`.
`/api/events` (SSE) pousse chaque changement, `/api/health` les donne toutes (secours toutes les
5 s). Une page lit avec `useResource(path, domaine)` (`web/src/resource.ts`) : relue dès que la
révision change, et après sa propre action. Une nouvelle adresse d'écriture : vérifier qu'elle tombe
dans le bon domaine (`revs::domain_of`).

## Présence et journal des actions

- **Présence** (`presence.rs`, `web/src/presence.tsx`) : chaque onglet dit sa page et s'il sert
  (`POST /api/presence` à chaque changement et toutes les 15 s ; actif : touché depuis moins de
  2 min et visible) ; son flux `/api/events?tab=…` le garde présent tant qu'il est ouvert. Sans signe
  depuis 30 s (et sans flux), il est parti. La révision `presence` fait relire la liste ; la barre
  du haut montre les autres personnes sur la même page. Une nouvelle page des réglages : lui donner
  son nom lisible dans `web/src/pages.ts`.
- **Actions** (`audit.rs`, *Journal › Actions*) : chaque écriture réussie de l'API faite par une
  personne connectée est notée d'un seul endroit (la couche `audit::track`), avec la page d'où elle
  part et, pour un réglage tenu dans un document JSON, chaque valeur avant → après. Une nouvelle
  adresse qui écrit un document : l'ajouter à `audit::FILES` (sinon l'action est notée sans ses
  valeurs) ; une action qui n'est pas « créer, modifier, supprimer » : son libellé dans
  `audit::VERBS` (et sa traduction). Les secrets ne sont jamais gardés (`audit::secret_key`,
  `secret_value` : « *** ») ; un nouveau champ secret dont le nom ne finit pas par `password`,
  `secret`, `token`, `key`… doit y être ajouté. Les connexions sont notées par `auth`, `sso` et
  `cluster` ; les écritures des applis et des serveurs entre eux ne le sont pas
  (`audit::not_an_action`).
- **Journal › Direct** : chaque ligne nouvelle est poussée par `/api/health/live` (SSE) ;
  **Journal › Alertes** : en cours, terminées (`alerts-history.jsonl`) et arrêts inattendus, en une
  liste (`/api/health/alerts/list`). **Purger** (`POST /api/health/purge`, administrateurs) : le
  journal, les actions, les alertes terminées, d'avant 7 ou 30 jours ou tout ; la purge est
  elle-même notée dans les actions.

## Vérifier avant d'envoyer

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd packages/ui && npm run build)
(cd web && npm test && npm run build)
```
