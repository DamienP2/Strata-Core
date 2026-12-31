# Une appli Strata derrière le Core

Ce que le Core attend d'une appli (LiveCut, CG, Multiview, Network, Media, Call), et ce qu'il lui
donne. Les applis d'aujourd'hui sont autonomes ; chacune sera reprise pour suivre ce contrat.

## En bref

1. L'appli est **un service à part**, qui écoute sur **un port interne**, en `127.0.0.1` seulement.
2. Le Core est **la seule porte d'entrée** : `livecut.<serveur>` arrive au Core, qui relaie vers
   `127.0.0.1:<port>`, WebSocket compris.
3. L'utilisateur est **déjà connecté** : le Core l'a vérifié et dit qui il est par des en-têtes.
   L'appli n'a ni page de connexion ni comptes ; elle décide seulement des **droits** dans ses écrans.

## La fiche : `strata-app.toml`

Livrée avec chaque release de l'appli, posée dans `<données du Core>/apps/<id>/` avec ses fichiers.

```toml
id = "livecut"          # minuscules, chiffres, tirets : c'est aussi son sous-domaine
name = "Strata LiveCut"  # le Core l'affiche sans « Strata » ; l'appli garde son nom entier
version = "0.3.0"
icon = "scissors"       # une icône lucide ; le Core montre à sa place le logo du plugin (web/src/logos)
port = 8101             # son port interne, unique sur le serveur, 1024 ou plus
access = "/strata/access"  # facultatif : où elle dit si quelqu'un y a accès (voir plus bas)
home = "/strata/home"      # facultatif : elle sert d'accueil au serveur (voir plus bas ; Dashboard)

[requires]
core = ">=0.3, <1"      # les versions du Core acceptées (semver)

[run]                   # comment le Core la lance
command = "bin/strata-livecut"   # relatif au dossier de l'appli, ou absolu
args = ["serve"]

[relay]
public = ["/output/"]   # débuts de chemin servis SANS connexion (sorties pour un mélangeur, OBS…)

[gate]                  # facultatif : joignable de dehors par Strata Gate (voir « Gate »)
path = "/strata/gate"
text = "Les invités, par leur lien"
```

- Sans `[run]`, le Core ne lance pas l'appli : elle est démarrée à part (pratique en développement,
  avec `cargo run`) et le Core ne fait que la relayer.
- Deux applis actives ne peuvent pas avoir le même port.

## Publier une release installable

Le Core installe et met à jour une appli depuis les **releases GitHub** de son dépôt (*Réglages ›
Bibliothèque › Installer une appli*), ou depuis la même archive envoyée à la main (serveur sans
internet). Une release d'appli contient :

| Fichier | Contenu |
| --- | --- |
| `<id>-<version>-linux-x86_64.tar.gz` | `strata-app.toml` et les fichiers de l'appli (binaire, interface…), à la racine ou dans un seul dossier |
| `release.json` | la fiche de la release : `name` = l'id, `version`, `requires.core`, et l'empreinte de chaque fichier |
| `SHA256SUMS` | les empreintes, pour un humain |

`release.json` et `SHA256SUMS` s'écrivent avec le script du Core, en lui donnant la fiche de l'appli :

```bash
node scripts/release-manifest.mjs dist 0.3.0 livecut strata-app.toml
```

Ce que fait le Core :

- il prend **la release la plus récente qui accepte sa version** (`requires.core`), hors brouillons et
  préversions (`v0.4.0-rc.1`) ;
- il télécharge l'archive et **refuse une empreinte différente** de celle de `release.json` ;
- il vérifie que l'archive contient bien l'appli et la version annoncées, qu'elle accepte le Core, et
  que son port n'est pas déjà pris par une autre appli ;
- il la met en place d'un coup, à la place de l'ancienne version, et **relance** l'appli si elle est
  active. Ses données (`STRATA_APP_DATA`) ne sont pas touchées.

Un dépôt privé demande **une clé** : un jeton GitHub en lecture seule sur ce dépôt, donné à
l'installation, gardé sur le serveur et jamais renvoyé au navigateur ; les mises à jour s'en servent.

## Lancement

Quand l'appli est **active**, le Core la lance : la commande `[run]`, dans le dossier de l'appli, avec
ces variables :

| Variable | Exemple | |
| --- | --- | --- |
| `STRATA_APP_ID` | `livecut` | |
| `STRATA_APP_PORT` | `8101` | le port de la fiche |
| `STRATA_APP_BIND` | `127.0.0.1:8101` | **l'adresse d'écoute à utiliser** |
| `STRATA_APP_URL` | `https://livecut.strata01.regie.fr/` | son adresse publique |
| `STRATA_APP_DATA` | `/var/lib/strata-core/app-data/livecut` | son dossier de données (créé par le Core) |
| `STRATA_CORE_URL` | `http://127.0.0.1:8080` | l'API du Core, sur la machine |
| `STRATA_CORE_VERSION` | `0.3.0` | |
| `STRATA_SERVER_NAME` | `Régie A` | le nom d'usage du serveur |
| `STRATA_MXL_DOMAIN` | `/dev/shm/mxl` | le domaine MXL du Core |
| `STRATA_MXL_LIB` | `/opt/strata/lib/libmxl.so.1` | la bibliothèque MXL du Core (si elle est à côté de son programme) |
| `STRATA_ONNXRUNTIME` | `/var/lib/strata-core/gpu-libs/1.26.0/libonnxruntime.so` | ONNX Runtime GPU, si l'accélération GPU est installée (voir [L'accélération GPU](#laccélération-gpu-onnx-runtime-cuda-tensorrt)) ; son dossier est alors en tête de `LD_LIBRARY_PATH` |
| `STRATA_TENSORRT` | `/var/lib/strata-core/tensorrt/10.16.1.11/libnvinfer.so.10` | TensorRT, s'il est installé ; son dossier est aussi dans `LD_LIBRARY_PATH` |
| `STRATA_AI_MODELS` | `/var/lib/strata-core/ai-models` | le dossier des modèles d'IA téléchargés par le Core (voir [L'IA](#lia--modèles-et-services)) |

- **Arrêt** : `SIGTERM` à son groupe de processus, `SIGKILL` 10 s plus tard. L'appli doit finir
  proprement sur `SIGTERM` (fermer ses fichiers, ses entrées).
- **Plantage** : relancée après 1 s, 2 s, 4 s… 30 s au plus (de nouveau 1 s après une minute de bonne
  marche).
- **Journal** : ce qu'elle écrit sur la sortie standard et la sortie d'erreur est gardé par le Core
  (les 1000 dernières lignes dans *Réglages › Applis › <appli> › Journal*, 30 jours dans *Santé ›
  Journal*). Une ligne qui contient `ERROR` ou `WARN` dans ses premiers mots compte comme erreur ou
  avertissement.
- **Plantage** : un arrêt qu'elle n'a pas demandé laisse un rapport (90 jours) avec la fin de son
  journal.
- « En marche » veut dire que son port répond.
- **Ses processus** : *Vue d'ensemble › Utilisation* montre ce que prend chacun. Un processus lancé pour une
  tâche la nomme dans `STRATA_TASK` (`STRATA_TASK="Lecteur A · décodage ProRes"` pour un ffmpeg) ; sinon, le nom de son programme.

Aujourd'hui, ce sont des processus enfants du Core. L'installateur en fera des services systemd
(`strata-app@<id>`), qui survivront à un redémarrage du Core.

## La priorité des applis

Quand le processeur manque, ce qui reçoit les sources et tient l'antenne passe d'abord. Le Core
lance donc ses applis un cran sous lui (`nice` 5), leurs enfants (ffmpeg, navigateur) compris.

Une appli qui déclare **`[outputs]`** tient l'antenne elle aussi : elle tourne au rang du Core
(`nice` 0), ses enfants aussi. Rien d'autre à déclarer.

Ses fils de cadence (celui qui écrit chaque image dans MXL à l'heure, celui qui l'envoie) peuvent
monter plus haut eux-mêmes ; le Core lui donne :

| Variable | Exemple | |
| --- | --- | --- |
| `STRATA_RT_PRIORITY` | `5` | la priorité `SCHED_FIFO` la plus haute permise (sous les envois ST 2110 du Core) |

- Seulement des fils qui **attendent** entre deux images (une échéance, un grain) et font peu
  entre-temps ; jamais un fil de rendu ou d'encodage (ils restent au rang de l'appli).
- Un fil `SCHED_FIFO` qui calcule plus d'une seconde sans attendre arrête l'appli
  (`RLIMIT_RTTIME`) : le Core la relance.
- Refusé (`EPERM` : un service sans `CAP_SYS_NICE`) : rester tel quel.

## Sans DNS : par adresse IP

Le sous-domaine (`livecut.<serveur>`) demande une entrée DNS. Sans elle, chaque appli active est
aussi servie par le Core sur **son port + 10 000**, à l'adresse du serveur : `http://10.0.0.5:18101/`
pour une appli sur 8101. Tout ce qui arrive sur ce port part vers l'appli, avec les mêmes garanties
qu'un sous-domaine (session du cockpit, en-têtes `X-Strata-*`, chemins publics). En HTTPS si le
cockpit l'est (le certificat doit alors contenir l'adresse IP), en clair sinon.

- Arrivé au cockpit par une adresse IP (ou un nom court qui n'est pas celui du serveur), ses
  liens vers les applis prennent ce chemin ; par le nom du serveur, le sous-domaine.
- La session suit : un cookie n'est pas cloisonné par port.
- Pour l'appli, rien ne change : elle reçoit les mêmes requêtes. Elle ne doit pas supposer son nom
  d'hôte (elle utilise des adresses relatives ou `X-Forwarded-Host`).
- Le pare-feu : l'installateur ouvre 18000 à 18999 (applis sur les ports 8000 à 8999).

## Les requêtes relayées

L'appli reçoit les requêtes **telles que le navigateur les a envoyées** (chemin, méthode, corps,
`Host: livecut.<serveur>`), avec en plus :

| En-tête | Valeur |
| --- | --- |
| `X-Strata-User-Id` | l'identifiant stable du compte |
| `X-Strata-User` | son nom d'utilisateur, encodé en pourcentage |
| `X-Strata-User-Name` | son nom affiché, encodé en pourcentage (`Ann%20L%C3%A9vy`) |
| `X-Strata-Admin` | `1` s'il est administrateur des serveurs, sinon `0` |
| `X-Strata-Groups` | les identifiants de ses groupes, séparés par des virgules |
| `X-Strata-Group-Names` | leurs noms, chacun encodé en pourcentage, séparés par des virgules |
| `X-Strata-Lang` / `X-Strata-Theme` | ses choix (`fr`, `dark`…), vides s'il n'en a pas fait |
| `X-Strata-Cockpit` | l'adresse du cockpit, telle que le navigateur la voit (lien « Retour », déconnexion : `<cockpit>?logout=1`) |
| `X-Forwarded-For` / `-Proto` / `-Host` | l'adresse du navigateur, `http`/`https`, le nom demandé |

Garanties du Core :

- Sans session, l'appli **ne reçoit rien** (sauf ses chemins publics `[relay] public`, sur une
  frontière de segment : `/health` couvre `/health/…`, pas `/healthX` ; un chemin avec `..`, `//` ou
  `%2e` n'est jamais public) : une page demandée renvoie à la connexion du cockpit, qui
  ramène ensuite à la même adresse ; une requête de son code (API, WebSocket) reçoit `401`.
- Les en-têtes `X-Strata-*` envoyés par le navigateur sont **retirés** : ceux que l'appli reçoit
  viennent du Core.
- Le cookie de session du Core et son jeton `Bearer` **ne sont pas transmis**. Un autre `Bearer` (une clé propre à l'appli) passe tel quel, chemins publics compris. Les cookies propres à
  l'appli passent.
- Une modification (POST, PUT, DELETE…) ou un WebSocket envoyé par un autre site avec le cookie est
  refusé (`403`) avant d'arriver à l'appli.
- Un chemin `[relay] public` passe **sans connexion et sans identité**, même si quelqu'un est connecté.
- Un chemin `[alone] paths` s'ouvre sans connexion **depuis un poste déclaré** (voir « Un poste seul »).
- Les réponses de l'appli sont rendues **telles quelles** : ses en-têtes de sécurité (CSP…) sont les
  siens.
- Appli éteinte ou qui démarre : le Core répond `502` avec une page qui se recharge toute seule.

## Gate : une appli jointe de dehors

[Strata Gate](https://github.com/DamienP2/Strata-Gate) est un relais en DMZ. Le Core ouvre la
liaison vers lui (UDP 7443, chiffrée, chacun reconnaît l'autre à son empreinte) ; Gate n'ouvre rien
vers le Core. Une appli avec `[gate]` paraît dans *Système › Gate › Autorisations* ; autorisée, elle
répond à `https://<son id>.<domaine de Gate>`.

- Dehors, **seuls ses chemins `[relay] public` passent** ; le reste est refusé (`404`). Ces requêtes
  arrivent de la boucle locale avec `X-Strata-Gate: 1` et l'adresse de la personne dans
  `X-Forwarded-For`. Le Core retire un `X-Strata-Gate` envoyé par un navigateur.
- `GET /api/app/gate` (avec `X-Strata-App`) : l'adresse à donner dehors,
  `{url, host, turn, https, connected}`, ou `null` si elle n'est autorisée sur aucun Gate. `turn` : le
  port UDP public tenu pour son relais TURN. À redemander de temps en temps : un Gate de secours a son
  propre domaine.
- `GET <path>` (du Core seulement : boucle locale, sans `X-Strata-User-Id`, `X-Strata-Gate` ni
  `X-Forwarded-*`) : `{"udp": "127.0.0.1:<port>", "tcp": <idem>, "sessions": [{"id",
  "name", "since" (secondes, 1970), "kbps", "ms"}]}` ; ce sont les lignes de *En cours*. `udp` et
  `tcp` (où relier le port public de son relais TURN) sont facultatifs.
- `POST <path>/cut` `{"id"}` : couper cette personne ; `204`, ou `404` si elle n'est plus là.

## Le matériel du serveur

Le matériel se règle une fois, dans le Core (*Réglages › Matériel*), pour toutes les applis : une
entrée SDI est une entrée pour toutes. L'appli lit ces réglages sur la machine, sans session :

```
GET $STRATA_CORE_URL/api/hardware/shared
```

| Partie | Contenu |
| --- | --- |
| `sdi` | les cartes DeckLink : nom, modèle, présente ou non, genlock ; pour chaque connecteur (`number` = SDI n, numéro logiciel), son nom, sa fonction (`input`, `output`, `unused`), l'appareil Desktop Video (`device`) et le fichier partagé (`share`) : à lire pour une entrée captée, à écrire pour une sortie |
| `network` | les interfaces et leur adresse : `management`, `ndi`, `media1`, `media2`, `ptp` ; `mediaMode` : `redundant` (SMPTE 2022-7 : `media1` rouge, `media2` bleu) ou `separate` (deux ports indépendants) |
| `flows` | les flux ST 2110 : identifiant (`id`), nom, sens, essence, `red` (et `blue` en 2022-7), `port` (1 ou 2, ports indépendants ; pour un flux envoyé sur un seul réseau, 2 : le réseau B) ; un flux envoyé a les essences qu'on lui donne : une vidéo et une ANC au plus (`unused` : l'ANC coupée), des sons ; sans vidéo, c'est une destination son seul ; pour un flux envoyé, le fichier où publier ses images (`share`) |
| `ndi` | le dossier des réglages NDI (`configDir`), le serveur de découverte, le nom de machine |
| `ndiOutputs` | les destinations NDI prises par un plugin (Réglages › le plugin › Flux) : `id`, `name` (la source NDI), `app` (le plugin), `mxlFlow` (l'image, v210) et `audioFlow` (le son, float32 48 kHz) à écrire, `connections` (récepteurs branchés) |
| `ptp` | le domaine PTP, le décalage TAI − UTC |
| `gpus` | les GPU : fabricant, nom, pilote, nœud de rendu (`renderNode`), interface (`nvenc` ou `vaapi`), codecs encodés et décodés, prêt ou non, rôle (`role` : `all`, `encode`, `decode`, `ai`, `off` — n'y mettre que ce travail) et numéro NVIDIA (`index`, pour `-gpu` / `-hwaccel_device`, ordre PCI : `CUDA_DEVICE_ORDER=PCI_BUS_ID`) |
| `gpuMode` | la répartition choisie : `balance` (le GPU le moins chargé) ou `first` (la première carte) ; pour encoder, décoder ou rendre, demander le GPU au Core (voir [Les GPU : baux et file d'attente](#les-gpu--baux-et-file-dattente)) |
| `clock` | d'où le serveur prend l'heure (`ptp` ou `ntp`), le timecode maison (`house` : cadence interne — qui ne compte que sans synchro externe —, heure locale / UTC / décalage, drop frame et recalage quotidien des formats à 59,94 Hz) et le fuseau du serveur |

NDI : le Core donne `NDI_CONFIG_DIR` à l'appli qu'il lance ; la bibliothèque NDI y lit l'interface,
le serveur de découverte et le nom de machine, les mêmes pour toutes les applis.

Destinations NDI : plutôt que d'ouvrir un émetteur NDI elle-même, une appli écrit ses images et
son son dans les flux MXL d'une destination NDI qu'elle a prise (`ndiOutputs`), et la lance
(voir « Ses sorties : `[outputs]` ») ; le Core l'envoie en NDI (UYVY 8 bits, cadencé par
NDI, son float plan par plan, calé sur l'image comme pour les flux réseau), avec du noir quand rien
n'arrive. Les destinations se créent dans le Core (Sorties › NDI) : une appli n'en crée ni n'en retire.
Sans bibliothèque NDI, rien ne part et la page le dit ; le reste du Core tourne normalement.

## La convention d'adressage multicast

La convention d'adressage multicast des flux ST 2110 **se règle dans Network** (ses réglages) :
le Core la suit et en tire les adresses de ses propres flux envoyés. Sans Network (pas installé,
coupé ou qui ne répond pas), le Core garde la dernière convention suivie (celle par défaut sur un
serveur neuf) : ses flux envoyés ne changent pas d'adresse.

Une adresse : `{préfixe}.{E}{R}.{ID}.{F}`, et un port par norme.

- **E** (dizaine du 2e octet) : l'essence, 2 vidéo (2110-20, -22), 3 son (2110-30, -31), 4 données
  (2110-40, -41, -43).
- **R** (unité du 2e octet) : le réseau, 1 pour A (rouge), 2 pour B (bleu, SMPTE 2022-7).
- **ID** (3e octet) : l'équipement qui envoie, de 1 à 254, le même sur A et B. Celui du Core est
  `core` ; ceux des autres équipements sont rangés par Network dans la plage `ids`.
- **F** (4e octet) : le n° du flux. Pour le flux `n` : vidéo et ANC `n`,
  son 1 `2n − 1`, son 2 `2n` (les sons suivants s'adressent à la main). Au-delà de 254, l'ID suivant (réservé au même équipement) : le flux
  300 de l'ID 30 a sa vidéo en `239.21.31.46`, ses sons en `239.31.32.91` et `239.31.32.92`.
- **Port** : celui de la norme de l'essence (par défaut, la norme × 1000 : 20000, 22000, 30000…),
  toujours pair.

Depuis la machine, sans session (ou un administrateur) :

```
GET $STRATA_CORE_URL/api/hardware/convention
→ {
  "convention": {
    "prefix": 239,
    "e": {"video": 2, "audio": 3, "data": 4},
    "r": {"a": 1, "b": 2},
    "ports": {"20": 20000, "22": 22000, "30": 30000, "31": 31000, "40": 40000, "41": 41000, "43": 43000},
    "ids": [1, 254],
    "core": 1
  },
  "pattern": "239.{E}{R}.{ID}.{F}",
  "secondBytes": [21, 22, 31, 32, 41, 42],
  "senders": [
    {"group": "pgm", "name": "PGM", "n": 1, "enabled": true, "essences": [
      {"id": "pgm", "slot": "video", "part": 20, "a": "239.21.1.1:20000", "b": "239.22.1.1:20000", "used": true, "manual": false},
      {"id": "pgm-audio", "slot": "audio1", "part": 30, "a": "239.31.1.1:30000", "b": "239.32.1.1:30000", "used": true, "manual": false},
      {"id": "pgm-audio2", "slot": "audio2", "part": 30, "a": "239.31.1.2:30000", "b": "239.32.1.2:30000", "used": true, "manual": false},
      {"id": "pgm-anc", "slot": "anc", "part": 40, "a": "239.41.1.1:40000", "b": "239.42.1.1:40000", "used": false, "manual": false}
    ]}
  ],
  "revision": "1765612800.123-4096"
}
```

- **Accès** : un appel venu de la machine elle-même (`127.0.0.1`, sans en-tête de relais), comme
  `/api/hardware/shared` ; sinon, la session d'un administrateur. Autrement : 403.
- `convention.ports` : par norme (2110-20 → `"20"`) ; une norme absente vaut la norme × 1000.
- `secondBytes` : les 2e octets permis par la convention (E × 10 + R).
- `senders` : les flux envoyés du Core, son émetteur d'ID `core`. `n` : leur n° de flux (F) ; pour
  chaque essence, sa place (`slot` : `video`, `audio1`, `audio2`, `anc`), sa norme (`part`), ses
  adresses sur A et B (`null` : pas envoyée sur ce réseau), `used` (une ANC coupée garde ses
  adresses) et `manual` (une adresse saisie à la main, hors de la convention).
- **Changements** : la révision `hardware` (`/api/events`, `/api/health`) avance quand la
  convention ou les flux changent ; relire alors. `revision` est celle de `hardware.json`.
- `from` : l'id du plugin qui la tient (`"network"`) ; absent : le Core garde la sienne.

### Tenir la convention (Network)

Le plugin qui tient la convention le dit dans sa fiche, avant les tables :

```toml
convention = "/strata/convention"
```

- **Le Core la lit** chez lui, sur son port interne : `GET http://127.0.0.1:<port>/strata/convention`
  → `{"convention": {…}}` (le même objet que `convention` ci-dessus : `prefix`, `e`, `r`, `ports`,
  `ids`, `core`). Il la lit au premier tour de son gardien, puis toutes les 30 s, tant que le
  plugin est actif et lancé. Une convention invalide (préfixe hors de 224 à 239, deux essences au
  même E, port impair…) est ignorée et notée dans le journal du Core.
- **Le plugin prévient** dès qu'elle change : `POST $STRATA_CORE_URL/api/hardware/convention/changed`
  depuis la machine (sans corps) ; le Core la relit aussitôt et répond `{"convention", "revision"}`.
- Quand elle change, le Core réattribue les adresses de ses flux envoyés qui la suivaient (celles
  saisies à la main restent), les relance, met NMOS à jour et fait avancer la révision `hardware`.
- `ids` : la plage où le plugin range les équipements ; `core` : l'ID des flux du Core (dans la
  plage, réservé au Core par le plugin).
- Plusieurs plugins la déclarent : le premier par id.
- `PUT /api/hardware/convention` (administrateur) n'est permis que sans plugin qui la tient (409
  sinon : « the multicast convention is set in <nom> ») ; le Core n'a plus de page pour elle.

## Les GPU : baux et file d'attente

Un plugin ne choisit pas son GPU lui-même : il le **demande au Core**, qui le choisit avec les
mêmes règles que pour ses propres tâches (le rôle de chaque carte, ce qu'elle sait encoder ou
décoder, sa charge, la répartition *Équilibrée* ou *Première carte*) et le montre dans *Utilisé par*
de *Réglages › Système › GPU*. Deux sortes de demandes :

- **temps réel** (un direct, un relais, une sortie à l'antenne) : servi **tout de suite** et
  **jamais mis en pause** ; une carte, ou le processeur si aucune n'a de place ;
- **file d'attente** (extraction, export, transcodage, proxy) : le Core le démarre quand une carte a
  de la place — au plus *Simultanés par carte* travaux à la fois sur une carte (2 par défaut), et
  seulement dans ce que le temps réel laisse au-delà de la *Réserve temps réel* (30 % de l'encodeur
  et du décodeur par défaut, toujours gardés libres pour qu'un direct qui arrive ait sa place).
  Quand le temps réel mord sur sa réserve, le Core met en pause le travail le plus récent de la
  carte (puis un autre s'il le faut), et le reprend quand la place revient. L'ordre, la pause et la
  reprise à la main, l'annulation se font aussi depuis la page (onglet *File d'attente*).

Depuis la machine seulement, l'appli nommée par `X-Strata-App` (son `STRATA_APP_ID`), installée et
active.

**Demander** :

```
POST $STRATA_CORE_URL/api/hardware/gpus/leases
X-Strata-App: livecut
{"name": "Export « Météo 20h »", "task": "H.264 → MP4 web", "work": "encode", "codec": "h264",
 "format": "1080p25", "realtime": false, "priority": 0, "pids": []}
```

| Champ | |
| --- | --- |
| `name` | ce que c'est, montré sur la page (120 caractères au plus) |
| `task` | ce qu'il fait, en clair (`MPEG-2 → H.264`) ; sinon le travail, le codec et le format |
| `work` | `encode`, `decode`, `render` (le rendu : une carte au rôle « tout ») ou `ai` (un modèle d'IA : une carte au rôle « tout » ou « IA ») |
| `codec` | le codec encodé ou décodé (`h264`, `hevc`, `av1`, `vp9`…) : seule une carte qui le sait est choisie |
| `format` | `1080p50`… (pour la page) |
| `api` | `nvenc` ou `vaapi` pour imposer l'interface ; absent : n'importe laquelle |
| `realtime` | `true` (par défaut) : temps réel ; `false` : la file d'attente |
| `priority` | file d'attente : plus grand passe devant (−100 à 100, 0 par défaut) |
| `pids` | ses processus (ffmpeg…) : mesurés sur une carte NVIDIA, et pas comptés deux fois sur la page |

**Réponse** (la même à chaque battement) :

```
{"id": "…", "state": "running", "realtime": false, "position": null, "beat": 2, "expires": 15,
 "gpu": {"pci": "0000:3b:00.0", "name": "NVIDIA RTX A4000", "api": "nvenc", "index": 0, "node": null}}
```

- `gpu` : la carte où travailler — `api` `nvenc` : `index` pour `-gpu` / `-hwaccel_device`
  (`CUDA_DEVICE_ORDER=PCI_BUS_ID`) ; `api` `vaapi` : `node`, le nœud de rendu
  (`-vaapi_device /dev/dri/renderD128`). `null` alors que `state` vaut `running` : le **processeur**
  (aucune carte n'a de place, ou aucune ne sait le faire).
- `state` : ce que le plugin doit faire **maintenant** —

| `state` | |
| --- | --- |
| `queued` | attendre, ne rien lancer (`position` : sa place dans la file, 1 = le prochain) |
| `running` | travailler sur `gpu` ; reprendre s'il était en pause |
| `paused` | se mettre en pause en gardant où il en est (par exemple `SIGSTOP` sur son ffmpeg, `SIGCONT` à la reprise, ou s'arrêter et repartir de là) |
| `cancelled` | arrêter et oublier ce travail (annulé depuis la page) ; inutile de rendre le bail |

**Battement** : toutes les `beat` secondes (2), avec l'avancement s'il y en a un — la réponse est
celle d'en haut, à appliquer :

```
POST $STRATA_CORE_URL/api/hardware/gpus/leases/<id>
X-Strata-App: livecut
{"progress": 64.5, "speed": 3.4, "eta": 42, "pids": [4242]}
```

`progress` en %, `speed` en × le temps réel, `eta` en secondes restantes, `pids` s'ils ont changé ;
tous facultatifs (un corps vide suffit). C'est un **état, pas un ordre** : un battement perdu ne
change rien, le suivant dit la même chose. Le plugin compare `state` et `gpu` à ce qu'il fait et
s'y conforme — un bail temps réel dont la carte change de `gpu` (son rôle a changé) repart sur la
nouvelle ; un travail en pause renvoyé à `queued` (sa carte ne prend plus ce travail) repart de zéro
sur la carte qui lui sera donnée.

Sans battement depuis `expires` secondes (15), le bail est rendu : la réponse suivante est `404` —
s'arrêter, ou redemander. Après un redémarrage du Core, tous les baux sont perdus de la même façon.

**Rendre** le bail à la fin (fini, arrêté, en échec) :

```
DELETE $STRATA_CORE_URL/api/hardware/gpus/leases/<id>
X-Strata-App: livecut
```

`GET /api/hardware/gpus/leases` (avec `X-Strata-App`) : les baux du plugin, pour les retrouver
après un redémarrage du plugin.

Exemples : LiveCut prend un bail temps réel par direct encodé, et dépose ses exports dans la file ;
Restream un bail temps réel par destination qui transcode ; un plugin d'extraction d'archives dépose
un travail par lot (`priority` pour l'urgent), se met en pause et reprend selon `state`, et donne
son avancement à chaque battement.

## L'accélération GPU (ONNX Runtime, CUDA, TensorRT)

Un plugin n'embarque ni ONNX Runtime ni CUDA : le **Core** les installe une fois pour tout le serveur,
depuis *Réglages › Système › GPU* (bouton « Installer », visible avec une carte NVIDIA, Linux x86_64).
Ce sont les wheels officielles de PyPI, vérifiées (empreinte SHA-256 de PyPI), dont seules les
bibliothèques utiles sont gardées, à plat, dans `<données du Core>/gpu-libs/<version>/` :

| Bibliothèque | Version |
| --- | --- |
| ONNX Runtime GPU (`libonnxruntime.so`, fournisseurs CUDA et partagé) | 1.26.0 (la dernière pour CUDA 12) |
| CUDA runtime, cuBLAS/cuBLASLt, cuFFT, cuRAND, nvJitLink, NVRTC | CUDA 12.9 |
| cuDNN | 9.29 |

Environ 2 Go à télécharger, 3,1 Go sur le disque. CUDA 12 demande un pilote NVIDIA 525 ou plus récent.

**TensorRT** (depuis le Core 0.5.146) s'installe à part, sur sa propre ligne de la même carte
(installer, mettre à jour, supprimer, avec avancement et annulation) : les bibliothèques de TensorRT 10
(`libnvinfer`, son greffon, l'analyseur ONNX, les ressources de construction des moteurs) prises de la
wheel officielle de NVIDIA (`tensorrt-cu12-libs` 10.16.1.11, sur `pypi.nvidia.com`, taille et empreinte
SHA-256 fixées dans le Core), dans `<données du Core>/tensorrt/<version>/`. Environ 4,3 Go à
télécharger. Il s'appuie sur cudart, cuBLAS et cuDNN d'ONNX Runtime : installer ONNX Runtime d'abord.
Le fournisseur TensorRT d'ONNX Runtime (`libonnxruntime_providers_tensorrt.so`) est gardé avec ONNX
Runtime ; une installation d'ONNX Runtime plus ancienne qui ne l'a pas est proposée à la mise à jour.

Le contrat, pour chaque plugin lancé par le Core quand c'est installé :

- `STRATA_ONNXRUNTIME` : le chemin de `libonnxruntime.so` ; le charger tel quel (avec le crate `ort` :
  `ort::init_from(chemin)`, fonctionnalité `load-dynamic`), avant `ORT_DYLIB_PATH` ou la bibliothèque
  du système ;
- `LD_LIBRARY_PATH` : ce dossier en tête (puis celui du Core, s'il en a un), pour que le fournisseur
  CUDA d'ONNX Runtime trouve cudart, cuBLAS, cuDNN, cuFFT et cuRAND. Un plugin qui embarque ses
  propres bibliothèques CUDA 12 les charge par son `RPATH`, ou passe derrière celles-ci (même version
  majeure : compatibles) ;
- `STRATA_TENSORRT` : le chemin de `libnvinfer.so.10`, si TensorRT est installé (son dossier est
  aussi dans `LD_LIBRARY_PATH`) : le fournisseur TensorRT d'ONNX Runtime le trouve ainsi ;
- sans installation, aucune n'est donnée (`LD_LIBRARY_PATH` reste celui du Core) : le plugin
  calcule sur le processeur, et dit pourquoi en renvoyant vers *Core › Système › GPU*.

Ces variables sont lues au **lancement** : après une installation ou une suppression, les plugins
déjà en marche ne sont **pas** relancés d'office (l'un d'eux peut être à l'antenne). Le bandeau
« redémarrage nécessaire » les nomme et propose de les relancer ; un plugin arrêté ou relancé autrement
le prend aussi. Supprimer laisse les plugins en marche avec ce qu'ils ont déjà chargé.

API (administrateurs) : `GET /api/hardware/gpus` (champ `accel` : `installed`, `job` avec `done` /
`total` / `error`, `outdated` ; `tensorrt` : la même chose pour TensorRT),
`POST /api/hardware/gpus/accel` `{"action": "install" | "cancel" | "remove", "runtime": "onnxruntime" | "tensorrt"}`
(`onnxruntime` sans `runtime`).
Le téléchargement passe par le proxy HTTPS du système (`HTTPS_PROXY`, `ALL_PROXY`, sinon
`/etc/environment`).

## L'IA : modèles et services

Depuis le Core 0.5.146. Le Core **gère** les modèles d'IA (catalogue, téléchargement, choix) ; le
plugin les **fait tourner** dans son propre processus (la vidéo temps réel ne passe pas par le Core).
Page : *Réglages › Système › IA* (onglets *Modèles locaux* et *Services*).

### Ses besoins : `[[ai]]`

```toml
[[ai]]
id = "people.matte"              # minuscules, chiffres, . - _ ; unique dans la fiche
name = "Découpe des personnes"   # montré sur la page
models = ["modnet-yolox", "sam2.1-tiny", "maxine-aigs"]   # ceux du catalogue du Core qu'il sait faire tourner
default = "modnet-yolox"         # facultatif : sinon le premier
notify = "/strata/ai"            # facultatif : où le Core dit le modèle choisi (sinon /strata/changed)
test = "/strata/ai/test"         # facultatif : où le Core demande d'essayer un modèle (bouton « Tester »)
```

Un plugin ne voit sur la page que ses besoins ; un modèle du catalogue n'y est que si un besoin le
nomme. Le catalogue du Core (`crates/strata-core-server/ai-models.json`) :

| id | Modèle | Licence | Moteur | Mémoire GPU (estimée) | Fichiers |
| --- | --- | --- | --- | --- | --- |
| `modnet-yolox` | MODNet + détection (YOLOX-S) | Apache-2.0 | `onnxruntime` | 600 Mo | `modnet.onnx`, `yolox_s.onnx` |
| `sam2.1-tiny` | SAM 2.1 tiny | Apache-2.0 | `onnxruntime` | 1,5 Go | `vision_encoder.onnx` (+ `.onnx_data`), `prompt_encoder_mask_decoder.onnx` (+ `.onnx_data`) |
| `maxine-aigs` | NVIDIA Maxine | NVIDIA AI Enterprise (clé de licence) | `tensorrt` | 1,3 Go | fournis à la main (voir plus bas) |
| `whisper-small` | Whisper small | MIT | `onnxruntime` | 1,1 Go | `encoder_model.onnx`, `decoder_model_merged.onnx`, `tokenizer.json`, `config.json`… |

Chaque fichier téléchargé a son adresse figée (une révision précise) et son empreinte SHA-256 : le
Core le vérifie avant de le mettre en place (`<STRATA_AI_MODELS>/<modèle>/`, dans `.partial-<modèle>`
puis renommé d'un coup ; annulable ; refusé s'il ne correspond pas). Maxine n'a pas de téléchargement
public : l'administrateur pose les fichiers du SDK dans `<STRATA_AI_MODELS>/maxine-aigs/` (le dossier
est montré dans *Détails*), puis entre sa clé de licence ou choisit *Évaluation* (90 jours).

### Le modèle choisi

Pour chaque besoin, le plugin reçoit le même objet :

```json
{"need": "people.matte", "model": "modnet-yolox", "name": "MODNet + détection",
 "runtime": "onnxruntime", "ready": true, "why": null,
 "dir": "/var/lib/strata-core/ai-models/modnet-yolox",
 "files": {"modnet.onnx": "/var/lib/strata-core/ai-models/modnet-yolox/modnet.onnx",
           "yolox_s.onnx": "/var/lib/strata-core/ai-models/modnet-yolox/yolox_s.onnx"},
 "gpuMb": 600, "gpu": {"pci": "0000:01:00.0", "index": 0, "name": "NVIDIA RTX A4000"},
 "key": null, "evaluation": false}
```

- `ready` : le modèle est là et son moteur installé (et, s'il en demande une, sa licence est
  valable) ; sinon `why` dit pourquoi (`the model is not downloaded`, `ONNX Runtime is not installed`,
  `TensorRT is not installed`, `the model needs a licence key`…) et le plugin ne charge rien (ou
  calcule autrement) ;
- `files` : nom → chemin (un modèle fourni à la main : ce qu'il y a dans son dossier) ;
- `runtime` : `onnxruntime` (avec `STRATA_ONNXRUNTIME`) ou `tensorrt` (`STRATA_TENSORRT`) ;
- `gpu` : la carte des modèles choisie par le Core (une carte NVIDIA au rôle « IA » s'il y en a,
  sinon au rôle « tout », selon la répartition) ; `index` pour CUDA (`CUDA_DEVICE_ORDER=PCI_BUS_ID`) ;
  `null` : pas de carte (le processeur) ;
- `key` : la clé de licence (Maxine), donnée au plugin seulement ; `evaluation` : l'évaluation court.

Où le plugin le lit :

- **au lancement** : `GET $STRATA_CORE_URL/api/apps/<id>/runtime`, champ `ai` : `{<besoin>: <objet>}` ;
- **à chaque changement** (un autre modèle choisi, un modèle téléchargé ou effacé, une clé entrée, un
  moteur installé, le rôle des cartes changé) : `POST <port><notify>` avec l'objet du besoin ; le
  plugin **change de modèle sans redémarrer** et répond `200`. Sans `notify` :
  `POST /strata/changed`, puis il relit son runtime.

Un moteur installé après le lancement du plugin : ses variables ne sont lues qu'au lancement (le
bandeau « redémarrage nécessaire » le nomme).

**Essayer** (facultatif, `test`) : le bouton *Tester* de la page envoie `POST <port><test>` avec
l'objet d'un modèle (pas forcément le choisi) ; le plugin le charge à part, le fait tourner sur une
image de test et répond `{"ms": 7.8}` (temps par image) ou `{"speed": 3.2}` (× le temps réel), ou
`{"error": "…"}` (60 s au plus).

**Ce qu'il a chargé** : le plugin le dit au Core (depuis la machine, `X-Strata-App`) ; la page GPU le
montre dans *Utilisé par* (étiquette « IA ») et la page IA marque le modèle « Chargé » :

```
POST $STRATA_CORE_URL/api/ai/loaded
X-Strata-App: graphics
{"need": "people.matte", "model": "modnet-yolox", "gpu": "0000:01:00.0", "memoryMb": 640}
```

`gpu` et `memoryMb` facultatifs (sans `memoryMb`, l'estimation du catalogue) ; `"model": null` :
plus rien de chargé. Oublié quand le plugin s'arrête ou est relancé : à redire après chaque chargement.
La mémoire dite est retirée de la ligne des processus du plugin (pas comptée deux fois).

### Les services

L'onglet *Services* : des **fournisseurs** (l'API d'Anthropic avec une clé, ou un serveur
compatible OpenAI local par son adresse : vLLM, llama.cpp, Ollama…), des **connecteurs MCP** (adresse
HTTP « streamable », jeton facultatif ; le Core s'y connecte pour montrer leur état et leurs outils)
et, pour chaque plugin, ceux qu'il a le droit d'utiliser (rien par défaut). Clés et jetons sont
gardés dans `<données>/ai.json` (lisible par le seul compte du Core) et ne sont jamais renvoyés au
navigateur (il n'en voit que la fin).

Le plugin demande ce qui lui est permis (depuis la machine, `X-Strata-App`) :

```
GET $STRATA_CORE_URL/api/ai/granted
X-Strata-App: graphics
→ {"services": [
    {"id": "p…", "name": "Claude", "kind": "anthropic", "url": "https://api.anthropic.com", "key": "sk-ant-…"},
    {"id": "p…", "name": "LLM local", "kind": "openai", "url": "http://127.0.0.1:8000", "key": null},
    {"id": "c…", "name": "Rédaction", "kind": "mcp", "url": "https://mcp.exemple.fr/mcp", "token": "…"}]}
```

Il appelle lui-même le service. Une permission donnée ou retirée, un service coupé ou supprimé :
`POST /strata/changed`, et il redemande.

## Le timecode maison

Le Core tient l'heure du serveur sur le PTP (ou le NTP), et toutes les machines tenues par le même
leader ont la même heure. Le timecode maison s'en **calcule** : une appli n'a besoin ni de câble LTC
ni de lire le timecode d'une entrée. Avec `clock` de `/api/hardware/shared` :

```rust
use strata_core::timecode::{house_timecode, HouseClock, TcRate};

let house: HouseClock = serde_json::from_value(shared["clock"]["house"].clone())?;
let tz = shared["clock"]["timezone"].as_str().unwrap_or("UTC");
let tai = shared["ptp"]["taiOffset"].as_u64().unwrap_or(37) as u32;
let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as i128;
// À la cadence du flux qu'il date : 1080i50 ou 1080p50 → 25 ; 1080i59.94 → 29,97.
let tc = house_timecode(now, &house, TcRate::of_rate((50, 1)), tz, tai); // 13:53:20:08
```

Le timecode maison est une heure, que chaque flux compte à sa cadence. Le format (720p50,
1080i50, 2160p50…) est celui de chaque flux ; la synchro (PTP, référence) est commune. Sans
synchro externe (ni PTP ni référence sur une carte SDI), le serveur tourne à sa **cadence
interne** (`house.rate`) : c'est elle que comptent le timecode, le noir des sorties au repos et
les flux sans format.

- Aux cadences entières (25, 30, 24), c'est l'heure du jour comptée en images.
- En 29,97 et 23,98, le timecode compte les images depuis le **recalage quotidien** (SMPTE ST
  2059-1), en drop frame si réglé ; leurs instants sont alignés sur l'époque PTP.
- *Réglages › Système › Synchro* compare le timecode de chaque entrée SDI à celui de la maison,
  compté à la cadence de l'entrée.

## Les flux vidéo : MXL

Les images circulent entre le Core et les applis par **MXL** (Media eXchange Layer, EBU DMF /
Linux Foundation) : des flux en mémoire partagée, sur le serveur, sans passer par le réseau.

- **Le domaine** : `mxl.domain` dans `/api/hardware/shared` (en général `/dev/shm/mxl`). `mxl`
  vaut `null` quand MXL n'est pas installé : le Core retombe alors sur `strata-share` (plus bas).
- **Les entrées** (SDI captées par le Core, ST 2110 reçues par le Core) : un flux par entrée, son
  identifiant dans `mxlFlow` du connecteur (`sdi`) ou du flux (`flows`). L'appli le **lit**. Le son
  embarqué d'une entrée SDI : `audioFlow` du connecteur (float32 48 kHz, autant de canaux que la
  carte en donne : 16, 8 ou 2), posé à l'instant de son image.
- **Les sorties** (SDI, flux ST 2110 envoyés) : `mxlFlow` du connecteur réglé en sortie, ou du flux
  ST 2110 sortant. L'appli **écrit** ce flux (son `label` est le nom montré dans les réglages) ; le
  Core l'envoie (SDI en 10 bits, calé sur la référence de la carte ; du noir quand rien n'arrive)
  et l'aperçu des réglages le montre. **Avec MXL, une appli n'ouvre jamais une sortie DeckLink
  elle-même.** Exemple : `crates/strata-mxl/examples/send.rs` (chaque image dans le grain de
  son instant : `strata_mxl::Pacer::wait` attend l'instant du prochain grain et rend son index,
  `write_uyvy_at` / `write_v210_at` l'y posent ; jamais « écrire puis dormir une période »).
  Le son de la sortie SDI : l'appli écrit `audioFlow` du connecteur (float32 48 kHz, autant de
  canaux qu'elle veut) ; le Core l'embarque avec l'image, rangé dans les canaux de la carte (16,
  8 ou 2 : en trop, ignorés ; en moins, silence), du silence quand rien n'arrive. Pour un son
  calé à l'image près, l'écrire à l'instant de son image, juste après elle :
  `audio.write_at(video.last_frame_audio_index().unwrap(), &pcm)` (1920 échantillons par image
  en 25 i/s ; 1601 ou 1602 en 29,97). Un son écrit au fil du temps (`write_interleaved`) passe
  aussi, une image et demie plus tard. `audio` de `playout` dans `/api/hardware/outputs` dit si
  le son arrive. Exemple : `crates/strata-mxl/examples/tone.rs`.
- **ST 2110** : quand *Système › Réseau › ST 2110* confie les flux au Core (noyau, AF_XDP ou
  DPDK, avec Intel Media Transport Library), le Core reçoit les flux entrants (2022-7 compris) et
  envoie les sortants : l'appli ne touche jamais le réseau, elle lit et écrit `mxlFlow` du flux
  comme pour le SDI. Vidéo (2110-20) : v210, cadencée ST 2110-21, du noir quand l'appli n'écrit
  pas. Son (2110-30) : un flux audio MXL (float32 48 kHz, `channels` canaux), en L24 ou L16 sur le
  réseau (`bits`, paquets de `ptimeUs`), du silence quand l'appli n'écrit pas. Données annexes
  (2110-40 : timecode ATC, sous-titres, SCTE-104…) : un flux de données MXL `video/smpte291`, un
  grain par image (par trame en entrelacé, comme la vidéo), au rythme de `format` ; des blocs
  vides quand l'appli n'écrit pas. `io` de `/api/hardware/flows` dit ce qui passe (paquets reçus,
  perdus, et par réseau rouge / bleu). Réglé sur « Non », les applis reçoivent et envoient
  elles-mêmes, comme avant.
- **Format des flux ST 2110** : un flux vidéo reçu sans `format` le lit dans ses paquets (720,
  1080, 2160 ou 4320 lignes, sur le premier réseau ; pas la définition standard ni le JPEG XS,
  qui gardent un format choisi) et le relit quand la source en change : `io.format` de
  `/api/hardware/flows` dit le format trouvé. Un flux connecté par NMOS garde celui de son SDP.
  Un flux envoyé suit ce qu'on lui écrit : quand l'appli (ou la source choisie) écrit `mxlFlow`
  dans un autre format, le Core rouvre le flux à ce format, son SDP et sa ressource NMOS avec ;
  rien n'est à régler. Tant que rien n'est écrit, il garde son dernier format.
- **JPEG XS (ST 2110-22)** : un flux vidéo peut être compressé (`codec: "jpegxs"`, `bpp` : bits par
  pixel, 4 par défaut, soit 5:1 environ). Rien ne change pour l'appli : le flux MXL reste en v210,
  le Core code et décode (greffon SVT-JPEG-XS de MTL). Proposé si la fonction est active.
- **IPMX** (fonction à activer) : les flux envoyés portent la signalisation IPMX (SDP « IPMX »,
  horloge de référence PTP ou `localmac` sans PTP) et leurs rapports RTCP (TR-10-1 : un par
  image, ou toutes les 10 ms pour le son, avec le bloc d'information IPMX) ; leurs images partent
  à l'instant de leur horodatage RTP. Rien ne change pour l'appli.
- **Latence de lecture des sorties** : le Core lit ce que l'appli écrit pour une sortie (SDI,
  NDI, ST 2110, flux réseau) trois images derrière l'image en cours, la même pour toutes : l'image
  N peut être écrite dans le grain N jusqu'à deux images en retard sans être répétée. Un grain
  resté vide fait répéter l'image d'avant ; la latence ne change pas. Une source plus en retard
  encore la fait monter d'une image (200 ms au plus) ; elle redescend, une image sautée par
  cran, quand la source est de nouveau à l'heure depuis dix secondes.
- **L'historique des flux : 500 ms.** MXL garde de chaque flux un anneau d'images ; le Core règle
  sa profondeur à 500 ms (200 par défaut dans MXL) en écrivant `options.json` à la racine du
  domaine avant d'ouvrir MXL : `{"urn:x-mxl:option:history_duration/v1.0": 500000000}`. La
  latence ne change pas ; c'est ce qui laisse la lecture « trois images derrière, deux de recul »
  tenir dans l'anneau à 25 et 30 images/s (11 images lisibles en 25p, 12 en 1080i50, 24 en
  1080p50 ; 4 avec 200 ms). Ce qu'une appli doit en retenir :
  - elle n'écrit **jamais** `options.json` ; sa `libmxl` le lit en ouvrant le domaine, et crée
    ses flux à cette taille. Un flux garde la taille de sa création : au premier démarrage du
    Core après ce réglage, les flux sans écrivain sont effacés, et une appli restée en marche
    recrée les siens à sa relance ;
  - la mémoire par flux (`/dev/shm`) : 69 Mo en 1080i50, 138 Mo en 1080p50, 553 Mo en 2160p50 ;
    le son : une seconde allouée, 500 ms lisibles derrière la tête ;
  - un lecteur ne suppose ni 200 ni 500 ms : la taille de l'anneau se lit dans le flux
    (`grainCount` de `mxlFlowConfigInfo`, `VideoReader::ring_grains`), le plus vieux grain lisible
    est `tête − grainCount + 2` ;
  - un écrivain pose l'image N dans le grain N, à son heure (`write_*_at`, `strata_mxl::sync::place`) : jamais en
    avance sur l'instant, deux images de retard au plus. « Le grain de maintenant » est celui dont
    la période contient l'instant (index arrondi en dessous, `strata_mxl::grain_at`) ;
    `mxlGetCurrentIndex` arrondit au plus proche, une demi-période plus tôt.
  `STRATA_MXL_HISTORY_MS` (200 à 2000) change la valeur pour un essai.
- **Ce que le Core fait de la gigue** : la sortie SDI remplit la file de la carte (trois images
  planifiées, deux périodes d'avance) à chaque top, et rattrape d'un coup les tops que son fil a
  ratés : une image n'est répétée à l'antenne que si cette file s'est vidée. L'entrée SDI garde
  quatre images entre le pilote et le Core, datées par l'horloge de la carte. L'envoi NDI est
  cadencé par la grille de MXL (il ne glisse pas contre les flux) ; une source NDI reçue passe par
  une réserve de deux images, asservie. Ces fils tournent en temps réel. Ce qu'il reste se lit
  dans `fluidity` de chaque état (`/api/hardware/outputs`, `/inputs`, `/ndi/outputs`,
  `/api/sources/status`, `/api/streams`) et dans `GET /api/hardware/fluidity` (administrateur) :
  images répétées, sautées ou perdues par cause, gigue du fil, file et dérive de la carte.
- **Calage image/son (ST 2110)** : l'image et le son restent calés comme l'appli les a écrits
  dans MXL (son posé à l'instant de l'image, `last_frame_audio_index`). À l'envoi, chaque image
  et chaque bloc de son porte comme horodatage RTP son instant dans MXL plus une avance fixe, la
  même pour tous les flux (la marge d'envoi plus trois images : 100 ms en 1080p50, 160 ms en
  1080i50 et en 25p ; 80 ms au moins) ; à la réception, chacun est posé
  dans MXL à l'instant de son horodatage (PTP, ST 2059), pas à son arrivée. Un émetteur sur une
  autre horloge : posé à l'arrivée. Mesuré en boucle (mire et bip coupé, `strata-core test bars
  2110/<vidéo> --audio 2110/<son>` puis `strata-core test sync 2110/<vidéo reçue> 2110/<son
  reçu>`) : 0,00 ms en 720p50 et 576i50, avec et sans IPMX.
- **Fonctions du Core** : `features` de `/api/hardware/shared` dit lesquelles sont actives
  (`st2110`, `jpegxs`, `ipmx`, `ipmx-privacy`, `hdcp`, `dante`, `ndi`, `streams`) ; une appli
  n'offre que celles-là (réglées dans *Réglages › Fonctions*).
- **Flux 2110 groupés** : un flux 2110 réunit une vidéo, des sons et des données annexes (champ
  `group` commun dans `/api/hardware/flows`). Chaque essence a son flux MXL, `2110/<id>` d'après
  l'`id` de l'essence : à la création, `<flux>` pour la vidéo, `<flux>-audio`, `<flux>-audio2`…
  pour les sons, `<flux>-anc` pour les données. Le SDP d'une essence :
  `GET /api/hardware/flows/<id>/sdp`.
- **Données annexes** (`strata_mxl::anc`) : un grain porte la charge RFC 8331 à partir du champ
  *Length* (le format de MXL) ; `anc::encode` / `anc::decode` la font et la lisent (paquets ST 291 :
  ligne, DID, SDID, mots sur 8 bits ; parité et somme de contrôle calculées), `atc_packet` et
  `atc_timecode` pour le timecode. Écrire : `mxl.data_writer(id, nom, cadence)` puis
  `write(&paquets, champ)` (champ F : 0 progressif, 2 / 3 première / seconde trame) ; calé sur
  une image : `write_at(video.last_index().unwrap(), …)`, le flux de données à la cadence des
  grains vidéo. Lire : `mxl.data_reader(id)` puis `next_grain()`, dans l'ordre. Essais :
  `strata-core test timecode 2110/<flux>`, `strata-core test data 2110/<flux>`.
- Une appli peut aussi lire le flux qu'une autre écrit (Multiview qui montre le programme de
  LiveCut), sans rien demander au Core.
- **Format** : vidéo v210 (YCbCr 4:2:2 10 bits, BT.709), un grain par image ; en entrelacé, un grain
  par trame (index pair : trame du haut). Les grains sont rangés par leur instant (index TAI, la
  même horloge que PTP) : on lit « l'image de maintenant ».
- Les identifiants sont stables (UUID v5 d'après `sdi/<carte>/<n>`, `sdi-out/<carte>/<n>`,
  `2110/<flux>`) : ils ne changent pas d'un démarrage à l'autre.

En Rust, avec le crate officiel `mxl` (bibliothèque `libmxl.so` chargée au lancement ; le Core
l'installe dans `/opt/strata/lib`) :

```rust
let api = mxl::load_api("/opt/strata/lib/libmxl.so.1")?;
let mxl = mxl::MxlInstance::new(api, &shared["mxl"]["domain"].as_str().unwrap(), "")?;
// Lire une entrée.
let reader = mxl.create_flow_reader(flow_id)?.to_grain_reader()?;
let rate = reader.get_config_info()?.common().grain_rate()?;
let index = mxl.get_current_index(&rate);
let grain = reader.get_complete_grain(index, Duration::from_millis(100))?; // grain.payload : v210
// Écrire une sortie : la description du flux (NMOS) avec l'identifiant donné par le Core.
let (writer, _, _) = mxl.create_flow_writer(&flow_def_json, None)?;
```

En C ou C++ : `mxlCreateInstance`, `mxlCreateFlowReader` / `mxlCreateFlowWriter`,
`mxlFlowReaderGetGrain`, `mxlFlowWriterOpenGrain` / `mxlFlowWriterCommitGrain` (dépôt
`dmf-mxl/mxl`). Les applis tournent sous le compte du Core : elles ont accès au domaine.

## Les sources du serveur

Une appli qui regarde « n'importe quelle source » (Strata Probe, Multiview) n'a pas à refaire la
liste : le Core la donne, avec les flux MXL de chacune. Depuis la machine, sans session (ou un
administrateur) :

**Un interrupteur par source.** Une source allumée tourne en permanence, reliée ou non ; coupée,
rien ne tourne. Relier une source ou la lire ne l'allume ni ne la coupe (Core ≥ 0.5.196 ; avant,
une source non reliée se mettait en veille). Un contrôleur NMOS manœuvre le même interrupteur
(`master_enable`).

Les sources coupées ne sont pas listées, sauf avec `?all=1` (Probe) : **toutes** les sources,
`enabled` à faux pour les coupées. `all=1` sur `/api/sources/status` lit l'état d'une source
coupée, sans la rallumer. Une appli se nomme avec l'en-tête
`X-Strata-App: $STRATA_APP_ID` sur ses appels au Core ; toutes les applis voient les mêmes sources.

```
GET $STRATA_CORE_URL/api/sources
→ {"mxl": "/dev/shm/mxl", "sources": [{"key": "2110in/retour", "label": "Retour", "kind": "2110",
   "way": "in", "video": "2110/rvid", "audio": ["2110/rson"], "data": "2110/ranc", "onDemand": false}, …]}
```

- `kind` : `sdi`, `2110`, `audio` (son seul), `stream`, `ndi`, `pattern` (une mire du Core), `mxl` ; `way` : `in` (reçue),
  `out` (envoyée), `app` (écrite par une autre appli).
- `app` (une source `way` = `app`) : le nom de l'appli qui l'écrit ; `label` vaut alors
  « <appli> · <flux> » (« Air · A », « Sound · Régie 1 »). **Une appli nomme ses flux MXL
  « <appli> · <flux> »** (le libellé passé à `video_writer` / `audio_writer`), le même pour
  l'image et les sons d'une sortie : le Core en fait une source. Repli : un libellé
  « <appli> <flux> » qui commence par le nom d'une appli installée.
- `video`, `audio`, `data` : les noms des flux MXL ; l'identifiant MXL est `strata_mxl::flow_id(nom)`,
  ou l'UUID après `uuid:` (un flux d'appli).
- Les sources NDI sont **celles choisies dans Entrées** (« Nouvelle entrée NDI »), pas toutes celles
  du réseau : une appli ne voit que celles-là, sous la même clé (`ndi-in/<nom NDI>`). `offline` :
  vrai si elle est absente du réseau ; elle reste listée et revient seule. Fonction NDI coupée
  (Système › Fonctions) : aucune, même avec `all=1`.
- Un receiver ST 2110 sans adresse n'est que dans `all=1` (`enabled: false`, `state: off`).
- `onDemand` : une source NDI ou AES67 du réseau (sa vignette passe par sa réception).
- `state` (Core ≥ 0.5.175) : `active`, `standby` (un flux d'appli que rien n'écrit),
  `warming` (elle part), `fault` (sans signal, injoignable, débranchée) ou `off` (coupée).
- `protocol` (un flux réseau, Core ≥ 0.5.175) : `srt`, `rtmp`, `rtsp`, `hls`, `udp`, `rtp`…
- `relay` (si la source en a un) : son flux encodé, servi par le Core à toutes les applis
  (`tcp://127.0.0.1:<port>`, MPEG-TS ; chaque appli qui se connecte en reçoit une copie). Pour un
  flux réseau, c'est le flux d'origine sans réencodage, remultiplexé par le ffmpeg qui le reçoit
  (les compteurs de continuité, les PCR et les tables sont ceux de ce nouveau multiplex). Pour une entrée SDI, un
  flux ST 2110, une source NDI ou une mire, c'est un H.264 pleine qualité que le Core encode **une
  fois pour toutes les applis** (par le GPU s'il y en a un) : entrelacement gardé, une image clé par
  seconde, une piste AAC par paire de canaux. L'encodeur part à la première appli connectée et
  s'arrête 30 s après le départ de la dernière. **Une appli qui enregistre ou envoie une source
  prend ce relais** au lieu de lire le MXL et d'encoder elle-même ; le MXL reste pour ce qui a
  besoin des images brutes (mesures, mélange). `relayStatus` dans l'état de la source
  (`/api/sources/status`) : `state` (`idle`, `starting`, `running`, `error`), `encoder`, `format`,
  `clients`, et ce que le Core voit et entend de la source en ce moment : `black`, `frozen`,
  `silent`.
- `proxy` (quand le Core encode le relais) : l'aperçu de la source, sorti du même encodeur sur un
  second port (`tcp://127.0.0.1:<port>`, MPEG-TS) : H.264 540p progressif sans images B, à
  1,2 Mb/s, une piste AAC par paire de canaux. **Les mêmes images aux mêmes instants que `relay`**
  (mêmes horodatages, une image clé par seconde aux mêmes images) : une appli le recopie tel quel
  à côté de ce qu'elle enregistre (en fragments pour son lecteur) au lieu de décoder le flux
  pleine qualité pour refaire le sien. **Un flux réseau a aussi son `proxy`** : le Core, qui le
  décode déjà pour le publier en MXL, en sort l'aperçu 540p une fois pour toutes les applis, avec
  les horodatages du flux d'origine (chaque image de l'aperçu porte l'instant de la même image dans
  `relay`) ; ses images clés tombent toutes les secondes, pas forcément sur celles du flux
  d'origine. Il est fait tant que le flux est reçu, et `relayStatus` ne donne alors que `state`,
  `black`, `frozen` et `silent`. Sans `proxy` : un flux TS à plusieurs programmes dont on a choisi
  un programme (le relais porte tous les programmes, l'aperçu n'en montrerait qu'un), et un flux
  sans relais. Un flux HLS à variantes n'a dans son relais que la variante choisie, et a son
  aperçu.
- `raw` (une entrée UDP ou RTP **multicast**) : le flux d'origine **octet pour octet**, tel qu'il
  arrive du réseau (`tcp://127.0.0.1:<port>`, paquets TS, l'en-tête RTP retiré). Le Core rejoint
  le groupe à côté du ffmpeg de réception, seulement pendant qu'une appli lit. Pour analyser le
  transport (ETSI TR 101 290, continuité, PCR, tables) : le relais ne le permet pas.
- `settling` (présent quand il est vrai, dans la liste et dans l'état de la source) : la réception
  d'un flux réseau **n'est pas encore stable**. Elle part, ou le Core vient de relancer sa lecture
  (il a découvert le format, le programme ou l'EPG de la source, ou recousu un saut d'horodatage) :
  l'image arrive, se coupe une ou deux secondes, puis revient. Vrai du départ jusqu'à 4 s d'images
  sans relance. **Une appli montre « Réception en cours » à la place de l'image tant qu'il est
  vrai, et attend qu'il tombe pour enregistrer** (un enregistrement commencé avant serait coupé
  par la relance). Une source qu'on attend (personne n'émet) ou en erreur n'est pas `settling` :
  elle a son état.
- `disconnected` (présent quand il est vrai) : un récepteur ST 2110 que le contrôleur NMOS a
  **débranché**. La source reste dans la liste (une appli la garde choisie), sans flux MXL ni
  relais tant que le contrôleur ne la rebranche pas ; elle revient alors sous la même clé. **Une
  appli montre « Non connecté » à la place de l'image, et attend qu'il tombe pour enregistrer.**
- `label` : le libellé donné à la source dans le Core (Réglages › Flux › Sources), sinon `name`, son
  nom d'origine ; `logo` (s'il y en a un) : son logo, une petite image en `data:image/…;base64,…`
  (PNG, WebP ou JPEG, 128 px au plus). Une appli montre la source sous ce libellé, avec ce logo.

L'image d'une source maintenant, enregistrée ou non (une vignette), lue dans son flux MXL et
partagée entre ceux qui la demandent :

```
GET $STRATA_CORE_URL/api/sources/preview.jpg?source=stream-in/tf1
```

L'état d'une source, à demander au moins toutes les 20 s tant qu'on la regarde (c'est aussi ce qui
garde une source `onDemand` reçue) :

```
GET $STRATA_CORE_URL/api/sources/status?source=2110in/retour
→ {"source": {…}, "ptp": {…}, "ip": {"flows": [{"id", "name", "essence", "red", "blue", "io": {…}}],
   "redundant": true}, "receiver": {…}, "stream": {…}, "timecode": "10:02:11:04"}
```

`ip` (flux ST 2110 : paquets, pertes par réseau, débit, paquets par seconde, délai RTP → arrivée),
`receiver` (source reçue à la demande ; pour une source d'appli, son écriture vue par le Core :
`fps`, `frames` écrites, `repeated` = créneaux passés sans image), `stream` (flux réseau reçu : débit, EPG, variante HLS) et
`timecode` (entrée SDI) ne sont là que pour les sources concernées.

## Les flux réseau (SRT, RTMP, HLS…)

Le Core reçoit et envoie les flux réseau lui-même (*Réglages › Matériel › Flux réseau*, avec
ffmpeg) : une appli ne parle jamais SRT ou RTMP, elle lit et écrit des flux MXL.

- **Les entrées** : `streams.inputs` dans `/api/hardware/shared`. Chacune a son image
  (`mxlFlow`, v210 en 1080, à la cadence et au balayage de la source par défaut : une source progressive reste progressive ; ou au format réglé) et son son (`audioFlow`, float32
  48 kHz stéréo ; du silence si la source n'en a pas). Le son est calé sur l'image : l'échantillon
  d'une image est à l'instant de son grain. `relay` (si réglé) : le flux d'origine, tel quel, en
  MPEG-TS sur `tcp://127.0.0.1:<port>` (chaque appli qui s'y connecte en reçoit une copie), pour
  enregistrer ou relayer sans décoder.
- **Les destinations** : chacune indépendante (un flux, un encodage, une adresse), créée dans le
  Core (Flux › IP › Destinations) : une appli n'en crée ni n'en retire. Une destination prise par
  une appli est dans `streams.outputs` (avec `app` et ses flux `mxlFlow`, `audioFlow`) : l'appli y
  écrit son image et son son, et la lance (voir « Ses sorties : `[outputs]` ») ; le Core
  l'encode (NVENC ou VA-API si le serveur a un GPU, sinon x264 ou x265), en H.264, ou en HEVC 8 ou 10 bits si la destination le demande
  (`codec` : `h264`, `hevc`, `hevc10` ; HLS et HTML5 : toujours H.264), et l'envoie. Sans image depuis une
  seconde : du noir et du silence, le flux continue. Le même flux à plusieurs endroits : une
  destination par endroit, toutes lancées avec le même `source` (le flux n'est écrit qu'une fois).
- Adresses : `rtmp://` et `rtmps://` (la clé s'ajoute à l'adresse), `srt://` (la clé part en
  `streamid`), `udp://`, `rtp://`, `rist://` (MPEG-TS), `hls` : servi par le Core sur
  `/hls/<sortie>/index.m3u8`, et `html5` : une page web sans rien autour, comme les sorties HTML5
  de Strata Graphics, pour une source navigateur (OBS, vMix, CasparCG…), sur `/output/<path>`
  (`path`, l'identifiant par défaut ; `background` : son fond, transparent par défaut ;
  `?scale=1`, `?bg=`, `?debug` dans l'adresse). Moins d'une seconde du direct, à la cadence de la
  sortie, image et son calés.

## Lire une entrée SDI sans MXL

Sans MXL (bibliothèque absente), le Core partage les entrées avec `strata-share`.

Le pilote DeckLink ne laisse ouvrir une entrée qu'à **un seul programme**. Le Core capte donc
chaque connecteur réglé sur « Entrée » et publie ses images dans une mémoire partagée ; toutes les
applis la lisent en même temps, sans la rouvrir. **Une appli n'ouvre jamais une entrée DeckLink
elle-même.** Les sorties, elles, restent ouvertes par l'appli qui sort (une sortie, un programme).

Le fichier d'une entrée est dans `share` (`/api/hardware/shared`) :
`/dev/shm/strata-sdi-<carte>-<n>`. On le lit avec le crate `strata-share` du Core :

```rust
use strata_share::{Next, Reader};

let mut r = Reader::open(share.as_ref(), &std::env::var("STRATA_APP_ID")?)?;
let mut buf = Vec::new();
loop {
    match r.next(&mut buf, Duration::from_secs(1)) {
        Next::Frame(f) => { /* buf : f.info.width × f.info.height, UYVY, f.info.stride octets par ligne */ }
        Next::Timeout => { /* pas d'image : r.signal() dit si le signal manque */ }
        Next::Gone => { /* le Core a fermé ou recréé l'entrée : rouvrir */ }
    }
}
```

- **Les images** : UYVY 8 bits (4:2:2, BT.709), avec leur numéro (un saut = des images manquées),
  leur cadence (`rate`, 25/1, 30000/1001…), entrelacées ou non, et le **timecode** du signal
  (RP188/VITC) quand il en porte un. Un exemple complet : `crates/strata-share/examples/read.rs`.
- **Toujours la plus récente** : le Core garde un anneau de 3 images ; un lecteur en retard saute
  aux plus récentes plutôt que de prendre du retard. Une image lue est toujours entière.
- **Sans attente active** : `next` dort jusqu'à l'image suivante (réveil par futex).
- **L'appli s'inscrit** avec son nom (`STRATA_APP_ID`) : *Réglages › Flux › SDI › Réglages* montre
  qui lit chaque entrée. `latest_with` lit l'image sur place, sans copie, pour l'envoyer au GPU.
- **Quand le Core redémarre** ou que l'entrée est retirée des réglages, `next` rend `Gone` : rouvrir
  le fichier, toutes les secondes, jusqu'à ce qu'il revienne.
- Le format : une carte qui détecte le format suit le signal d'elle-même ; les autres sont ouvertes
  en 1080i50.
- Pas de son par `strata-share` : le son des entrées passe par MXL (`audioFlow`).

## Montrer ce qu'on envoie sans MXL (sorties SDI, flux ST 2110)

Une appli qui envoie une sortie SDI ou un flux ST 2110 vidéo publie aussi ce qu'elle envoie, dans
le fichier `share` de la sortie ou du flux (`/api/hardware/shared`) :
`/dev/shm/strata-sdi-out-<carte>-<n>` ou `/dev/shm/strata-2110-<flux>`. *Réglages › Matériel*
en montre l'image et le nom de l'appli ; une autre appli peut la lire comme une entrée.

**Seulement quand quelqu'un regarde** : l'aperçu des réglages le demande pendant qu'il est à
l'écran ; sinon rien n'est copié.

```rust
use strata_share::{FrameInfo, Writer};

let mut w = Writer::create(share.as_ref(), 3, 1920 * 1080 * 2)?;
loop {
    // … l'image part sur la sortie …
    if w.watched() {
        w.publish(&info, &frame_uyvy)?; // une image par seconde suffit à l'aperçu
    } else {
        w.beat();
    }
}
```

- Même format que les entrées : UYVY 8 bits, avec cadence, entrelacement et timecode. Une image
  sur 25 suffit ; toutes, si une autre appli la lit.
- Le fichier disparaît avec le `Writer` : l'appli qui s'arrête n'envoie plus rien, les réglages
  le montrent.
- Un exemple complet : `crates/strata-share/examples/send.rs`.

Les flux ST 2110 **reçus** n'ont rien à publier : le Core les rejoint lui-même pour l'aperçu,
seulement pendant qu'on le regarde (une image par seconde), et les quitte ensuite.

## Déclarer une alerte

Une appli signale un problème au Core, qui l'envoie avec les autres (*Surveillance › Envoi des
alertes* : webhook, e-mail, traps SNMP) quand il a duré le délai réglé, puis dit quand il est fini.
Elle est montrée, en cours puis terminée, dans *Journal › Alertes* (avec les arrêts inattendus de
l'appli). Depuis la machine, sans session :

```
POST $STRATA_CORE_URL/api/health/alerts/app
{"app": "livecut", "key": "rec-full", "text": "plus de place pour la boucle de SDI 2",
 "over": "de nouveau de la place pour la boucle"}
```

- `key` : une par problème (64 caractères au plus) ; renvoyer la même clé ne fait rien de plus.
- Problème fini : la même requête avec `"active": false`.
- Les alertes d'une appli tombent quand elle est désactivée.

## Le MOS (rédaction)

Le Core est **l'appareil MOS** (2.8.5, profils 0 à 5 : connexion, objets, conducteurs, requête
— `mosObjCreate`, `mosReqObjAction`, `mosReqObjList`, `mosReqSearchableSchema` —, `roReqAll` /
`roStorySend`, `roItemCue` / `roCtrl`) du serveur face à la rédaction (NRCS : Strata Newsroom,
Saga, iNews, ENPS, Octopus…) : il écoute les ports MOS (bas 10540, haut 10541, requête 10542),
garde les conducteurs et répond à la rédaction. Les applis n'écoutent aucun port MOS : elles
donnent leurs objets, lisent les conducteurs et disent l'état de leurs éléments. Réglages :
*Réglages › Production › MOS*, une seule page :

- **L'appareil du Core** (MOS ID, ports) et **sa rédaction** : Strata Newsroom de ce serveur
  (elle s'annonce, ci-dessous), Strata Newsroom d'un serveur relié (choisie dans la liste, sans
  rien saisir), ou une rédaction externe (adresse, port, NCS ID). Seules les connexions de
  la rédaction choisie (et de ce serveur) sont acceptées ; une autre est refusée, et son adresse
  montrée.
- **Chaque appli qui déclare `[mos]`** : **partagée** (dans l'appareil du Core, par défaut),
  **dédiée** (son propre appareil : son MOS ID, ses ports, sa rédaction, au même choix) ou
  **désactivée**. L'appareil du Core écoute dès qu'une appli y est. Les réglages d'avant (« dans
  le MOS du Core », « appareil propre ») sont repris : dans le MOS du Core allumé → partagée ;
  sinon appareil propre allumé → dédiée ; sinon désactivée (`<données>/mos/modes.json`).

```toml
[mos]
objects = "/strata/mos/objects"   # où le Core lit ses objets MOS
plugin = "/mos/plugin"            # facultatif : sa page de plugin HTML5 pour la rédaction
kind = "cg"                       # facultatif : ce qu'elle fournit (cg, video, audio, record, stream…)
channels = "/strata/mos/channels" # facultatif : ses canaux (sorties, enregistreurs, programmes)
create = "/strata/mos/create"     # facultatif : où la rédaction lui réserve une place (un objet à remplir)
key = "/strata/mos/key"           # facultatif : la clé de son plugin HTML5 (ci-dessous)
```

**Ses objets.** À chaque `mosReqAll` / `mosReqObj` / `mosReqObjList` de la rédaction, le Core appelle
`GET http://127.0.0.1:<port><objects>` chez chaque appli active en marche (2 s au plus) et
rassemble les réponses :

```json
{"objects": [{"objID": "graphics:demo/lower-third", "objSlug": "Démo — Synthé",
  "objGroup": "Démo", "objType": "STILL", "objTB": 25, "objDur": 0, "description": "Nom, titre",
  "mosExternalMetadata": [{"mosSchema": "https://stratagraphics.io/mos/v1",
    "mosPayload": "<strata project=\"demo\" template=\"lower-third\"/>"}]}]}
```

- `objID` et `objSlug` seuls sont obligatoires ; `objID` est pris tel quel : l'appli le préfixe
  elle-même (son id) pour qu'il soit unique sur le serveur.
- `objType` : `STILL` (par défaut), `AUDIO` ou `VIDEO` ; `objTB` (25 par défaut) et `objDur` :
  la base de temps et la durée en images.
- `mosPayload` : le XML **intérieur** de `<mosPayload>`, inséré tel quel s'il se lit comme du XML,
  sinon envoyé en texte.
- `proxy` et `thumb` (facultatifs) : ce qui se lit dans une page (MP4, avec le son) et son image
  (JPEG) — une adresse, ou un chemin chez l'appli (`/api/clips/c12/download?inline=1`), que la
  rédaction ouvre à l'adresse de l'appli pour la personne (`base` de `/api/mos/device`). Le Core
  les donne dans `<objPaths>` (`objProxyPath`, `techDescription` `MP4` et `JPEG`).
- `ready: false` : une place réservée, pas encore remplie (`objAir` `NOT READY`).

- `mosReqObjList` (port de requête) : `generalSearch` cherche tous ses mots dans le nom, le groupe,
  la description et l'`objID` ; réponse `mosObjList` de `listReturnStart` à `listReturnEnd` (1000
  au plus). `mosReqSearchableSchema` : `urn:strata:mos:search`.

**Le plugin.** La page `plugin` est celle que la rédaction ouvre dans son éditeur (plugin HTML5
MOS) : elle fabrique les éléments de l'appli (`mosItemReplace`, glisser-déposer…). Le Core en
copie l'adresse complète (`https://graphics.<serveur>/mos/plugin`, avec `?mosID=` pour un
appareil dédié) depuis ses réglages, à donner à la rédaction. Ouverte par une rédaction d'un
autre site (externe, ou Strata Newsroom d'un serveur relié), la page n'a pas de session : avec
`key`, le Core lit `GET http://127.0.0.1:<port><key>` → `{"key": "…"}` (une clé de lecture que
l'appli garde ; lettres, chiffres, `-_.~`) et l'ajoute à l'adresse (`&key=…`). L'appli doit
laisser passer cette page et ses lectures sans session (`[relay] public`).

**Les conducteurs.** Depuis la machine (sans session) :

```
GET $STRATA_CORE_URL/api/mos/running-orders
→ {"rev": 42, "enabled": true, "mosId": "strata.mos", "runningOrders": [
    {"id": "RO-1", "slug": "JT 20 h", "updated": 1764921600000, "air": "S1", "ready": true, "stories": [
      {"id": "S1", "slug": "Ouverture", "items": [
        {"id": "1", "slug": "Synthé Ada", "mosId": "strata.mos", "objId": "graphics:demo/lower-third",
         "channel": "CG1", "abstract": "…",
         "metadata": [{"schema": "https://stratagraphics.io/mos/v1", "payload": "<strata …/>"}],
         "xml": "<item><itemID>1</itemID>…</item>"}]}]}]}
```

- `rev` monte à chaque changement (un conducteur reçu, modifié, supprimé ; les réglages MOS).
  Avec `?rev=42` égal au numéro actuel, la requête **attend** un changement (25 s au plus) puis
  répond le tout, ou `{"rev": 42, "unchanged": true}` : on la relance aussitôt (attente longue).
- Tous les éléments sont donnés, ceux des autres appareils aussi : l'appli garde les siens
  (`mosId` égal à `mosId` de la réponse, ou son préfixe dans `objId`, ou son schéma).
- Avec `X-Strata-App`, selon son mode : partagée, les conducteurs du Core ; dédiée, ceux de **son
  appareil**, d'id `@<appli>/<roID>`, leurs éléments à son MOS ID donnés au `mosId` de la
  réponse (celui du Core) ; désactivée, aucun (`enabled` faux). `enabled` : l'appareil qui la
  sert écoute. L'état d'un élément d'un conducteur `@<appli>/…` part vers la rédaction de son
  appareil. Le plugin HTML5 d'un appareil dédié reçoit `?mosID=<son MOS ID>` à son adresse.
- `payload` : le XML intérieur de `mosPayload` ; `xml` : l'élément `<item>` complet tel que la
  rédaction l'a envoyé (l'appli y lit ce qu'elle veut).
- Les conducteurs sont gardés dans `<données du Core>/mos/` et survivent aux redémarrages ;
  `roReplace`, `roElementAction` (INSERT, REPLACE, MOVE, DELETE, SWAP de sujets ou d'éléments),
  `roMetadataReplace` et `roDelete` y sont appliqués.
- `air` : le sujet à l'antenne (`roCtrl` EXECUTE de la rédaction ; vide : aucun, après STOP) ;
  `ready` : le conducteur est prêt pour l'antenne (`roReadyToAir`). Un conducteur renvoyé
  (`roReplace`) garde sa position.

**L'état des éléments**, renvoyé à la rédaction (`roElementStat`), depuis la machine :

```
POST $STRATA_CORE_URL/api/mos/stat
{"roId": "RO-1", "storyId": "S1", "itemId": "1", "objId": "graphics:demo/lower-third",
 "channel": "CG1", "status": "PLAY"}
→ 202 {"queued": true}
```

- `status` : `READY`, `NOT READY`, `PLAY` ou `STOP` (sinon 400). `objId` et `channel` sont repris
  du conducteur s'ils manquent.
- Le Core garde le **dernier état de chaque élément** : il le redit tant que la rédaction ne l'a
  pas reçu (rédaction arrêtée, réseau coupé), et redit tout à une rédaction qui renvoie son
  conducteur (`roCreate`) ou qui s'annonce. `{"queued": false}` : c'est déjà l'état que la
  rédaction a reçu — l'appli peut donc redire ses états sans compter (à chaque conducteur lu).
- L'appli dit `READY` / `NOT READY` pour chaque élément d'un conducteur reçu, `PLAY` / `STOP`
  quand un élément passe à l'antenne ou en sort.
- L'état va à la rédaction de l'appareil : l'externe des réglages, la Newsroom de ce serveur qui
  s'est annoncée (ci-dessous), ou celle d'un serveur relié (son adresse, son port haut et son
  NCS ID, connus par le battement du cluster).

**Pour une rédaction de ce serveur** (Strata Newsroom), depuis la machine :

```
POST $STRATA_CORE_URL/api/mos/ncs
{"ncsId": "strata.newsroom", "upperPort": 10641}
→ {"reporting": true}
```

Elle dit où elle écoute (son port haut, sur cette machine) : l'état des éléments lui est envoyé
tant qu'elle le redit (toutes les 30 s ; oubliée après 2 min). `reporting` : faux si l'appareil
du Core suit une autre rédaction. Le Core la dit aussi aux serveurs reliés (battement du cluster),
qui peuvent la choisir.

```
GET $STRATA_CORE_URL/api/mos/device?at=<X-Forwarded-Host de la requête de la personne>
→ {"enabled": true, "mosId": "strata.mos", "lowerPort": 10540, "upperPort": 10541, "queryPort": 10542,
   "plugins": [{"id": "graphics", "name": "Strata Graphics", "icon": "layers",
                "url": "https://graphics.strata01.regie.fr/mos/plugin", "running": true}],
   "followers": [{"name": "Strata Core · srv-a", "mosId": "srv-a.mos", "host": "srv-a.regie.fr",
                  "lowerPort": 10540, "upperPort": 10541, "server": "3f2a…", "serverName": "srv-a",
                  "plugins": [{"id": "graphics", "name": "Strata Graphics", "icon": "layers", "running": true,
                               "url": "https://graphics.srv-a.regie.fr/mos/plugin?mosID=srv-a.mos&key=…"}]}]}
```

La rédaction parle MOS au Core comme à tout appareil (127.0.0.1, ports donnés) ; `enabled` : faux
si l'appareil du Core est coupé ou suit une autre rédaction ; `plugins` : les plugins HTML5 des
applis partagées (`[mos] plugin`), à l'adresse où la personne les ouvre (`at`). `followers` : les
autres appareils qui la suivent, à qui elle envoie aussi ses conducteurs et dont elle accepte
les connexions — les appareils dédiés de ce serveur (`127.0.0.1`), et ceux des serveurs reliés
(leur adresse ; leurs plugins HTML5 avec leur clé).

`connectors` : toutes les applis qui ont un `[mos]`, objets ou non —
`{"id": "graphics", "name": "Strata Graphics", "icon": "layers", "kind": "cg", "running": true,
"base": "https://graphics.strata01.regie.fr", "url": "…/mos/plugin", "objects": true, "create": false,
"channels": [{"id": "pgm-a", "name": "PGM A"}]}`.

**Les canaux et les régies.** Une appli dit ses canaux (`GET <channels>` →
`{"channels": [{"id": "pgm-a", "name": "PGM A", "kind": "graphics"}]}`, `kind` facultatif : `player`, `recorder`, `graphics`, `output`) : ce qu'une régie de production se réserve
(une sortie d'habillage, un enregistreur, un programme diffusé). La rédaction range ces canaux par
régie et dit, pour chaque conducteur, la régie qui le produit — un bloc `mosExternalMetadata` du
conducteur (`roCreate`, `roReplace`, `roMetadataReplace`), schéma `urn:strata:room` :

```xml
<room name="Régie A"><channel connector="graphics" id="pgm-a"/><channel connector="restream" id="p1"/></room>
```

**Les places réservées.** Avec `create`, la rédaction réserve une place chez l'appli (« vidéo à
fournir ») : `mosObjCreate` (ou `mosReqObjAction` `NEW`, `UPDATE`, `DELETE`), avec l'appli voulue
dans un bloc `mosExternalMetadata` de schéma `urn:strata:connector`
(`<connector id="livecut"/>` ; sinon l'appli de l'`objID`, sinon la première qui réserve des
places). Le Core appelle alors `POST <create>` :

```json
{"op": "new", "objID": "", "objSlug": "GRÈVE SNCF sujet", "objGroup": "JT 20H", "objType": "VIDEO",
 "objTB": 25, "objDur": 2625, "description": "", "createdBy": "Damien"}
```

L'appli répond l'objet (comme dans `objects`, avec `"ready": false`), que le Core accuse à la
rédaction (`mosAck`, son `objID`) ; `op` `update` et `delete` portent l'`objID`. Une fois la place
remplie, l'appli donne l'objet prêt (durée réelle, `proxy`, `thumb`) et dit l'élément `READY`
(`POST /api/mos/stat`).

Chaque élément de `/api/mos/running-orders` porte aussi les points choisis par la rédaction :
`edStart`, `edDur` (`itemEdStart`, `itemEdDur`) et `timeBase`, quand il y en a.

Le Core le donne dans `/api/mos/running-orders` : `"room": "Régie A"`,
`"channels": {"graphics": ["pgm-a"], "restream": ["p1"]}` (vides sans régie). Une appli ne joue,
n'enregistre ou ne diffuse un conducteur que sur les canaux que sa régie lui donne ; sans régie,
comme avant.

## Qui voit l'appli dans le cockpit

Avec `access = "/strata/access"` dans la fiche, le Core demande à l'appli, pour chaque personne qui
ouvre le cockpit : `GET http://127.0.0.1:<port>/strata/access`, avec les mêmes en-têtes
`X-Strata-*` qu'une requête relayée. L'appli répond :

- `200` et `{"access": true}` (ou un `200` sans corps lisible) : montrée ;
- `200` et `{"access": false}`, ou `403` / `401` : cachée à cette personne.

La réponse est gardée 30 s par personne (et par ses groupes). Sur un maître, il pose la question à
chaque membre pour ses applis (appel signé), qui la pose à ses applis.

Rien ne bloque : sans `access`, ou si l'appli ne répond pas en 1,5 s (arrêtée, lente, autre statut),
elle est **montrée** ; de même pour les applis d'un membre qui ne répond pas. Le cockpit ne fait que
cacher : l'appli refuse elle-même ce qui n'est pas permis.

## Les groupes et les comptes

Une appli donne ses droits aux groupes du Core (et montre qui a fait quoi) : elle en lit la liste
sur la machine, sans session (ou un administrateur) :

```
GET $STRATA_CORE_URL/api/people/shared
→ {"groups": [{"id": "g1", "name": "Réalisation"}, …],
   "users": [{"id": "u1", "username": "ann", "name": "Ann Lévy", "admin": false,
              "groups": ["g1"], "disabled": false}, …]}
```

Ni mot de passe ni réglage personnel : l'identifiant, le nom, les groupes. La personne qui fait
une requête est toujours celle des en-têtes `X-Strata-*` ; cette liste ne sert qu'à montrer les
groupes et les noms.

## Les réglages d'une appli : tous dans le Core

Une appli installée sur un Core n'est pas un logiciel autonome : **elle n'a pas de pages de
réglages à elle**. Tout se règle dans le Core (Réglages, sélecteur en tête du menu › l'appli) ; dans
l'appli, le lien « Réglages » (administrateurs seulement) renvoie à `<Core>/reglages/applis/<id>`
(l'adresse du Core est dans `X-Strata-Cockpit`). Ce que le Core sait déjà faire (comptes, groupes,
sources, destinations, disques, serveurs de fichiers, garde-fou des ressources), l'appli ne le refait
pas : elle le **déclare** dans sa fiche, le Core le règle et le lui transmet.

Le menu d'une appli dans le Core : **Aperçu**, **Droits**, **Stockage** (si elle déclare des espaces
ou des envois : ses dossiers, et les serveurs de fichiers où elle peut envoyer), **Réglages** (les
cartes de ses sections faites de champs, une seule barre d'enregistrement), un onglet par section qui
est un éditeur (`page`), puis **Contrôle** (si elle déclare `[control]` ou `[api]`, voir plus bas).
Avec `[inputs]` ou `[outputs]`, l'onglet **Flux** (`/reglages/applis/<id>/flux` ; l'ancienne adresse
`…/outputs` y mène) : en haut ses **Entrées** (la source de chacune), dessous ses **Sorties** (celles
de chacun de ses canaux) ; chaque partie seulement si elle la déclare (voir plus bas), **en lecture** :
chaque ligne mène à son port dans Flux › Routage, où se fait le routage.

### Le routage : fait par le Core

Ce qui alimente une destination, une sortie du serveur ou une **entrée d'une appli**, se choisit
**seulement** dans **Flux › Routage** : en haut les liens directs (Sources, Destinations) ; en dessous
les Plugins (une carte chacun, ses entrées à gauche et ses sorties à droite), leurs sources et leurs
destinations en face ; en bas ce qui est libre. Les liens entre leurs ports sont colorés selon leur
état (`GET /api/flows/graph`). Un clic sur un port le sélectionne, un clic
sur la cible relie (ou glisser) ; remplacer une source est demandé d'abord ; c'est **immédiat**
(`POST /api/flows/link`), « Annuler » 5 s après. Une destination coupée
s'allume quand la source reliée a un signal (sans signal, elle reste coupée) ; déliée, elle est coupée ;
son interrupteur garde la main (un clic sur le lien, ou `PUT /api/flows/enable`) ; remplacer la source
d'une destination active la garde active. Une matrice Sources × Destinations fait la même
chose (un clic sur une case). Chaque côté a ses onglets de type ; seules les applis qui tournent
sont montrées. Une source NDI ou AES67 va aussi vers une destination : le Core la reçoit dès qu'elle
est reliée et l'écrit en MXL (AES67, sans image : seulement vers un flux ST 2110 son seul). Ailleurs
(la fenêtre d'un flux, Réglages › l'appli › Flux), la source se lit.

Supprimer un flux (Entrées, Sorties, Mires) est immédiat, après confirmation :
`POST /api/flows/delete` (`{"node": "s:<clé>"}` ou `{"node": "d:<id>"}`, administrateur) retire le
flux, ses liaisons, son libellé et ses limites ; l'entrée d'une appli qui le lisait est vidée par son
`PUT <path>/<id>`. Un port SDI, un flux annoncé en AES67 ou celui d'une appli ne se supprime pas (400).

**L'appli ne garde pas de choix de source à elle** (ni pour ses entrées, ni pour les sorties de ses
canaux). Une page où l'opérateur en a besoin sous la main (les canaux de Call) peut proposer celle
d'une entrée : elle la lit et la change par le Core, depuis la machine et sous son nom
(`X-Strata-App`, `GET` et `PUT /api/apps/<id>/inputs…`, voir « Ses entrées » ; Core ≥ 0.5.203) ; c'est
le lien du Routage, avec les mêmes refus. Partout ailleurs, dans ses pages, elle montre la source de chaque entrée (son nom, son logo) et, à côté, un
lien `…` vers son port dans le Routage, à l'adresse du Core (`X-Strata-Cockpit`), qui s'ouvre l'entrée
sélectionnée (l'ancienne adresse, `…/reglages/flux/gestion/sorties/plugins#in%3A<appli>%2F<entrée>`,
y mène aussi) :

```
<Core>/reglages/flux/routage#i%3A<id de l'appli>%2F<id de l'entrée>
```

(le fragment est `in:<appli>/<entrée>` encodé en URI : `encodeURIComponent("in:" + app + "/" + input)` ;
non encodé, il marche aussi). La ligne s'ouvre au milieu de la page, un instant éclairée. Pour une
sortie d'un de ses canaux : `<Core>/reglages/flux/gestion/sorties/<2110|sdi|ndi|ip>#<id de la sortie>`
(encodé de même). Le Core change la source d'une entrée par `PUT <path>/<id>` (voir « Ses entrées ») :
l'appli l'applique comme avant.

### Accès et droits : `[[rights]]`, `[scopes]`

```toml
[[rights]]
id = "clips.create"     # minuscules, chiffres, . - _
group = "Clips"         # le groupe de droits où il est rangé à l'écran
name = "Créer des clips"
default = true          # donné à tous les groupes tant qu'on n'a rien réglé
was = ["clips.manage"]  # facultatif : séparé de ces droits plus larges (voir plus bas)

[scopes]
sources = true          # elle reçoit X-Strata-Sources (toujours `*`) sur chaque requête
```

Le Core montre, groupe par groupe, l'accès à l'appli et ses droits (onglet Droits, même sans droits
déclarés). Le **droit d'accès** d'une rubrique (`group`) est celui dont l'id finit par `.access` (ou
nommé « Accès ») :

- une seule rubrique : il n'est pas montré, il est **implicite** : le Core le donne à tout groupe qui
  a accès à l'appli (et le retire sinon) ; l'appli continue de le vérifier sans rien changer ;
- plusieurs rubriques : il **commande sa rubrique** (l'interrupteur de son en-tête) ; coupé, les autres
  droits de la rubrique restent réglés mais ne sont pas donnés. Une rubrique sans droit d'accès a ses
  droits seuls ;
- un droit d'accès **sans rubrique** (`group` absent) dans une appli qui en a : celui de l'appli
  entière, implicite lui aussi. C'est la forme à prendre pour une appli à plusieurs rubriques.

**Séparer un droit trop large.** Les nouveaux droits disent d'où ils viennent (`was`) : à la mise à
jour de l'appli, un groupe qui avait l'un de ces droits reçoit les nouveaux, une seule fois ; ce qu'on
lui retire ensuite ne revient pas. `was = ["*"]` : l'action était ouverte à tous ceux qui ont l'accès,
les groupes qui l'ont la gardent. L'ancien droit peut rester dans la fiche (plus étroit) ou en
disparaître. `was` ne change plus une fois publié. Il faut `core = ">=0.5.222"`.

Un droit par geste qu'on voudrait donner sans l'autre : lancer et supprimer, les siens et ceux des
autres, préparer et piloter l'antenne. L'appli vérifie chacun **sur son serveur** (403), et cache ou
grise ce que la personne ne peut pas faire.

Un groupe qui n'a pas accès à l'appli ne donne aucun droit. Il n'y a plus de choix des sources (ni
par groupe, ni par appli) : chaque source est déjà reçue une fois par le Core et partagée, toutes
les applis les voient toutes. Sur chaque requête relayée :

- `X-Strata-Rights` : les droits de la personne dans cette appli, séparés par des virgules
  (un administrateur du serveur a tous les droits) ;
- `X-Strata-Sources` (avec `sources`) : toujours `*` (toutes). Gardé pour les applis qui le lisent.

« Qui voit l'appli » (des groupes, ou tout le monde) est réglé dans le Core : le cockpit la cache aux
autres, et le relais leur refuse l'appli.

### Fichiers : `[[storage]]`, `[sends]`, `[reads]`

```toml
[[storage]]
id = "loops"            # donne STRATA_STORAGE_LOOPS
name = "Enregistrements"
description = "Les boucles des sources."
local = true            # écriture continue : un disque de ce serveur, ou un NAS assez rapide
rate = 120              # facultatif (local) : le débit d'écriture demandé à un NAS, en Mo/s (100 sinon)
usage = "/strata/storage/loops" # facultatif : le détail de l'occupation par type de fichier
full = "/strata/storage/full"   # facultatif : où le Core dit « plein, arrête d'écrire ici »

[sends]                 # elle envoie des fichiers vers les serveurs de fichiers du Core
name = "Envois de clips"

[reads]                 # elle lit des fichiers sur les serveurs de fichiers du Core
name = "Lecture des players"
```

Pour chaque espace, le Core choisit la place (un volume de ce serveur, ou un serveur de fichiers qui a
un dossier sur ce serveur : un « dossier du serveur », un partage SMB ou un export NFS monté par le
Core), **crée le dossier** (au compte du service, par `strata-folders` quand le volume n'est pas à
lui) et donne une **limite**. Un espace `local` (écriture continue) ne va sur un serveur de fichiers
que si son débit d'écriture, mesuré par son dossier sur ce serveur (*Serveurs de fichiers ›
Vitesse*), atteint `rate` (100 Mo/s sans `rate`) ; pas mesuré ou trop lent, le choix est refusé.
SFTP, FTP et WebDAV ne servent qu'aux envois.

- au lancement : `STRATA_STORAGE_<ID>` = le dossier (sans place choisie :
  `<données>/app-storage/<appli>/<espace>`) ;
- `GET $STRATA_CORE_URL/api/apps/<id>/runtime` (depuis la machine) :
  `{storage: {<id>: {dir, limit, local, place, fault, full}}, sends: [{id, name, kind, address, health}], reads: [{id, name, kind, address, health}], rights, grants, appSources, visible, guard, profiles}`
  — `sends` : les serveurs où elle envoie ; `reads` : ceux où elle lit (`[reads]`), deux listes
  réglées à part (Réglages › l'appli › Fichiers). Des réglages d'avant les deux listes : `reads` =
  `sends`, jusqu'au premier enregistrement de l'onglet Fichiers.
  — `profiles` : les profils de fichiers (*Production › Profils*) : `[{id, name, kind: "video"|"audio"|"image", codec, rate, mode, container, size, fps, gop, audio, hz, channels, format, quality, max, summary, ext, ffmpeg}]`,
  `ffmpeg` : les arguments de sortie (codecs et format, sans le fichier ; une vidéo avec le son de son profil `audio`), `ext` : l'extension ;
  relus après `POST /strata/changed` (un profil changé le dit à toutes les applis)
  — `appSources` : toujours vide (toutes les sources)
  — `limit` en octets (la limite réglée en Go de 1024³ octets), 0 : pas de limite. **L'appli tient sa limite** (elle sait quoi effacer en
  premier) ; le Core mesure l'occupation (Disques › Dossiers des applis).

Un dossier qui change de place : le Core relance l'appli, qui reçoit le nouveau ; les fichiers déjà
écrits restent dans l'ancien.

Un espace sur un serveur de fichiers (`place` : `server:<id>`, un sous-dossier
`strata/<appli>/<espace>` du dossier du serveur, ou de `/mnt/strata/<id>` pour un partage monté par
le Core) dont le volume n'est pas monté (prévu dans `/etc/fstab` sans y être, ou le montage du Core
absent : NAS éteint, identifiants refusés), injoignable ou effacé est **en défaut** : `fault` le dit
(sinon `null`), le Core ne crée pas son dossier (il le serait sur le disque local) et lève une
alerte ; le chemin donné reste celui du serveur, jamais un dossier local de secours.

**Disque plein** (facultatif, `full`) : quand le disque ou le serveur de fichiers d'un espace atteint
le seuil d'arrêt (*Envoi des alertes* : 97 % par défaut, ou moins de 3 Go libres), le Core le dit à
l'appli, puis le redit chaque minute tant que c'est plein ; quand il redescend (3 points plus bas),
il dit que ce ne l'est plus :

```
POST <port><full>  {"space": "loops", "full": true, "dir": "/srv/media/strata/livecut/loops", "free": 2147483648, "total": 1099511627776}
POST <port><full>  {"space": "loops", "full": false, ...}
→ 2xx
```

- `full: true` : l'appli **arrête proprement d'écrire dans cet espace** — ses enregistrements en cours
  sont arrêtés comme par un opérateur (fichiers fermés et lisibles), et elle n'en commence pas
  d'autre là tant que c'est plein (une demande d'enregistrement est refusée, en le disant) ; elle
  n'efface rien pour faire de la place. Le même appel, répété, ne change rien.
- `full: false` : elle peut de nouveau y écrire ; elle ne relance rien d'elle-même.
- L'état est aussi dans `runtime` (`storage.<id>.full`) : une appli relancée pendant que c'est plein
  le lit au démarrage.

Le Core n'arrête jamais un processus et n'efface aucun fichier ; il lève l'alerte
« enregistrements arrêtés : disque plein » (*Envoi des alertes*). Sans `full`, rien n'est arrêté :
l'alerte critique seule prévient. La limite d'un espace n'arrête rien (l'appli la tient en effaçant
le plus ancien) : elle a ses alertes d'attention et critique, en % de la limite.

La place et la limite se règlent dans Réglages › l'appli › Fichiers, ou pour toutes les applis dans
Système › Stockage (`PUT /api/disks/spaces`, `{"storage": {<appli>: {<espace>: {place, limitGb}}}}`).

**Détail de l'occupation** (facultatif) : avec `usage`, le Core demande à l'appli (depuis la machine,
avec l'identité de l'administrateur, comme pour `settings`) ce que prend chaque type de fichier, et le
montre sous la barre de l'espace ; sans `usage`, ou sans réponse, rien n'est montré :

```
GET <port><usage>
→ {"parts": [{"name": "Images", "bytes": 429496729}, {"name": "Vidéos", "bytes": 2791728742}]}
```

`name` est le libellé montré (dans la langue de la personne, `X-Strata-Lang`), `bytes` en octets ;
12 parts au plus. L'appli répond vite (une mesure gardée quelques secondes) : la page attend 3 s au plus.

Envoyer un fichier vers un serveur de fichiers permis pour l'envoi (Réglages › l'appli › Fichiers) :

```
POST $STRATA_CORE_URL/api/apps/<id>/sends  {"server": "<id>", "file": "/chemin/absolu", "dir": "clips/2026", "name": "a.mp4"}
→ {"id": "<envoi>"}
GET  $STRATA_CORE_URL/api/apps/<id>/sends/<envoi>  → {"state": "queued|running|done|error", "error": null, "bytes": 123}
```

Le fichier doit être dans un des dossiers de l'appli (ses espaces, `STRATA_APP_DATA`). Le Core fait la
copie (SMB, SFTP, FTP/FTPS, WebDAV, dossier), deux envois à la fois.

Lire sur un serveur de fichiers permis pour la lecture (`[reads]`, depuis la machine) : parcourir
un dossier, puis rapatrier un fichier dans un des dossiers de l'appli :

```
GET  $STRATA_CORE_URL/api/apps/<id>/reads/<serveur>?dir=JT/Archives
→ {"exists": true, "dir": "JT/Archives", "entries": [{"name": "a.mxf", "dir": false, "size": 123}, {"name": "2026", "dir": true, "size": null}]}
POST $STRATA_CORE_URL/api/apps/<id>/reads/<serveur>/get  {"dir": "JT/Archives", "name": "a.mxf", "to": "/chemin/absolu/nouveau.mxf"}
→ {"id": "<job>"}   puis   GET $STRATA_CORE_URL/api/apps/<id>/sends/<job>  (comme un envoi)
```

`size` : connue pour un dossier du serveur ou un partage monté par le Core, sinon `null`. `to` est un
nouveau fichier dans un dossier de l'appli ; le Core l'écrit sous un nom provisoire (`.<nom>.part`)
puis le renomme : l'appli ne voit jamais un fichier à moitié là.

L'état des serveurs permis, mesuré par le Core toutes les 30 s (et dès qu'un serveur est ajouté ou
changé), sans rien y écrire :

```
GET $STRATA_CORE_URL/api/apps/<id>/storage-health
→ {"servers": [{"id": "<serveur>", "reachable": true, "free": 123, "total": 456, "at": 1765000000000, "error": null}]}
```

`reachable` : `null` tant qu'il n'a pas été mesuré ; `free`, `total` en octets, `null` quand le
protocole ne les donne pas (FTP, WebDAV sans quota RFC 4331) ; `at` en ms depuis 1970. Le même état
est dans `runtime` (`sends[].health`, `reads[].health`), au moment de la lecture.

### Ses entrées : `[inputs]`

```toml
[inputs]                # elle prend des sources du Core sur ses entrées (un recorder, une caméra…)
path = "/strata/inputs" # GET : ses entrées ; PUT <path>/<id> : la source d'une entrée
multiple = true         # facultatif : une entrée par source reliée (POST, DELETE ; voir plus bas)
```

Une entrée est ce que l'appli reçoit d'une source du Core, choisie par une personne : un recorder,
l'image d'une caméra suivie, l'image sous un habillage. Pas une donnée de ses modèles, ni une
source qu'elle se contente de surveiller. **L'appli garde la source de chaque entrée** (une seule
donnée : celle de ses pages) ; le Core la lit chez elle et la lui fait changer, avec l'identité de
l'administrateur (`X-Strata-*`, comme `settings`) :

```
GET <port><path>
→ {"inputs": [{"id": "E", "name": "Recorder E", "source": "sdi/c0/1",
               "kinds": ["video"], "relay": true, "busy": false, "locked": false}]}
PUT <port><path>/<id>   {"source": "sdi/c0/2", "force": false}     ("" : aucune)
→ 2xx ; sinon {"error": "…"} ou un texte (montré tel quel)
```

`id` : 64 caractères au plus, stable ; `name` : le nom montré (dans la langue de `X-Strata-Lang`) ;
`source` : la clé de la source dans `/api/sources` (vide : aucune) ; `kinds` (facultatif) : ce
qu'elle prend, `video` (une source avec image), `audio` (avec du son), et par où, `2110`, `sdi`,
`ndi`, `stream` (`["audio", "2110"]` : du son ST 2110 seulement), vide : tout ; `relay`
(facultatif) : seulement une source que le Core encode (son relais, pour l'enregistrer sans
réencoder) ; `busy` (facultatif) : elle s'en sert (elle enregistre, elle est à l'antenne) : la
changer est demandé d'abord, puis envoyé avec `force: true` (sans `force`, l'appli peut répondre
409) ; `locked` (facultatif) : elle ne peut pas changer maintenant (grisée) ; `monitor` (facultatif,
Core ≥ 0.5.200) : elle ne fait que mesurer sa source, rien n'en repart ; elle peut donc prendre ce
que l'appli alimente elle-même (le retour du générateur de Probe), sans que ce soit une boucle ;
`group` (facultatif, Core ≥ 0.5.204) : ce qui va ensemble (« 1 » : l'image et le son du canal 1). Le
Routage met face à face les entrées et les canaux (`[outputs] channels`) du même `group`, et sépare
les groupes d'un trait.

La source d'une entrée se choisit dans **Flux › Routage** : un port sur le bord gauche de la carte
de l'appli (les sources du Core, les flux et les canaux des autres applis s'y relient, celles qu'elle prend :
`kinds` ; pas celles qu'elle écrit elle-même) ; grisé quand elle est `locked`. Elle `busy`, la
prendre est demandé d'abord, puis envoyé avec `force: true`. **Réglages › l'appli › Flux** est ce même
Routage réduit à l'appli, en liens. « Tout relier » (là et dans Flux › Routage)
montre les liens à faire dans le tableau, en pointillé, puis les fait d'un coup : sur ses entrées libres, ou une entrée créée par source avec
`multiple = true` ; rien n'est remplacé.

```
GET /api/apps/<id>/inputs            (administrateur, ou l'appli elle-même : Core ≥ 0.5.203)
→ {"answers": true, "inputs": [{id, name, source, kinds, relay, busy, locked}],
   "sources": [{key, label, kind, video, audio, relay}]}
PUT /api/apps/<id>/inputs/<entrée>   {"source": "<clé>", "force": false}     (de même)
GET /api/destinations/inputs         (administrateur)
→ {"inputs": [{plugin, id, name, source, kinds, relay, busy, locked}],
   "sources": [{key, label, kind, video, audio, relay, flow}]}
```

`/api/destinations/inputs` : les entrées de toutes les applis qui tournent et répondent, et les
sources actives reçues (`flow` : leur image ; `<appli>/…` : écrite par cette appli).

Le Core vérifie que la source existe et va à l'entrée (`kinds`, `relay`), puis relaie à l'appli
sa réponse (409, 400…).

**La sortie d'une autre appli.** Un canal d'une appli (« Player A » d'Air) se relie aussi à
l'entrée d'une autre (Core ≥ 0.5.173) : dans le Routage, de son port de sortie à un port d'entrée
(ou au **+** d'une appli à entrées multiples), et dans la matrice (les canaux sont des colonnes pour les lignes des
entrées). L'entrée reçoit une source comme les autres, de clé `plugin/<appli>/<canal>` : dans
`/api/sources`, `way: "app"`, `app` (le nom de l'appli), `label` « <appli> · <canal> », `kind`
`mxl` (`audio` sans image), `video` et `audio` (les flux MXL que le canal écrit : celui que l'appli
a donné à ses sorties, ou celui d'une de ses sorties), `logo` (le logo de l'appli quand son icône
est une image `data:`). Elle existe si le canal annonce son flux (`flow`, voir « Ses canaux ») ou
s'il a une sortie (sinon le Core ne sait pas ce qu'il écrit : refusé, 400). Elle remplace le flux d'appli qui est le même (`mxl/<id>`). Refusé
(400) : la sortie de l'appli elle-même, et toute boucle (une appli qu'elle alimente déjà,
directement ou en chaîne). Le lien est montré depuis le port du canal (`o:<appli>/ch:<canal>`), à
l'état de l'appli qui écrit (en défaut quand le canal n'écrit plus rien).

```
POST /api/flows/link   {"to": "i:<id>/+", "from": "o:air/ch:A"}
→ {"ok": true, "previous": {"to": "i:<id>/3", "from": ""}}
POST /api/apps/<id>/inputs   {"source": "plugin/air/A"}
```

#### Autant d'entrées que de sources reliées : `multiple`

```toml
[inputs]
path = "/strata/inputs"
multiple = true         # une entrée par source reliée ; Core ≥ 0.5.171
```

Une appli qui prend autant de sources qu'on lui en relie n'a pas de liste fixe : chaque source
reliée est une entrée. Dans **Flux › Routage**, sa carte a toujours un port **+** de plus sur son
bord gauche (et une ligne **+** dans la matrice) : y relier une source lui crée une entrée, couper
une entrée la retire ; « Annuler » fait l'inverse. Une source qu'elle prend déjà ne se relie pas
une deuxième fois. L'appli ne montre que ses entrées : les sources qu'on lui a reliées. Une appli qui laisse choisir
n'importe quelle source chez elle (l'analyse de Probe) ne la déclare pas dans ses `[inputs]` ; sans
entrée ni sortie, elle n'est pas dans le Routage (voir « Les sources du serveur »).

L'appli répond en plus à :

```
POST   <port><path>        {"source": "sdi/c0/1"}   → {"id": "<id>"}   (la nouvelle entrée)
DELETE <port><path>/<id>                            → 2xx (404 : déjà retirée)
```

`GET` rend ses entrées comme d'habitude (`name` : le nom de la source), `PUT <path>/<id>` change
la source de l'une d'elles. `+` n'est jamais l'identifiant d'une entrée (c'est le port du
Routage : `i:<appli>/+`). Le Core les relaie aussi :

```
POST   /api/apps/<id>/inputs           {"source": "<clé>"}  → {"ok": true, "id": "<id>"}
DELETE /api/apps/<id>/inputs/<entrée>
POST   /api/flows/link                 {"to": "i:<id>/+", "from": "s:<clé>"}
→ {"ok": true, "previous": {"to": "i:<id>/<entrée créée>", "from": ""}}
```

Sans `multiple`, rien ne change : pas de port **+**, `POST` refusé (400), couper une entrée la
garde, sans source.

**Par blocs.** Une appli en plusieurs blocs (les studios, voir « Les studios : `[studios]` » ; Core
≥ 0.5.225) a une carte par bloc dans le Routage : ses entrées et ses canaux disent le leur, `block`
(inconnu ou absent : le premier). Le `+` d'une carte crée l'entrée dans son bloc : la création envoie
`{"source": "…", "block": "<bloc>"}`.

### Les studios : `[studios]`

```toml
[studios]                  # elle fait tourner les studios du Core (Core ≥ 0.5.225 ; Strata Studio)
path = "/strata/studios"   # POST : la liste ; GET : ce qui est branché
```

Les studios se règlent dans les réglages du plugin (Réglages › Strata Studio, onglet
Studios, avec un onglet par famille d'équipement) : le numéro, le nom, les
caméras (et leur compte), les Calls, les canaux Graphics, les players, les enregistreurs, le son, le mélangeur
(vMix, ATEM), les écrans, le plateau, les lumières, le stockage, l'IA, ce qui commande
le studio (tablette, écran tactile, Stream Deck), et ce qui se passe à
l'allumage et à la fin. Cet onglet est celui d'une appli active qui déclare `[studios]`. Le Core les lui donne à chaque
changement, et elle les relit à son démarrage et à chaque `/strata/changed` :

```
GET /api/studios                     (administrateur, ou l'appli elle-même : X-Strata-App)
→ {"app": "studio", "studios": [{"id": "studio", "number": 1, "name": "Studio 1",
     "cameras": [{"id": "c-…", "kind": "ptz" | "fixed", "name": "Claire", "address": "10.0.0.20",
                  "port": 0, "user": "admin", "password": "…"}],      (port 0 : 52381)
     "controls": [{"id": "d-…", "kind": "tablet" | "touch" | "deck", "name": "…", "station": "<poste>", "address": "10.0.0.30"}],
     "screen": "web" | "output",
     (depuis le Core 0.5.227 :)
     "mixer": {"kind": "" | "vmix" | "atem", "address": "…", "inputs": [{"n": 1, "key": "<GUID vMix>",
               "what": "<caméra>" | "in:<entrée>" | "deck:<enregistreur>" | "studio" | "mics" | "call:1"}]},
     "store": {"server": "<serveur de fichiers>", "dir": "…", "records": ["pgm", "mp3", "clean", "cams", "mics", "vertical"]},
     "recorders": [{"id": "r-…", "kind": "hyperdeck" | "mixer", "name": "…", "address": "…", "user": "", "password": "",
                    "records": "pgm" | "clean" | "<caméra>" | "iso", "aux": 0}],   (aux, Core 0.5.234 : la sortie AUX de l'ATEM qui l'alimente)
     "lights": {"kind": "" | "ma3" | "node" | "cuecore", "address": "…", "port": 0, "off": "",
                "scenes": [{"id": "…", "name": "Débat", "sequence": 5, "cue": "1", "fade": 2000,
                            "looks": [{"fixture": "f-…", "level": 75, "white": 4300, "color": ""}]}],
                "protocol": "sacn" | "artnet", "multicast": false, "priority": 90,
                "fixtures": [{"id": "f-…", "name": "Face Claire", "model": "…", "universe": 1, "address": 1,
                              "channels": ["dim", "cct", "gm", "0"], "white": [2800, 10000],
                              "shape": "" | "panel" | "spot" | "tube", "x": 1.9, "y": 2.75, "z": 1.4, "aim": "2"}]},
     (depuis le Core 0.5.237 :)
     "lines": [{"id": "l-…", "kind": "audio" | "call" | "graphics" | "other", "name": "Table", "first": 1, "last": 8}],
     "mics": [{"input": "<entrée ou caméra>", "channel": 1}],
     "power": {"on":  {"lights": "" | "show" | "<ambiance>", "cameras": "" | "on", "mixer": "<preset ou macro>",
                       "mics": "" | "open", "recorders": "" | "check", "screen": "" | "on"},
               "off": {"lights": "" | "off" | "<ambiance>", "cameras": "" | "standby" | "home", "mixer": "…",
                       "mics": "" | "cut", "recorders": "" | "copy" | "stop", "screen": "" | "off"},
               "auto": true, "minutes": 30},
     (depuis le Core 0.5.239, et "kind": "player" dans "lines", "kind": "air" avec "channel" et "profile" dans "recorders",
      "players": "" | "cue" | "stop" et "walls": "" | "on" | "off" dans "power" :)
     "players": [{"id": "p-…", "kind": "air" | "hyperdeck" | "vmix", "name": "Jingles", "channel": "A", "address": "…",
                  "user": "", "password": ""}],
     "store": {…, "servers": [{"server": "<serveur de fichiers>", "read": true, "write": true, "dir": "…"}],
               "verify": true, "rushes": 30, "films": 0},
     "back": {"on": true, "brand": "samsung" | "lg" | "sony" | "pjlink", "address": "…", "key": "…",
              "input": "" | "hdmi1" | … | "hdmi4" | "dp" | "sdi"},                  (et "net", pareil, dans chaque écran de "set")
     "dress": {"all": true, "templates": ["<modèle>"], "every": true, "layers": ["<zone>"]},
     "ai": {"on": true, "direct": true, "speech": true, "chapters": false, "questions": false,
            "provider": "<service>", "model": "…", "mcp": ["<connecteur>"], "open": false, "key": "…"},
     (depuis le Core 0.5.229 ; et "x", "z", "h" pour chaque caméra, "turn" (degrés, null : vers sa place) depuis le Core 0.5.238, "shape", "x", "y", "z", "aim" pour chaque projecteur :)
     "set": {"decor": {"file": "<id>.glb" | "", "name": "studio.glb", "size": 8400000, "x": 0, "z": 0, "turn": 0},
             "table": {"shape": "round" | "rect" | "radio" | "none", "size": 2.36, "depth": 1.2, "turn": 0, "places": [139, 189, 239, 289], "host": 0},
             "screens": [{"id": "e-…", "name": "Mur", "tall": false, "width": 2.7, "x": 0.35, "y": 1.68, "z": -3.3,
                          "turn": 0, "stand": false, "back": "" | "black"}]}}]}
POST <port><path>   {"studios": […]}         → 2xx
GET  <port><path>
→ {"studios": {"<studio>": {
     "cameras":  {"<caméra>": {"online": true, "detail": "Sony FR7", "error": "…"}},
     "controls": {"<appareil>": {"online": true, "detail": "15 touches", "error": "…"}},
     "mixer":    {"online": true, "detail": "ATEM Mini Pro", "inputs": [{"n": 1, "key": "…", "name": "Cam 1"}],
                  "macros": [{"n": 0, "name": "Base"}]},
     "recorders": {"<enregistreur>": {"online": true, "detail": "…", "auth": false}},
     "lights":   {"online": true},
     "desk":     {"online": true, "url": "/voltaire/regie"},
     "page":     {"online": true, "url": "/voltaire/control"},
     "screen":   {"online": true, "url": "/voltaire/retour"}}}}
POST <port><path>/screen   {"studio": "<id>"}   → l'écran de contrôle change d'adresse (Core ≥ 0.5.233)
```

`url` : un chemin chez l'appli, que le Core complète : la régie (`desk`), le contrôle (`page`) et l'écran de retour
(`screen`) du studio, ouverts sans connexion aux postes déclarés (`[alone]`). `in:<entrée>` : une autre source reliée au studio, par
l'`id` de son entrée (Core ≥ 0.5.233 ; `pc`, l'ordinateur d'avant, est toujours accepté).

**Les entrées** (Core ≥ 0.5.237). `lines` : ce qui est prévu en plus des caméras. `first` et `last` : les voies dont
le studio se sert (0 : toutes). `mics` : le micro de chaque place, dans l'ordre (`input` vide : aucun ; `channel` 0 : toutes
les voies). L'appli annonce dans `[inputs]` une entrée par caméra et une par `line`, sous le même `id`, reliée ou non ; elle
ne déclare plus `multiple`. À la première mise à jour, le Core reprend dans `lines` les entrées reliées qu'elle
avait déjà ; d'ici là `lines` est `null` et l'appli garde les siennes.

```
GET <port><path>/levels?studio=<id>   → {"inputs": {"<entrée>": [-18.2, -20.0]},     (dBFS, une valeur par voie)
                                         "outputs": {"oreillette": [-20.0, -20.0]}}  (ses canaux de son, Core ≥ 0.5.239)
```

**Players, écrans, stockage, habillages, IA** (Core ≥ 0.5.239). L'image d'un player arrive par la `line` qui a son
`id` ; `air` : la voie `channel` de Strata Air. Un enregistreur `air` prend le profil `profile` (vide : celui de la voie),
et le Core encode et relie lui-même ce qu'il enregistre à cette voie. `back` commande l'écran de retour par le réseau, `net` un
écran du plateau. `store.servers` : où l'appli prend ses médias (`read`) et où elle copie ses tournages (`write`), dans
ce que l'onglet Fichiers lui permet ; `verify` : elle demande au Core de relire la taille de chaque fichier arrivé
(`verify` dans `POST /api/apps/{id}/sends`) ; `rushes` et `films` : les jours où ce serveur les garde (0 : toujours), et
rien ne s'efface sans une copie entière ailleurs. `dress` : les modèles et les zones de Strata Graphics que les émissions
peuvent prendre. `ai.open` : un assistant de l'extérieur lit le studio à `/<studio>/mcp`, avec la clé `ai.key`.

Chaque bouton « Tester » ou « Essayer » de la page demande à l'appli, avec les réglages affichés, même pas encore
enregistrés (le Core remet le mot de passe qu'il garde, si l'adresse n'a pas changé) :

```
POST <port><path>/test   {"studio": "<id>", "what": "…", "id": "…", "with": {…}}   → {"ok": true, "text": "Sony FR7"}
     ce qui répond : "camera", "deck", "recorder", "player", "mixer", "screen", "graphics" (id : le canal), "mcp", "ai"
     un geste : "screen-on", "screen-off", "screen-input", "play", "stop", "walls" (chaque écran dit son nom), "beep",
     "cut" (le mélangeur montre l'entrée id), "back" (il revient à son image), "on", "off" (le studio)
```

L'appli refuse les gestes pendant un tournage. `ok` à `false` : `text` dit pourquoi.

**Les lumières** (`node` et `cuecore` : Core ≥ 0.5.228). `ma3` : grandMA3 onPC ou console, par OSC ;
une ambiance est la cue `cue` de la séquence `sequence`, `off` la commande qui éteint (vide : les
séquences des ambiances s'arrêtent). `cuecore` : CueCore 2 ou 3, `sequence` est le playback, `off`
vaut `all` (tous les playbacks) ou rien. `node` : l'appli envoie elle-même le DMX au node, en sACN ou
en Art-Net (l'univers 1 est le premier du node). `channels` dit ce que commande chaque canal d'un
projecteur : `dim`, `cct` (de `white[0]` à `white[1]` kelvins), `gm` (128 : neutre), `x` (du blanc à la
couleur), `r`, `g`, `b`, `w`, ou une valeur fixe. Un projecteur absent de `looks` est éteint ; `fade` est en
millisecondes.

Ce que l'administrateur règle s'essaye avant d'être enregistré ; l'appli refuse pendant un tournage :

```
POST <port><path>/lights   {"studio": "<id>", "lights": {…}, "do": "…", "id": "…"}
     "scene" : l'ambiance `id` ; "look" : la même, redemandée toutes les 4 s tant que la page la montre
     (10 s sans nouvelle : les lumières reviennent) ; "locate" : le projecteur `id` clignote ; "stop"
→ 204, ou ce qui ne va pas, en texte
```

**Le plateau** (Core ≥ 0.5.229). Tout est en mètres, le centre de la table à l'origine : `x` et `z` au sol (les
murs de fond du décor d'usage sont à `x` = -3,5 et à `z` = -3,5), `y` et `h` en hauteur ; une hauteur à 0 veut dire
« pas placé », les pages lui donnent une place d'usage. Un angle est en degrés : une place, autour de la table ;
`turn`, vers où regarde un écran (0 : vers les `z` positifs). `aim` : ce qu'éclaire un projecteur, une place
(« 1 »…), `left` ou `back` (les murs), rien pour la table. `back` : ce que montre un écran au repos, le fond de
l'émission ou du noir. L'administrateur envoie un décor par `POST /api/studios/decor?name=…` (un GLB complet, sans
compression Draco ni Meshopt, 60 Mo au plus) ; l'appli le lit par `GET /api/studios/decor/<file>`.

Les mots de passe ne sont donnés qu'à l'appli ; un administrateur les lit masqués (`••••••••`), et les
renvoie tels quels sans les changer.

Ce que l'appli tient :

- une entrée par caméra, toujours là, de même `id` que la caméra (son `block` : le studio). La source
  se choisit dans l'onglet Studios ou dans le Routage : c'est le même lien. La retirer vide l'entrée ;
- les entrées `mpgm` et `mclean` (les retours PGM et CLEAN du mélangeur) quand il y en a un ;
  `<studio>-mpgm`… ailleurs que dans le premier ;
- une entrée par autre source qu'on lui relie (un ordinateur, un document, un média) : l'émission dit si elle s'en sert ;
- ses canaux par studio (`block`). Le studio de départ s'appelle `studio` ; à sa première lecture, le
  Core reprend les entrées vidéo déjà là comme caméras fixes, sans changer leur `id` ;
- l'écran de retour : un canal `screen` (`<studio>.screen` ailleurs que dans le premier) ;
- un canal par écran du plateau : `set-<id>` (`<studio>.set-<id>` ailleurs que dans le premier).

Un studio est aussi une régie de la page Postes, au même nom : une tablette ou un écran tactile y est
rangé avec son poste, qui passe à l'antenne sur les canaux du studio.

### Ses sorties : `[outputs]`

```toml
[outputs]               # elle envoie des images (ou du son) vers les sorties du Core
name = "Sorties"
kinds = ["stream", "ndi"] # facultatif : celles qu'elle sait alimenter (stream, ndi, sdi, 2110) ; rien : toutes
audio = false             # facultatif : true, elle n'envoie que du son (aucune sortie vidéo)
channels = "/strata/outputs" # facultatif : ses canaux, à qui le Core donne leurs sorties
live = "/strata/live"     # facultatif (Core ≥ 0.5.218) : ce qui passe sur ses canaux en ce moment
```

Les sorties se créent et se règlent dans le Core, jamais par une appli : les flux réseau (adresse,
clé, encodage ; Flux › IP › Destinations), les sorties NDI (Flux › NDI › Destinations), les sorties
des cartes SDI (un connecteur en sortie) et les flux ST 2110 envoyés (Flux › 2110 › Senders, ceux
qui ont une vidéo ; IPMX compris). Leur `kind` : `stream`, `ndi` (id `ndi:<id>`), `sdi` (id
`sdi:<carte>/<n>`) ou `2110` (id `2110:<flux>`, le `group` de ses essences, sinon l'id de sa vidéo).

**Ses canaux.** Un canal est ce qui sort de l'appli : un player, un canal d'habillage, une
diffusion. Le Core les lit chez elle (depuis la machine, sans identité, à chaque affichage et au
plus toutes les 30 s pendant qu'elle lit ses destinations) :

```
GET <port><channels>
→ {"channels": [{"id": "a", "name": "Player A", "many": false, "outputs": ["sdi:c0/1"], "flow": "air/A"}]}
```

`id` : 64 caractères au plus (stable : le Core le garde) ; `name` : le nom montré ; `many` : il
prend plusieurs sorties (sinon une seule) ; `outputs` (facultatif) : ce qu'il envoie déjà, repris
par le Core quand cette sortie est déjà réservée à l'appli sans canal (les réservations d'avant
les canaux : rien ne change à l'antenne) ; `flow` (facultatif, Core ≥ 0.5.175) : le nom du flux MXL
que le canal écrit (son image ; son son à côté, `<flow>/audio` ; avec `audio = true`, ce son seul,
Core ≥ 0.5.208), qui fait du canal une source même
sans sortie ; `audio: true` (Core ≥ 0.5.234) : ce canal n'a que du son (un retour d'oreillette), écrit dans
`<flow>/audio`. Le flux peut ne pas exister encore, ou ne plus être écrit (un player au noir) : la
source reste listée, `state` à `standby`, et reprend seule ; `active` (facultatif, Core ≥ 0.5.199) :
`false`, rien ne s'y passe (un canal d'appel sans invité) : sa source n'est plus proposée, sauf si
une entrée l'a déjà prise ; le canal, lui, reste dans le Routage ; `group`
(facultatif, Core ≥ 0.5.204) : celui de ses entrées (`/strata/inputs`), en face d'elles. Sans `channels`, l'appli a une seule ligne : ses sorties,
sans canal. Un canal qui a une sortie ou annonce son `flow` est aussi une source pour les entrées des autres applis
(`plugin/<appli>/<canal>`, voir « La sortie d'une autre appli »).

**Ce qui y passe.** Une appli qui sait ce qui est à l'antenne sur ses canaux le dit à l'adresse
`live` (depuis la machine, sans identité ; plusieurs fois par seconde : réponse prête d'avance) :

```
GET <port><live>
→ {"channels": [{"id": "a", "tally": "pgm", "title": "Reportage", "next": "Plateau",
                 "leftMs": 12400, "totalMs": 90000, "endMs": 512000, "running": true,
                 "after": [{"name": "Plateau", "inMs": 12400, "ms": 180000}]}]}
```

`id` : celui du canal ; `tally` : `pgm` (à l'antenne), `pvw` (prêt) ou `""` ; le reste est facultatif :
le sujet, le suivant, ce qui reste du sujet, sa durée, ce qui reste jusqu'à la fin du conducteur,
si le temps avance, et les huit suivants (`inMs` : dans combien de temps, `ms` : sa durée ; `null` :
inconnu). Le Core joint cette adresse aux sources de l'appli dans `/api/sources`
(`"live": {"url", "channel"}`) ; Multiview y lit son tally et ses comptes à rebours.

**Qui prend une sortie** se choisit seulement dans **Flux › Routage** : le canal est un port sur le
bord droit de la carte de l'appli (« Player A »), relié aux sorties que l'appli sait alimenter (un
canal `many: false` n'en prend qu'une). Une sortie que l'appli n'alimente pas elle-même (ou une de
plus sur un canal `many: false`) reçoit le flux que le canal écrit déjà (la sortie NDI d'une appli
vers une sortie SDI, par exemple) : elle n'est pas réservée à l'appli. **Réglages › l'appli › Flux** montre les
sorties de chaque canal et les y relie. La prendre la **réserve** à l'appli (une seule à la fois, elle seule la lance et
l'arrête) ; « — » la libère (rien n'y part plus) ; choisir une source du serveur ou un autre canal la
reprend (demandé d'abord). Le plugin et le canal sont portés par la sortie (`plugin` dans ses
réglages, son canal dans `<données>/dest-channels.json`) ; la fenêtre du flux les montre, en lecture. La carte des régies ne montre pas les sorties : elles suivent le
canal qui les a prises (une option d'un champ `sets` dont la `value` est l'id du canal amène les
sorties de ce canal que le plugin propose aussi dans ce champ).

```
GET /api/apps/<id>/outputs     (administrateur)
→ {"declared": true, "answers": true, "channels": [{id, name, many}],
   "outputs": [{id, kind, name, audioOnly, enabled, plugin, channel, fits, used,
                user: {plugin, name, icon, channelName} | {source, name} | null}]}
PUT /api/apps/<id>/outputs     {"channel": "a", "outputs": ["sdi:c0/1"], "force": false}
GET /api/destinations          (administrateur)
→ {"destinations": [{id, kind, name, plugin, channel, channelName, source, enabled, audioOnly, used,
                     fit: [<applis>], preview, detail, tag, sending}],
   "plugins": [{id, name, icon, feeds}], "channels": [{plugin, id, name, many, outputs}],
   "sources": [{flow, label, kind}]}
PUT /api/destinations/feed     {"id": "<dest>", "source": "<flux>", "force": false}   ("" : coupée, libre)
```

`force` (le Routage, après confirmation) : `PUT …/feed` reprend la sortie à l'appli qui la
tient, même quand elle s'en sert (l'appli est prévenue) ; `PUT …/outputs` donne au canal une sortie
routée ou prise par une autre appli ou un autre canal (reprise, l'autre appli est prévenue), et en
retire une à l'antenne.

**Depuis sa page.** Le plugin peut lire les sorties de ses canaux (`GET
$STRATA_CORE_URL/api/apps/<id>/outputs`, depuis la machine avec `X-Strata-App: <id>`) pour les
montrer, avec le lien vers leur port dans le Routage ; il ne les choisit plus (le `PUT` reste
accepté pour les applis d'avant, mêmes corps et mêmes réponses).
Air : chaque player prend plusieurs sorties (`many`), une sortie ne va qu'à un player. Une section `page` avec
`"flows": true` dit que sa page montre ses entrées et ses sorties : le Core ne montre plus l'onglet
Flux de l'appli (Flux › Routage les montre toujours et seul les règle).

`PUT …/outputs` donne au canal exactement ces sorties : une sortie libre lui est réservée (ou
reprise, réservée à l'appli sans canal), une qui n'y est plus est libérée. Retirer une sortie dont
l'appli **se sert** (elle l'a lancée, ou écrit son flux MXL : `used`) est refusé (409 `on air`)
sans `force`. Router une source sur une sortie prise par une appli est refusé (409) sans `force`. L'interrupteur d'une sortie reste là (coupure d'urgence, confirmée). Le Core
prévient l'appli (`POST /strata/changed`) à chaque changement de ses sorties. Les réservations de
l'ancien onglet Accès des applis (`outputs` de leur configuration) et les destinations qu'elles
avaient créées par l'API sont reprises au démarrage, sur les sorties elles-mêmes.

Une sortie NDI, SDI ou ST 2110 n'a ni adresse ni clé pour l'appli : le Core y envoie le flux donné
tel quel (en ST 2110, toutes les essences du flux : l'image, ses sons `<source>/audio`, comme une
source choisie pour lui dans le Core), et l'arrêt la rend (une sortie NDI ou SDI n'envoie plus rien
; un flux ST 2110 envoie de nouveau son flux `2110/<id>`, du noir et du silence quand personne ne
l'écrit). Les vues des sorties, des flux envoyés et des destinations disent à qui elle est réservée
(`heldBy` : `[{id, name}]`). Une appli voit et pilote les sorties qu'elle a prises, avec le canal
qui les a prises (`channel`, vide : aucun), depuis la machine :

```
GET  $STRATA_CORE_URL/api/apps/<id>/destinations
→ {"destinations": [{id, name, kind, channel, enabled, source, url (sans clé), hasKey, alpha, format, codec, videoKbps, audioKbps, status}]}
POST $STRATA_CORE_URL/api/apps/<id>/destinations/<dest>/start  {"source": "<flux du serveur>", "key": "<clé de ce live>", "alpha": "<flux de la key>"}
POST $STRATA_CORE_URL/api/apps/<id>/destinations/<dest>/stop
```

`source` : un flux du serveur ou un flux MXL écrit par l'appli ; `key` (facultative) remplace la
clé réglée dans le Core (une clé donnée à chaque live). Une appli qui déclare ses canaux envoie
sur chaque sortie le flux du canal qui l'a prise (`channel`), relu après `POST /strata/changed`
(ou à chaque lecture), et rend celles qu'elle n'a plus.

`GET $STRATA_CORE_URL/api/apps/<id>/sent` : toutes les destinations qui envoient un de ses canaux,
celles qu'elle alimente et celles à qui le Core donne le flux du canal, avec l'état du Routage
(`state` : `active`, `standby`, `warming`, `fault`, `off` ; `cause`) :
`{"destinations": [{id, channel, kind, name, state, cause, format, proto, kbps, page}]}`. `proto`,
`kbps` et `page` : d'un flux réseau ; `page` : l'adresse servie par le Core (HTML5 `/output/…`, HLS).

`alpha` (facultatif) : la key de l'image, un flux MXL v210 écrit par l'appli au même grain que
`source` (alpha en luma, plage légale). Quand la destination la prend (`alpha: true`) : une sortie
NDI l'envoie en alpha (UYVA) ; une sortie SDI l'envoie sur le connecteur suivant (fill + key pour
un keyer externe), les deux sorties envoyant toujours la même image. Ignorée sinon : un flux ST 2110
(`alpha: false`) n'envoie que l'image, sans key.

### L'accueil du serveur : `home`

`home = "/strata/home"` (en haut de la fiche, avant les tables) : l'appli remplace la page du Core
(Dashboard). Tant qu'elle est activée et répond, `/` du Core y mène, pour qui y a accès ; `/?cockpit`
garde la page du Core. Sans session, le Core appelle ce chemin (sans identité, une seconde au plus) :

- `{"public": "/p/"}` : il mène à cette page. Elle doit être dans `[relay] public` ;
- `{}` : il montre sa page de connexion.

Pour la remplir, depuis la machine seulement :

```
GET $STRATA_CORE_URL/api/people/<id>/cockpit?host=<hôte par lequel la personne voit le Core>
```

rend ce que montre la page du Core à cette personne : `apps` (`id`, `name`, `icon` en `data:` quand elle
a un logo), `servers`, `instances` (`app`, `server`, `url`, `up`). Et

```
GET $STRATA_CORE_URL/api/health/brief
```

rend l'état de la machine : `{"cpu": 12, "mem": 41.5, "disk": 73.1, "problems": 0}` (en %, `null` :
inconnu ; `disk` : le volume des données).

### Ses réglages propres : `settings`

`settings = "/strata/settings"` (en haut de la fiche, avant les tables). Le Core appelle ce chemin
avec l'identité de l'administrateur (`X-Strata-*`, dont `X-Strata-Lang` : les libellés sont dans sa
langue).

`GET` renvoie les sections, leurs cartes et leurs champs, avec les valeurs :

```json
{"sections": [{"id": "lecture", "name": "Lecture", "icon": "monitor-play", "description": "…",
  "cards": [{"title": "Live montré dans l'appli", "icon": "monitor-play", "description": "…", "fields": [
    {"key": "delay", "type": "select", "label": "Retard derrière la source", "hint": "…", "value": "0",
     "options": [{"value": "0", "label": "Aucun"}, {"value": "5", "label": "+ 5 s"}]},
    {"key": "live", "type": "switch", "label": "Live montré", "value": true},
    {"key": "keepClips", "type": "select", "label": "Garder les clips", "space": "clips", "value": "90", "options": […]}
  ]}]}]}
```

Types : `switch`, `number` (`min`, `max`, `step`, `unit`), `select` (`options`), `text`, `secret`
(`placeholder`), `sources` (une liste ordonnée de clés de sources du Core, en lecture dans le Core : le routage se fait dans Flux › Routage), `list` (des lignes de même
forme : `columns: [{key, label, type: "text"|"number"|"switch"|"select" (`options`), placeholder, width}]`, la valeur est un
tableau d'objets), `sets` (des ensembles nommés qui cochent chacun leurs choix : `options: [{value,
label, group}]`, la valeur est `[{"name": "Régie A", "items": ["graphics/pgm-a"]}]`). `profile` (`kind` :
`video`, `audio` ou `image`) : un profil de fichiers du Core, la valeur est son `id` (le Core en fait une liste
des profils de ce type ; aussi en colonne d'un `list`) ; la page *Production › Profils* dit quelles applis
l'ont choisi (elle lit leurs réglages) et refuse de le supprimer. Un champ avec
`space` est montré avec cet espace dans Stockage (la conservation), pas dans sa section.

Une section avec `place` n'est pas un onglet de l'appli : le Core la montre ailleurs, avec ce que
les autres règlent sur le même sujet. `"newsroom/connectors"` et `"newsroom/protocol"` :
*Production › MOS*, en cartes sous la liste ; `"newsroom/rooms"` : les régies d'*Exploitation › Postes* (un champ `sets` : ses noms suivent
ceux de la page, dans chaque plugin ; la carte de Newsroom, noms fixés, est dans *MOS*. Ses options : players, recorders et sorties ; une option peut dire son `kind`,
`player`, `recorder`, `graphics` ou `output` — une option `output` n'est pas montrée : la sortie
suit le canal qui l'a prise —, sinon celui du canal MOS ou du type de l'appli ; chaque
plugin reçoit toutes les régies, vides comprises ; un plugin met ses voies MOS dans ses options avec
pour `value` l'identifiant du canal MOS : le Core en recopie l'appartenance chez Newsroom,
`<plugin>/<voie>` ; sur un maître, les plugins des membres joignables y apportent aussi les leurs,
chacun reçoit sa part chez lui) ; `"app/mos"` : *Production › MOS*, sous la liste (le nom de l'appli devant le
titre de la carte). Les valeurs
restent à l'appli (`PUT` comme les autres ; dans *MOS*, elles attendent l'« Enregistrer » du Core
comme le reste de la page). Icônes : `monitor-play`, `gauge`, `cast`, `activity`, `clock`, `film`, `radio`,
`scissors`, `key-round`, `upload`, `settings`, `sliders-horizontal`.

**Postes de travail** (Core ≥ 0.5.210). Un poste est un ordinateur déclaré dans *Exploitation ›
Postes* (depuis cet ordinateur : un cookie secret). Sa régie ne fait que le situer. Depuis le Core
0.5.215, il ne règle plus que l'antenne, canal par canal : de n'importe quel ordinateur, chacun ouvre
et prépare ce que ses droits permettent, mais seul un poste déclaré passe à l'antenne, sur ses canaux.
Un administrateur y passe de partout. Le plugin dit ce qu'il sait limiter par poste :

```toml
stations = ["inputs", "outputs"] # facultatif, Core ≥ 0.5.210 ; absent : aucune limite
prep = ["inputs", "outputs"]     # facultatif, Core ≥ 0.5.213 ; ceux qui touchent une antenne : seuls réglés dans Postes
```

Sur une requête qui passe par le Core avec un utilisateur, le Core ajoute :

| En-tête | |
| --- | --- |
| `x-strata-station` | l'identifiant du poste, `open` sur un ordinateur non déclaré |
| `x-strata-station-name` | son nom, encodé % (vide : `open`) |
| `x-strata-station-room` | sa régie, encodée % (vide : aucune) |
| `x-strata-station-inputs` | les entrées (`[inputs]`) où il passe à l'antenne |
| `x-strata-station-outputs` | les canaux (`[outputs]`) où il passe à l'antenne |
| `x-strata-station-prep-inputs` | ceux de ses `prep` : les entrées qu'il peut préparer (`*` depuis 0.5.215) |
| `x-strata-station-prep-outputs` | ceux de ses `prep` : les canaux qu'il peut préparer (`*` depuis 0.5.215) |
| `x-strata-station-rooms` | pour les plugins d'avant 0.5.210 : les régies où il a accès à ce plugin |

`inputs` et `outputs` : `*` pour tout, sinon des identifiants encodés %, séparés par des virgules. Un
côté hors de `prep` est toujours `*`. En-tête absent : un Core d'avant, aucune limite de ce genre. Règle commune : une
commande n'est permise qu'avec le droit de la personne **et** l'accès du poste ; ailleurs,
préparation seulement. MOS, programmations et clés API n'y sont pas soumis. Quand un accès change, le
Core appelle `POST /strata/changed`.

**Préparation et antenne** (`prep`, Core ≥ 0.5.213). Pour un plugin qui touche une antenne, les
en-têtes portent deux droits séparés, que le canal soit relié ou non :

- **antenne** (`x-strata-station-inputs`, `-outputs`) : ce qui part ou s'arrête à l'antenne (lecture,
  stop, envoi, retrait, REC) ;
- **préparation** (`x-strata-station-prep-inputs`, `-prep-outputs`) : ce qui change le contenu du canal
  (playlist, valeurs, cartouches, invité). Ce qui n'appartient à aucun canal (une bibliothèque, un
  modèle) demande la préparation d'un canal au moins ;
- ni l'un ni l'autre : le canal n'est pas montré sur ce poste. En-tête `prep-` absent (un Core
  d'avant) : tout se prépare.

**Une seule main à la fois.** Le plugin retient, en mémoire, quel poste commande chaque canal :

- le poste est `x-strata-station` ; pour `open`, chaque personne compte pour un poste, à son nom ;
- un canal libre est pris par la première commande d'antenne qui vient d'un poste ;
- tenu par un autre poste, une commande d'antenne est refusée (409, avec le nom de ce poste) ; un poste
  qui a l'antenne du canal peut « Prendre la main », aussitôt, sans que rien ne change à l'antenne ;
- chaque page montre le poste qui commande, et le changement arrive en direct ;
- MOS, programmations, clés API et automatismes ne prennent pas la main et n'y sont pas soumis ; sans
  en-tête de poste, il n'y a pas de main.

Une section avec `page` (un chemin chez l'appli, `"page": "/outputs?embed=1"`, `cards` vide) est un
onglet qui montre cette page de l'appli telle quelle (un cadre) : pour un réglage que les champs ne
savent pas dire (un schéma de câblage). La page s'enregistre elle-même. Avec `"flows": true`, elle
montre aussi les entrées et les sorties de l'appli (sans les choisir : « Le routage ») : pas d'onglet
Flux (voir « Ses sorties »).

`PUT` reçoit `{"values": {"<key>": <valeur>, …}}` (seulement les champs changés) et renvoie le
document à jour, ou une erreur `4xx` avec `{"error": "…"}` (montrée telle quelle). L'appli garde ses
réglages elle-même ; le Core ne les enregistre pas.

Quand le Core change ce qu'il règle pour l'appli (droits, places, limites, envois), il appelle
`POST <port>/strata/changed` : l'appli relit `/api/apps/<id>/runtime`.

### Le contrôle et l'API : `[control]`, `[api]`

Une appli qu'on pilote de l'extérieur (surfaces de contrôle, automates, scripts) déclare ce qu'elle
sait faire ; le Core en fait l'onglet **Contrôle**, le même pour toutes : en haut les ports et
interfaces de `[control]` (USB, MIDI, GPI, OSC, TCP), dessous l'API de `[api]` (connexion, commandes,
retours d'état). Le Core **garde les réglages** et les
lui donne ; **l'appli écoute elle-même** ses ports, vérifie la clé et ouvre ses périphériques.

```toml
[control]
osc = 9000                    # elle écoute OSC (UDP) : son port par défaut
tcp = 9001                    # elle écoute un protocole texte (TCP) : son port par défaut
tsl = 9002                    # elle écoute le tally TSL (UDP, TSL UMD v3.1 / v5) : son port par défaut
devices = ["midi"]            # les périphériques qu'elle sait ouvrir : usb (HID), midi, gpi

[api]
http = "/api/v1"              # le début de ses chemins HTTP (relayés par le Core : dans [relay] public)
events = "/api/v1/events"     # son WebSocket de retours d'état
state = "/strata/api/state"   # son état vivant, lu par le Core (voir plus bas)

[[api.commands]]
id = "take"                   # minuscules, chiffres, . - _
group = "Antenne"             # le groupe où elle est rangée à l'écran
name = "Prendre"
description = "Passe à l'antenne un élément du conducteur."
http = "POST /{channel}/take/{item}"   # verbe (GET, POST, PUT, PATCH, DELETE, WS) et chemin, après [api] http
osc = "/livecut/{channel}/take/{item}" # l'adresse, puis ses arguments s'il y en a
tcp = "{channel} take {item}"          # la ligne du protocole texte
body = '{"value": "{value}"}'          # le corps HTTP, s'il y en a un
response = '{"ok": true}'              # un exemple de réponse
params = [
  { id = "channel", name = "Canal", choices = "channel", example = "main" },
  { id = "item", name = "Élément", type = "text", description = "id, nom ou position", example = "1" },
]

[[api.vars]]
id = "{channel}_onair"        # une instance par canal (son état vivant les donne)
name = "À l'antenne"
osc = "/livecut/state/{channel}/onair" # envoyée à chaque changement (retours OSC)
```

- Chaque `{nom}` d'une adresse ou du corps est un de ses `params` (`type` : `text`, `number`,
  `bool` ; `optional` ; `choices` : une liste de son état vivant où choisir la valeur d'une touche ;
  `example` : la valeur des exemples). Un `{nom}` : minuscules, chiffres et `_` entre accolades ;
  le reste n'en est pas (un corps JSON fixe, `'{"mode": "continuous"}'`, passe tel quel). Une
  commande a au moins `http`, `osc` ou `tcp`.
- Le Core ne déclare rien à sa place : il ne montre que ce que l'appli fait vraiment.
- Contrôle n'apparaît qu'avec `osc`, `tcp`, `tsl` ou `devices` ; API qu'avec `[api]`. Le port TSL
  est montré et réglé comme les autres (allumé ou non, port, adresses permises) ; il ne prend pas le
  port OSC (deux ports UDP).

**Ce que le Core garde et lui donne** (`<données>/app-control.json`, la clé dans
`<données>/app-keys.json`), dans `GET /api/apps/<id>/runtime`, relu après `POST /strata/changed` :

```json
"control": {
  "enabled": true,
  "key": "sk_3f…",
  "protocols": {
    "http": {"enabled": true, "port": 0, "allow": [], "feedback": "", "key": true},
    "ws":   {"enabled": true, "port": 0, "allow": [], "feedback": "", "key": true},
    "osc":  {"enabled": true, "port": 8000, "allow": ["10.0.0.0/24"], "feedback": "10.0.0.31:12321", "key": true},
    "tcp":  {"enabled": false, "port": 9001, "allow": [], "feedback": "", "key": true},
    "tsl":  {"enabled": true, "port": 9002, "allow": [], "feedback": "", "key": true}
  },
  "devices": [{"id": "midi:mini:0", "kind": "midi", "name": "Mini", "path": "/dev/snd/midiC1D0",
               "keys": {"0": {"command": "take", "params": {"channel": "main", "item": "1"}}}}]
}
```

- `enabled` : l'API entière. Éteinte : l'appli n'écoute plus OSC ni TCP et refuse ses requêtes
  HTTP et WebSocket (`403`), sauf celles d'une personne connectée au Core (ses propres pages).
- Par protocole : `enabled` (éteint : pas d'écoute, ou `403`), `port` (OSC, TCP ; HTTP et WebSocket
  passent par le Core, sur ses ports), `allow` (adresses ou réseaux `10.0.0.0/24` ; vide : toutes ;
  en HTTP, l'adresse est la dernière de `X-Forwarded-For`, posé par le Core), `feedback` (OSC : où
  envoyer les retours, `hôte:port`), `key` (HTTP, WebSocket : la clé exigée).
- **La clé** : `sk_` et 40 caractères, une par appli, faite par le Core (*Nouvelle clé* la remplace,
  l'ancienne ne vaut plus aussitôt). L'appli la vérifie : `Authorization: Bearer <clé>` (ou
  `?key=<clé>` pour un WebSocket). Le relais du Core la laisse passer telle quelle. Sans `key`,
  les adresses permises entrent sans clé.
- **Retours OSC** : à chaque changement d'une variable, un message à son adresse `osc`, avec sa
  valeur en argument (une chaîne), vers `feedback`.
- `devices` : les périphériques donnés à l'appli et allumés, avec leur fichier (`path`, absent s'il
  n'est pas branché) et ce que fait chaque touche (numérotées à partir de 0 : une note MIDI, une
  entrée GPIO, une touche USB) : la commande et ses paramètres.
- `control` absent (un Core plus ancien, ou rien de déclaré) : l'appli garde ses propres réglages.

**Son état vivant** : `GET <[api] state>` (le Core, depuis la machine, sans identité), lu à chaque
affichage de l'onglet :

```json
{"clients": {"http": 2, "ws": 1, "osc": 1, "tcp": 0},
 "errors": {"tcp": "port 9001: address in use"},
 "devices": [{"id": "midi:mini:0", "state": "ok", "keys": 128, "error": null}],
 "vars": [{"id": "main_onair", "decl": "{channel}_onair", "scope": "Principal", "value": "Bandeau",
           "osc": "/livecut/state/main/onair"}],
 "choices": {"channel": [{"value": "main", "label": "Principal"}]}}
```

`clients` : connectés maintenant (HTTP, OSC : entendus dans la dernière minute) ; `errors` : un
protocole qui n'écoute pas ; `devices[].state` : `ok` (ouvert), `waiting`, `error` ; `keys` : ses
touches (la grille des ports, onglet Contrôle) ; `vars` : chaque variable (`$(<appli>:<id>)` à l'écran),
`scope` le canal ou ce qu'elle concerne. Quand cet état change, l'appli le dit (au plus une fois par
seconde) : `POST $STRATA_CORE_URL/api/control/<id>/changed` (depuis la machine, sans corps) ; les
pages ouvertes le relisent (domaine `control`).

**Les périphériques.** Le Core les liste (*Détecter*) d'après `/sys` : USB HID (`/sys/class/hidraw`,
bus USB ; id `usb:<vid>:<pid>:<série>`), MIDI (`/sys/class/sound/midiC*D*` ; id
`midi:<carte>:<n>`, 128 touches : les notes), GPIO (`/sys/bus/gpio/devices/gpiochip*` ; id
`gpi:<puce>`, une touche par ligne). Un périphérique n'est donné qu'à **une** appli à la fois (refusé
sinon) ; c'est **elle qui l'ouvre** (elle seule sait quoi en faire et à quel rythme), le Core ne le lit
pas. Débranché : « Absent ». *Non testé avec du matériel* : la liste est vérifiée sur un `/sys`
simulé (`STRATA_SYS_ROOT=<dossier>` : le Core y lit `sys/` et `proc/` au lieu de ceux de la machine),
et aucune appli n'ouvre encore de périphérique (Graphics n'en déclare pas).

**Bitfocus Buttons** (carte de l'API, onglet Contrôle) : les valeurs à recopier, en OSC (hôte, port d'envoi,
port des retours) ou en HTTP (URL de base, en-tête de la clé, WebSocket des retours) ; *Profil*
télécharge un JSON (`"format": "strata-control-profile"`, version 1 : connexion, commandes,
variables), pas encore un fichier d'import de Bitfocus Buttons.

**API du Core** (administrateurs) : `GET`/`PUT /api/control/<id>` (déclarations, réglages,
périphériques vus, clé masquée, état vivant ; `PUT` prend `{enabled, protocols, devices}`),
`GET /api/control/<id>/key` (la clé, pour la copier), `POST /api/control/<id>/key` (une nouvelle).

### Un poste seul : `[alone]`

```toml
[alone]                              # core = ">=0.5.234"
paths = ["/*/control/", "/api/"]     # les débuts de chemin qu'un poste ouvre sans que personne ne se connecte
rights = ["studio.run"]              # ses droits dans l'appli (des [[rights]] de la fiche)
asks = { call = ["call.invite"] }    # ce qu'il fait faire à d'autres plugins à travers elle : par plugin, ses droits là-bas
```

Pour une tablette posée dans un studio : personne ne s'y connecte. Un ordinateur déclaré dans *Exploitation ›
Postes* ouvre ces chemins ; l'appli reçoit une identité (`X-Strata-User-Id: station:<id>`, le nom du poste dans
`X-Strata-User-Name`), les droits de `rights` et l'antenne du poste (`X-Strata-Station-Outputs`), jamais
administrateur. Le reste de l'appli demande toujours une personne ; quelqu'un de connecté sur ce poste reste
lui-même.

`*` vaut pour un segment quelconque (`/*/control/` : le contrôle de chaque studio), ici comme dans `[relay] public`
(`core = ">=0.5.235"`).

Un ordinateur inconnu qui ouvre une de ces pages voit un code (« 7F2K-9Q ») : un administrateur l'ajoute avec
ce code dans *Postes › Ajouter un poste*, et la page s'ouvre. Rangé dans la régie d'un studio, il y a l'antenne.
Par Strata Gate, ces chemins n'existent pas.

### Commander un autre plugin au nom d'une personne

Un plugin qui en pilote d'autres (Control : un bouton lance un player d'Air) passe par le Core, depuis la
machine : `POST $STRATA_CORE_URL/api/apps/<autre>/ask` avec `X-Strata-App: <le sien>` et

```json
{"method": "POST", "path": "/api/channels/A/cmd", "body": {"cmd": "play"},
 "user": "<X-Strata-User-Id reçu>", "station": "<X-Strata-Station reçu>"}
```

L'autre plugin reçoit la demande comme si la personne la faisait elle-même : son identité, ses droits
**dans ce plugin** (`X-Strata-Rights`) et ce que son poste met à l'antenne. Sa réponse est rendue telle
quelle (statut et corps, 16 Mo au plus ; `502` s'il ne répond pas dans les 10 s, `404` s'il n'est pas
actif, `403` si la personne ne le voit pas). Sans `user`, la demande est celle du Core : `GET` seulement,
pour suivre un état. Jamais `/strata/…` au nom de quelqu'un. `user` peut être un poste seul (`station:<id>`,
reçu tel quel) : il n'a alors que les droits de `[alone] asks` de la fiche de l'appli qui demande.

### Le garde-fou des ressources

Le même pour toutes les applis (Santé › Ressources). Avant de lancer à la main quelque chose de lourd
(un enregistrement, un live), l'appli demande :

```
GET $STRATA_CORE_URL/api/guard
→ {"enabled": true, "ok": false, "over": [{"what": "cpu", "value": 93, "max": 90}], "cpu": 93, "memory": 40, "outMbps": 12.5, "limits": {…}}
```

`ok: false` : elle refuse en disant pourquoi (`what` : `cpu`, `memory`, `out`). Ce qui tourne déjà
continue ; ce qui est programmé démarre quand même.

### Ses unités de test : `[tests]`

Réglages › Système › Tests mesure ce que coûte **une unité** de chaque élément du serveur (un flux
du Core, un canal d'un plugin) sur chaque ressource : processeurs, mémoire, encodeur et décodeur
GPU, réseau, disque. Un plugin y a une ligne par unité qu'il déclare dans sa fiche ; sans `[tests]`,
il n'en a pas.

```toml
[tests]
path = "/strata/test"     # sa route de test

[[tests.units]]
id = "channel"            # minuscules, chiffres, tirets
name = "canal ProRes 1080p50"
icon = "radio"            # facultatif : une icône lucide (sinon celle du plugin)
```

La route de test, appelée par le Core sur le port interne du plugin :

| Appel | Ce que fait le plugin |
| --- | --- |
| `POST <path>` `{"unit": "channel", "count": 2, "seconds": 16}` | fait tourner `count` unités comme en vrai (même travail, pas d'antenne), pendant `seconds`, puis répond `{"ok": true}` (ou `{"ok": false, "error": "…"}`) |
| `DELETE <path>` | arrête aussitôt le test en cours (on a arrêté le test) |
| `GET <path>` | `{"running": {"channel": 3}}` : les unités ouvertes en ce moment (la colonne « Utilisé ») |

Pendant le `POST`, le Core mesure ce que prend le processus du plugin et ses enfants (le même relevé
que Santé › Ressources), moins ce qu'il prenait avant, divisé par `count`. Le plugin doit donc être
lancé par le Core (`[run]`) ; lancé à part, sa ligne reste « non mesuré ». Les tests ne se lancent
pas tant que quelque chose est à l'antenne (un flux du Core, une unité ouverte d'un plugin).

### Demander avant d'ouvrir une unité

Quand la répartition est appliquée (Réglages › Tests, « Appliquer la répartition »), chaque élément a
une réserve. Avant d'ouvrir une unité de plus, le plugin demande au garde-fou, en disant combien il en
a déjà :

```
GET $STRATA_CORE_URL/api/guard?unit=channel&running=5      (en-tête X-Strata-App: <son id>)
→ {"ok": false, "reason": "the reserve of Air · canal ProRes 1080p50 is full (5 reserved)",
   "unit": {"ok": false, "applied": true, "reserved": 5, "running": 5, "reason": "…"}, "over": [{"what": "reserve", …}], …}
```

`ok: false` : il n'ouvre pas l'unité et montre la raison. Ce qui tourne déjà n'est jamais coupé.
Sans `unit`, la réponse est celle du garde-fou des ressources ci-dessus. Le nombre `running` dit au
Core ce qui tourne quand le plugin ne répond pas au `GET` de sa route de test.

Les flux du Core suivent la même règle : créer ou activer un flux (ST 2110, SDI, NDI, flux réseau,
destination IP) au-delà de sa réserve est refusé (409, même raison).

### Enregistrer dans l'interface d'une appli

Les applis suivent la même règle que le Core ([DEVELOPPEMENT.md](DEVELOPPEMENT.md#enregistrer-et-temps-réel-dans-linterface)) :
un état s'applique aussitôt (sans message de réussite, remis comme avant si refusé) ; un
formulaire passe par la `SaveBar` de `@strata/ui`, une seule par page, qui montre l'envoi, garde
l'erreur (`error`) et dit un conflit (`conflict`, avec `onReload`) au lieu d'écraser ce qu'un autre
a changé. La copie locale ne garde que les champs changés ; le reste suit ce que dit l'appli.

### Ce que l'appli garde pour elle

- Ses réglages propres (décrits au Core, enregistrés par elle).
- Son interface, construite avec `@strata/ui` (le paquet `strata-ui-<version>.tgz` des releases du
  Core).

## Le catalogue de la Bibliothèque

La Bibliothèque montre les applis Strata connues du Core (`crates/strata-core-server/catalog.json` :
dépôt, nom, icône) et **celles qu'il trouve tout seul** : tout dépôt `StrataApp-<Nom>` du propriétaire
du dépôt du Core (`DamienP2`), non archivé, avec le nom et l'icône de sa `strata-app.toml` (branche
par défaut). Une nouvelle appli n'a donc rien à demander au Core : un dépôt `StrataApp-*` qui publie
une release suffit. Pour chacune, la description du dépôt sur GitHub, sa dernière release qui
accepte ce Core, et si elle est déjà installée ; « Installer » passe par l'installation habituelle.
Une appli apparaît comme installable dès que son dépôt publie une release au format décrit plus haut.
GitHub est relu toutes les heures (bouton « Actualiser » pour le faire tout de suite). Une appli dont le dépôt ne
suit pas ce nom : l'ajouter à `catalog.json` (elle arrive avec la version suivante du Core) ; en
attendant, « Installer une appli » accepte n'importe quel dépôt.
