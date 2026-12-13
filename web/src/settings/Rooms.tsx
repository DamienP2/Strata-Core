// Production › Régies : une régie par onglet ; en bas, ses ressources (les players, recorders,
// habillages et flux des plugins, un interrupteur chacune) ou ses postes de travail (un
// interrupteur par plugin). Les sorties n'y sont pas : chacune suit le canal du plugin qui l'a prise
// (Réglages › le plugin › Sorties, `/api/destinations`), gardée dans la régie avec lui. Le Core ne garde que les postes : chaque plugin décrit ses choix par
// régie dans un champ `sets` d'une section `place: "newsroom/rooms"` (docs/APPLIS.md) ; la page les
// réunit par nom de régie et renvoie à chacun sa part (PUT /api/apps/<id>/settings), toutes les
// régies dans chacun.
//
// Chaque changement s'enregistre aussitôt, sans bouton : la page relit d'abord l'état du serveur et
// y applique le changement (ce qu'un autre a fait entre-temps reste), puis envoie ce qui diffère ;
// en attendant, elle montre déjà le résultat. Les changements faits ailleurs arrivent par les
// révisions (`rooms`, `apps`, `servers`, `mos`).
//
// Sur un maître, les plugins des membres joignables en apportent aussi (GET /api/cluster/rooms) :
// leurs éléments ont une clé préfixée par le serveur (ceux de ce serveur : sans préfixe), et leur
// part s'enregistre chez eux (PUT /api/cluster/members/<id>/apps/<plugin>/settings). Les postes
// restent ceux de ce serveur.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, Clapperboard, Ellipsis, Plus, Trash2 } from 'lucide-react';
import { Empty, Modal, Switch, confirmDialog, openContextMenu, promptDialog, t, toast, type MenuEntry } from '@strata/ui';
import { useRevs } from '../resource';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import type { SettingField, SettingsDoc } from './AppSettings';
import type { AppInfo } from './Library';
import { PageHero } from './PageHero';

interface MosChannel {
  id: string;
  name: string;
  kind?: string;
}
interface MosApp {
  id: string;
  name: string;
  icon?: string;
  kind: string | null;
  channels: MosChannel[];
}
interface MosState {
  apps: MosApp[];
  settingsOf?: string[];
}

/** Ce qu'un serveur apporte : ses plugins MOS et leurs réglages. `server` : '' pour celui-ci. */
interface Source {
  server: string;
  name: string;
  mos: MosApp[];
  docs: Record<string, SettingsDoc>;
}

interface ClusterRooms {
  name: string;
  servers: { server: { id: string; name: string }; mos: MosState; docs: Record<string, SettingsDoc>; apps?: { id: string; name: string; icon: string }[] }[];
}

type Cat = 'play' | 'rec' | 'gfx' | 'str' | 'out';

/** Un choix d'un plugin : `app` (sur `server`) règle le champ `field`, qui coche `value`. */
interface Item {
  key: string;
  server: string;
  app: string;
  field: string;
  value: string;
  name: string;
  /** Le groupe que l'option dit (« SDI », « NDI ») ; absent d'une valeur gardée inconnue (`known`). */
  group?: string;
  known: boolean;
  cat: Cat;
  /** Le plugin dont c'est la voie (sa carte). */
  plugin: string;
  /** Ce qu'il amène avec lui dans une régie (la sortie d'un player). */
  with?: string[];
}

/** Un poste dans une régie, et les plugins auxquels il y a accès (`*` : tous). */
interface Seat {
  id: string;
  apps: string[];
}

interface Room {
  name: string;
  items: string[];
  stations: Seat[];
}

interface Station {
  id: string;
  name: string;
  rooms: { name: string; apps: string[] }[];
  lastSeen: number | null;
}

/** Un champ `sets` d'un plugin d'un serveur, et sa valeur reçue. */
interface SetsField {
  server: string;
  app: string;
  key: string;
  value: Room[];
}

/** La clé d'un choix : celle d'un autre serveur commence par son identifiant. */
const keyOf = (server: string, app: string, field: string, value: string) => `${server ? `${server}\u0002` : ''}${app}\u0001${field}\u0001${value}`;
const fieldId = (f: { server: string; app: string; key: string }) => `${f.server}\u0001${f.app}\u0001${f.key}`;

const TAGS: Record<string, string> = { 'ST 2110': '2110', Graphics: 'GFX', Restream: 'STR', LiveCut: 'LC', Newsroom: 'NR' };

/** L'étiquette courte d'un choix : « Air », « SDI », « GFX ». */
const tagOf = (s: string) => TAGS[s] ?? (s.length <= 4 ? s : s.slice(0, 3).toUpperCase());

function catOf(kind: string): Cat {
  if (kind === 'player' || kind === 'video' || kind === 'playout') return 'play';
  if (kind === 'recorder' || kind === 'record') return 'rec';
  if (kind === 'graphics' || kind === 'cg') return 'gfx';
  if (kind === 'output' || !kind) return 'out';
  return 'str';
}

/** Les postes d'une régie, avec leurs plugins. */
const seatsIn = (stations: Station[], name: string): Seat[] =>
  stations.flatMap((st) => st.rooms.filter((r) => r.name === name).map((r) => ({ id: st.id, apps: r.apps })));

/** Une sortie de ce serveur prise par un canal d'un plugin. */
interface Held {
  id: string;
  plugin: string;
  channel: string;
}

/** Les choix des plugins de tous les serveurs, leurs champs `sets` et les régies qu'ils nomment ;
 * `held` : les sorties de ce serveur et le canal qui les tient (elles suivent son player). */
function gather(sources: Source[], stations: Station[], held: Held[] = []) {
  const items = new Map<string, Item>();
  const fields: SetsField[] = [];
  const names: string[] = [];
  for (const src of sources) {
    const { server, mos, docs } = src;
    // Newsroom d'abord : ses régies sont celles des conducteurs.
    const apps = Object.keys(docs).sort((a, b) => Number(b === 'newsroom') - Number(a === 'newsroom') || a.localeCompare(b));
    for (const app of apps) {
      for (const s of (docs[app].sections ?? []).filter((x) => x.place === 'newsroom/rooms')) {
        for (const c of s.cards) {
          for (const f of c.fields.filter((x): x is SettingField => x.type === 'sets')) {
            for (const o of f.options ?? []) {
              const { kind, with: linked } = o as { kind?: string; with?: string[] };
              const [conn, ch] = o.value.split('/');
              const m = ch !== undefined ? mos.find((x) => x.id === conn) : undefined;
              const channel = m?.channels.find((x) => x.id === ch);
              const k = keyOf(server, app, f.key, o.value);
              items.set(k, {
                key: k,
                server,
                app,
                field: f.key,
                value: o.value,
                name: o.label || o.value,
                group: m ? undefined : o.group || undefined,
                known: true,
                cat: catOf(kind ?? channel?.kind ?? m?.kind ?? ''),
                plugin: m ? m.id : app,
                with: linked?.map((v) => keyOf(server, app, f.key, v)),
              });
            }
            const value = (Array.isArray(f.value) ? f.value : []) as Room[];
            fields.push({ server, app, key: f.key, value });
            for (const r of value) {
              if (r.name && !names.includes(r.name)) names.push(r.name);
              for (const v of r.items ?? []) {
                const k = keyOf(server, app, f.key, v);
                if (!items.has(k)) items.set(k, { key: k, server, app, field: f.key, value: v, name: v, known: false, cat: 'out', plugin: app });
              }
            }
          }
        }
      }
    }
  }
  // Les voies MOS de chaque plugin (players, recorders…) : gardées dans le champ du plugin s'il en a
  // un, sinon dans celui de la Newsroom de son serveur (`<plugin>/<voie>`) ; Newsroom reçoit aussi une
  // copie des premières (`twin`), pour envoyer ses conducteurs aux régies (celle de ce serveur pour
  // un membre qui n'en a pas).
  const twin = new Map<string, { field: string; value: string }>();
  const alias = new Map<string, string>();
  const local = fields.find((f) => !f.server && f.app === 'newsroom');
  for (const { server, mos } of sources) {
    const nr = fields.find((f) => f.server === server && f.app === 'newsroom');
    for (const m of mos) {
      const own = fields.find((f) => f.server === server && f.app === m.id);
      for (const ch of m.channels ?? []) {
        const [field, value] = own ? [own, ch.id] : nr ? [nr, `${m.id}/${ch.id}`] : [null, ''];
        if (!field) continue;
        const k = keyOf(server, field.app, field.key, value);
        const copy = own ? (nr ?? local) : undefined;
        if (copy) {
          const v = `${m.id}/${ch.id}`;
          twin.set(k, { field: fieldId(copy), value: v });
          // Deux serveurs qui donnent la même voie à la même Newsroom : la copie ne dit plus laquelle.
          const ck = keyOf(copy.server, copy.app, copy.key, v);
          alias.set(ck, alias.has(ck) && alias.get(ck) !== k ? '' : k);
        }
        const had = items.get(k);
        if (had?.known) {
          if (had.cat === 'out') had.cat = catOf(ch.kind ?? m.kind ?? '');
          continue;
        }
        items.set(k, { key: k, server, app: field.app, field: field.key, value, name: ch.name || ch.id, known: true, cat: catOf(ch.kind ?? m.kind ?? ''), plugin: m.id });
      }
    }
  }
  // La copie chez Newsroom d'une voie gardée par son plugin : la même ligne.
  for (const k of alias.keys()) items.delete(k);
  // Un canal amène les sorties qu'il a prises (celles que son plugin propose dans son champ).
  for (const i of items.values()) {
    if (i.server || i.cat === 'out') continue;
    const mine = held.filter((h) => h.plugin === i.app && h.channel === i.value).map((h) => keyOf('', i.app, i.field, h.id));
    const linked = [...new Set([...(i.with ?? []), ...mine.filter((k) => items.has(k))])];
    if (linked.length) i.with = linked;
  }
  const rooms: Room[] = names.map((name) => ({
    name,
    items: [
      ...new Set(
        fields
          .flatMap((f) => (f.value.find((r) => r.name === name)?.items ?? []).map((v) => keyOf(f.server, f.app, f.key, v)))
          .map((k) => alias.get(k) ?? k)
          .filter((k) => items.has(k)),
      ),
    ],
    stations: seatsIn(stations, name),
  }));
  for (const st of stations)
    for (const { name } of st.rooms) if (!rooms.some((r) => r.name === name)) rooms.push({ name, items: [], stations: seatsIn(stations, name) });
  return { items, fields, rooms, twin };
}

/** La valeur d'un champ pour ces régies : toutes, avec leurs choix de ce champ (Newsroom : avec la
 * copie des voies gardées par leur plugin). */
const valueFor = (f: SetsField, rooms: Room[], items: Map<string, Item>, twin: Map<string, { field: string; value: string }>) =>
  rooms.map((r) => ({
    name: r.name.trim(),
    items: [
      ...new Set([
        ...r.items
          .map((k) => items.get(k))
          .filter((i): i is Item => !!i && i.server === f.server && i.app === f.app && i.field === f.key)
          .map((i) => i.value),
        ...r.items.map((k) => twin.get(k)).flatMap((x) => (x && x.field === fieldId(f) ? [x.value] : [])),
      ]),
    ],
  }));

const CAT_TITLE: Record<Cat, string> = { play: 'Players', rec: 'Recorders', gfx: 'Graphics', str: 'Streams', out: 'Outputs' };
/** Les groupes montrés : les sorties suivent leur canal. */
const CATS: Cat[] = ['play', 'rec', 'gfx', 'str'];

/** Le logo d'un plugin. */
function Logo({ icon, size = 18 }: { icon?: string; size?: number }) {
  const Icon = appIcon(icon ?? '');
  return (
    <span className="core-room-logo">
      <Icon size={size} />
    </span>
  );
}

/** Ce que la page lit du serveur. */
interface Snap {
  held: Held[];
  mos: MosApp[];
  docs: Record<string, SettingsDoc>;
  cluster: ClusterRooms;
  stations: Station[];
  here: string | null;
}

const EMPTY: Snap = { held: [], mos: [], docs: {}, cluster: { name: '', servers: [] }, stations: [], here: null };

/** L'état du serveur : ses plugins MOS, leurs réglages, ceux des membres, les postes. */
async function readAll(): Promise<Snap> {
  const [mos, sts, cluster, dests] = await Promise.all([
    api<MosState>('GET', '/api/mos'),
    api<{ stations: Station[]; here: string | null }>('GET', '/api/stations'),
    api<ClusterRooms>('GET', '/api/cluster/rooms').catch(() => ({ name: '', servers: [] })),
    api<{ destinations: Held[] }>('GET', '/api/destinations').catch(() => ({ destinations: [] })),
  ]);
  const docs = await Promise.all((mos.settingsOf ?? []).map(async (id) => [id, await api<SettingsDoc>('GET', `/api/apps/${id}/settings`).catch(() => null)] as const));
  return {
    held: dests.destinations.filter((d) => d.plugin && d.channel).map(({ id, plugin, channel }) => ({ id, plugin, channel })),
    mos: mos.apps,
    docs: Object.fromEntries(docs.filter((x): x is readonly [string, SettingsDoc] => !!x[1])),
    cluster,
    stations: sts.stations,
    here: sts.here,
  };
}

const sourcesOf = (s: Snap): Source[] => [
  { server: '', name: s.cluster.name, mos: s.mos, docs: s.docs },
  ...s.cluster.servers.map((x) => ({ server: x.server.id, name: x.server.name, mos: x.mos?.apps ?? [], docs: x.docs ?? {} })),
];

type Gathered = ReturnType<typeof gather>;
/** Un changement des régies, rejoué sur l'état le plus récent du serveur. */
type Op = (rooms: Room[], g: Gathered) => Room[];

const need = (rooms: Room[], name: string) => {
  const r = rooms.find((x) => x.name === name);
  if (!r) throw new Error(t('Not found'));
  return r;
};

/** Envoie ce qui diffère entre les régies lues (`g`) et `next` : la part de chaque plugin, chez lui,
 *  puis les postes. */
async function write(g: Gathered, stations: Station[], next: Room[]) {
  const names = next.map((r) => r.name.trim());
  if (names.some((n) => !n) || new Set(names).size !== names.length) throw new Error(t('Each control room needs its own name'));
  const byApp = new Map<string, { server: string; app: string; values: Record<string, unknown> }>();
  for (const f of g.fields) {
    const v = valueFor(f, next, g.items, g.twin);
    if (JSON.stringify(v) === JSON.stringify(valueFor(f, g.rooms, g.items, g.twin))) continue;
    const id = `${f.server}\u0001${f.app}`;
    const had = byApp.get(id) ?? { server: f.server, app: f.app, values: {} };
    byApp.set(id, { ...had, values: { ...had.values, [f.key]: v } });
  }
  for (const { server, app, values } of byApp.values()) {
    if (server) await api('PUT', `/api/cluster/members/${encodeURIComponent(server)}/apps/${encodeURIComponent(app)}/settings`, { values });
    else await api('PUT', `/api/apps/${app}/settings`, { values });
  }
  for (const x of stations) {
    const want = next.flatMap((r) => r.stations.filter((y) => y.id === x.id).map((y) => ({ name: r.name.trim(), apps: y.apps })));
    if (JSON.stringify(want) !== JSON.stringify(x.rooms)) await api('PUT', `/api/stations/${x.id}`, { rooms: want });
  }
}

/** La régie en cours de création. */
interface Draft {
  name: string;
  items: string[];
  seats: string[];
}

export function RoomsPage({ apps }: { apps: AppInfo[] | null }) {
  const [snap, setSnap] = useState<Snap | null>(null);
  // Le résultat des changements en cours d'envoi, montré tout de suite.
  const [view, setView] = useState<Room[] | null>(null);
  const [selName, setSelName] = useState<string | null>(null);
  const [tab, setTab] = useState<'res' | 'seats'>('res');
  const [draft, setDraft] = useState<string | null>(null);
  const [creating, setCreating] = useState<Draft | null>(null);
  const queue = useRef<Promise<void>>(Promise.resolve());
  const pending = useRef(0);
  const cancelRename = useRef(false);
  const alive = useRef(true);
  useEffect(
    () => () => {
      alive.current = false;
    },
    [],
  );

  const load = useCallback(async () => {
    try {
      const s = await readAll();
      if (alive.current) setSnap(s);
    } catch (err) {
      if (!alive.current) return;
      toast(friendly(err), 'error');
      setSnap((p) => p ?? EMPTY);
    }
  }, []);
  // Au chargement, et dès que les postes, les serveurs, les réglages des plugins ou MOS changent
  // ailleurs (pas pendant un envoi : relu à sa fin).
  const revs = useRevs(['rooms', 'servers', 'apps', 'mos']);
  useEffect(() => {
    if (!pending.current) void load();
  }, [revs, load]);

  const g = useMemo(() => (snap ? gather(sourcesOf(snap), snap.stations, snap.held) : null), [snap]);
  if (!g || !snap) return <PageHero icon={<Clapperboard size={26} />} title={t('Control rooms')} />;

  const sources = sourcesOf(snap);
  const many = sources.length > 1;
  const serverName = (id: string) => sources.find((x) => x.server === id)?.name ?? id;
  const list = view ?? g.rooms;
  const cur = list.find((r) => r.name === selName) ?? list[0] ?? null;
  const owner = (k: string) => list.find((r) => r.items.includes(k));
  // Les plugins : leur nom et leur logo, d'où qu'ils viennent.
  const metaOf = (id: string) => {
    const a = apps?.find((x) => x.id === id) ?? sources.flatMap((x) => x.mos).find((x) => x.id === id) ?? snap.cluster.servers.flatMap((x) => x.apps ?? []).find((x) => x.id === id);
    return { name: a ? plainName(a.name) : id, icon: a?.icon };
  };
  const nameOf = (id: string) => metaOf(id).name;
  /** L'étiquette du groupe d'un élément, quand ce n'est pas son plugin. */
  const tagIn = (i: Item) => (i.group && plainName(i.group) !== nameOf(i.plugin) ? tagOf(i.group) : undefined);
  const access = (apps ?? []).map((a) => a.id).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
  const stationOf = (id: string) => snap.stations.find((x) => x.id === id);

  /** Montre le changement, puis l'envoie (à la suite des autres). */
  const commit = (op: Op) => {
    try {
      setView(op(list, g));
    } catch (err) {
      toast(friendly(err), 'error');
      return;
    }
    pending.current++;
    queue.current = queue.current
      .then(async () => {
        const s = await readAll();
        const fresh = gather(sourcesOf(s), s.stations, s.held);
        await write(fresh, s.stations, op(fresh.rooms, fresh));
      })
      .catch((err) => toast(friendly(err), 'error'))
      .then(async () => {
        if (--pending.current) return;
        await load();
        if (alive.current && !pending.current) setView(null);
      });
  };
  const patch = (name: string, f: (r: Room, rooms: Room[], g: Gathered) => Partial<Room>): Op => (rooms, gg) => {
    const r = need(rooms, name);
    const p = f(r, rooms, gg);
    return rooms.map((x) => (x === r ? { ...x, ...p } : x));
  };

  const setItem = (name: string, k: string, on: boolean) =>
    commit(
      patch(name, (r, rooms, gg) => {
        // Un player amène sa sortie (si aucune autre régie ne l'a) et la remporte.
        const linked = gg.items.get(k)?.with ?? [];
        const by = (x: string) => rooms.find((y) => y.items.includes(x));
        if (!on) return { items: r.items.filter((x) => x !== k && !linked.includes(x)) };
        const o = by(k);
        if (o && o !== r) throw new Error(t('Already in {room}', { room: o.name }));
        return { items: [...new Set([...r.items, k, ...linked.filter((x) => !by(x))])] };
      }),
    );

  const nextName = () => {
    let n = 0;
    let name = '';
    do name = `${t('Control room')} ${String.fromCharCode(65 + n++)}`;
    while (list.some((r) => r.name === name));
    return name;
  };
  const uniqueName = (name: string, except?: Room) => !!name && !list.some((r) => r !== except && r.name === name);

  const rename = () => {
    if (cancelRename.current) {
      cancelRename.current = false;
      return;
    }
    if (draft === null || !cur) return;
    const name = draft.trim();
    setDraft(null);
    if (name === cur.name) return;
    if (!uniqueName(name, cur)) {
      toast(t('Each control room needs its own name'), 'error');
      return;
    }
    const old = cur.name;
    setSelName(name);
    commit(patch(old, () => ({ name })));
  };
  const remove = async () => {
    if (!cur) return;
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: cur.name }), confirm: t('Delete'), danger: true }))) return;
    const at = list.indexOf(cur);
    const name = cur.name;
    setSelName(list.filter((r) => r !== cur)[Math.max(0, at - 1)]?.name ?? null);
    commit((rooms) => {
      need(rooms, name);
      return rooms.filter((r) => r.name !== name);
    });
  };

  // Les ressources : tous les choix connus des plugins, et ceux de la régie.
  const shown = [...g.items.values()].filter((i) => i.known || (cur && cur.items.includes(i.key)));
  const byCat = (c: Cat) => shown.filter((i) => i.cat === c).sort((a, b) => nameOf(a.plugin).localeCompare(nameOf(b.plugin)));

  const create = () => {
    if (!creating) return;
    const name = creating.name.trim();
    if (!uniqueName(name)) {
      toast(t('Each control room needs its own name'), 'error');
      return;
    }
    const { items, seats } = creating;
    commit((rooms, gg) => {
      if (rooms.some((r) => r.name === name)) throw new Error(t('Each control room needs its own name'));
      const kept = items.filter((k) => gg.items.has(k));
      const o = rooms.find((r) => kept.some((k) => r.items.includes(k)));
      if (o) throw new Error(t('Already in {room}', { room: o.name }));
      return [...rooms, { name, items: kept, stations: seats.map((id) => ({ id, apps: ['*'] })) }];
    });
    setSelName(name);
    setCreating(null);
  };
  const pickItem = (k: string) =>
    setCreating((d) => {
      if (!d) return d;
      const linked = g.items.get(k)?.with ?? [];
      if (d.items.includes(k)) return { ...d, items: d.items.filter((x) => x !== k && !linked.includes(x)) };
      return { ...d, items: [...new Set([...d.items, k, ...linked.filter((x) => !owner(x))])] };
    });
  const pickSeat = (id: string) => setCreating((d) => d && { ...d, seats: d.seats.includes(id) ? d.seats.filter((x) => x !== id) : [...d.seats, id] });

  // Les postes : mis dans la régie ou retirés, leurs plugins, cet ordinateur déclaré.
  const allowed = (seat: Seat) => (seat.apps.includes('*') ? access : seat.apps);
  const addSeat = (name: string, id: string) =>
    commit(patch(name, (r) => ({ stations: r.stations.some((x) => x.id === id) ? r.stations : [...r.stations, { id, apps: ['*'] }] })));
  const removeSeat = async (name: string, x: Station) => {
    if (!(await confirmDialog({ title: t('Remove {name}?', { name: x.name }), confirm: t('Remove'), danger: true }))) return;
    commit(patch(name, (r) => ({ stations: r.stations.filter((y) => y.id !== x.id) })));
  };
  const flip = (name: string, id: string, app: string, on: boolean) =>
    commit(
      patch(name, (r) => ({
        stations: r.stations.map((x) => {
          if (x.id !== id) return x;
          const had = allowed(x).filter((a) => a !== app);
          const next = on ? [...had, app] : had;
          return { id, apps: access.every((a) => next.includes(a)) ? ['*'] : next };
        }),
      })),
    );
  const declareHere = async (room: string) => {
    const name = await promptDialog({ title: t('Declare this computer'), label: t('Name'), placeholder: t('Station 1'), confirm: t('Declare') });
    if (!name?.trim()) return;
    try {
      await api<Station>('POST', '/api/stations', { name: name.trim(), rooms: [{ name: room, apps: ['*'] }] });
    } catch (err) {
      toast(friendly(err), 'error');
    }
    if (!pending.current) await load();
  };
  const pickStation = (e: React.MouseEvent) => {
    if (!cur) return;
    const room = cur.name;
    const entries: MenuEntry[] = snap.stations.map((x) => {
      const inside = cur.stations.some((y) => y.id === x.id);
      return {
        label: x.name,
        icon: inside ? <Check size={14} /> : <span style={{ width: 14 }} />,
        side: x.id === snap.here ? t('This computer') : undefined,
        onClick: () => (inside ? void removeSeat(room, x) : addSeat(room, x.id)),
      };
    });
    if (!snap.here) {
      if (entries.length) entries.push('sep');
      entries.push({ label: t('Declare this computer…'), icon: <Plus size={14} />, onClick: () => void declareHere(room) });
    }
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu({ clientX: r.left, clientY: r.bottom + 4 }, entries);
  };
  const stationMenu = (e: React.MouseEvent, x: Station) => {
    e.preventDefault();
    if (!cur) return;
    const room = cur.name;
    const reload = () => (pending.current ? undefined : load());
    openContextMenu(e, [
      { label: t('Remove'), onClick: () => void removeSeat(room, x) },
      {
        label: t('Rename…'),
        onClick: async () => {
          const name = await promptDialog({ title: t('Rename'), label: t('Name'), value: x.name, confirm: t('Rename') });
          if (!name?.trim()) return;
          await api('PUT', `/api/stations/${x.id}`, { name: name.trim() }).catch((err) => toast(friendly(err), 'error'));
          await reload();
        },
      },
      'sep',
      {
        label: t('Delete the station'),
        danger: true,
        onClick: async () => {
          if (!(await confirmDialog({ title: t('Delete {name}?', { name: x.name }), confirm: t('Delete'), danger: true }))) return;
          await api('DELETE', `/api/stations/${x.id}`).catch((err) => toast(friendly(err), 'error'));
          await reload();
        },
      },
    ]);
  };

  const head = (
    <>
      <div className="core-apphead">
        <span className="core-app-icon big page">
          <Clapperboard size={26} />
        </span>
        <div>
          <h1>{t('Control rooms')}</h1>
        </div>
        <div className="st-spacer" />
        {cur && (
          <div className="core-rg-act">
            <input
              className="core-rg-rename"
              aria-label={t('Name')}
              value={draft ?? cur.name}
              onChange={(e) => setDraft(e.target.value)}
              onBlur={rename}
              onKeyDown={(e) => {
                if (e.key === 'Enter') e.currentTarget.blur();
                if (e.key === 'Escape') {
                  cancelRename.current = true;
                  setDraft(null);
                  e.currentTarget.blur();
                }
              }}
            />
            <button type="button" className="st-icon-btn" title={t('Delete')} aria-label={t('Delete')} onClick={() => void remove()}>
              <Trash2 size={15} />
            </button>
          </div>
        )}
      </div>
      <div className="core-ptabs" role="tablist" aria-label={t('Control rooms')}>
        {list.map((r) => (
          <button key={r.name} type="button" role="tab" aria-selected={r === cur} className={r === cur ? 'on' : ''} onClick={() => setSelName(r.name)}>
            {(r === cur && draft !== null ? draft : r.name) || '—'}
          </button>
        ))}
        <button
          type="button"
          className="core-rg-add"
          title={t('New control room')}
          aria-label={t('New control room')}
          onClick={() => setCreating({ name: nextName(), items: [], seats: [] })}
        >
          <Plus size={15} />
        </button>
      </div>
    </>
  );

  const modal = creating && (
    <Modal
      title={t('New control room')}
      icon={<Clapperboard size={16} />}
      onClose={() => setCreating(null)}
      onSubmit={create}
      footer={
        <>
          <button type="button" className="st-btn" onClick={() => setCreating(null)}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary">
            {t('Create')}
          </button>
        </>
      }
    >
      <div className="core-rg-form">
        <span>{t('Name')}</span>
        <input value={creating.name} onChange={(e) => setCreating({ ...creating, name: e.target.value })} />
        <div className="core-rg-sep" />
        {CATS.map((c) => {
          const free = byCat(c).filter((i) => i.known && !owner(i.key));
          if (!byCat(c).length) return null;
          return [
            <span key={`${c}-l`}>{t(CAT_TITLE[c])}</span>,
            <div key={c} className="core-rg-picks">
              {free.length ? (
                free.map((i) => {
                  const on = creating.items.includes(i.key);
                  return (
                    <button key={i.key} type="button" className={`core-rg-pick${on ? ' on' : ''}`} aria-pressed={on} onClick={() => pickItem(i.key)}>
                      {on && <Check size={13} />}
                      {i.name}
                      {tagIn(i) && <span className="core-rg-tag">{tagIn(i)}</span>}
                      {many && i.server && <span className="core-rg-tag">{serverName(i.server)}</span>}
                    </button>
                  );
                })
              ) : (
                <span className="core-rg-other">—</span>
              )}
            </div>,
          ];
        })}
        <div className="core-rg-sep" />
        <span>{t('Stations')}</span>
        <div className="core-rg-picks">
          {snap.stations.length ? (
            snap.stations.map((x) => {
              const on = creating.seats.includes(x.id);
              return (
                <button key={x.id} type="button" className={`core-rg-pick${on ? ' on' : ''}`} aria-pressed={on} onClick={() => pickSeat(x.id)}>
                  {on && <Check size={13} />}
                  {x.name}
                </button>
              );
            })
          ) : (
            <span className="core-rg-other">—</span>
          )}
        </div>
      </div>
    </Modal>
  );

  if (!cur)
    return (
      <>
        {head}
        <Empty text={t('No control room')} />
        {modal}
      </>
    );

  const room = cur.name;
  const resources = (
    <section className="st-card">
      <div className="core-rg-scroll">
        <table className="core-rg-table">
          <thead>
            <tr>
              <th>{t('Resource')}</th>
              <th>{t('Plugin')}</th>
              <th>{t('Control room')}</th>
              <th className="sw" />
            </tr>
          </thead>
          <tbody>
            {CATS.map((c) => {
              const rows = byCat(c);
              if (!rows.length) return null;
              return [
                <tr key={c} className="grp">
                  <td colSpan={4}>
                    {t(CAT_TITLE[c])}
                    <small>{rows.filter((i) => cur.items.includes(i.key)).length}</small>
                  </td>
                </tr>,
                ...rows.map((i) => {
                  const o = owner(i.key);
                  const taken = !!o && o !== cur;
                  const meta = metaOf(i.plugin);
                  return (
                    <tr key={i.key} className={taken ? 'taken' : undefined}>
                      <td>
                        <span className="core-rg-name">
                          {i.name}
                          {tagIn(i) && <span className="core-rg-tag">{tagIn(i)}</span>}
                          {many && i.server && <span className="core-rg-tag">{serverName(i.server)}</span>}
                        </span>
                      </td>
                      <td>
                        <span className="core-rg-plug">
                          <Logo icon={meta.icon} size={16} />
                          {meta.name}
                        </span>
                      </td>
                      <td>{taken && <span className="core-rg-other">{o.name}</span>}</td>
                      <td className="sw">
                        <Switch checked={o === cur} disabled={taken} title={i.name} onChange={(on) => setItem(room, i.key, on)} />
                      </td>
                    </tr>
                  );
                }),
              ];
            })}
            {!shown.length && (
              <tr>
                <td colSpan={4} className="core-rg-none">
                  —
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  );

  const seats = cur.stations.filter((x) => stationOf(x.id));
  const stations = (
    <section className="st-card">
      <div className="core-rg-scroll">
        <table className="core-rg-table">
          <thead>
            <tr>
              <th>{t('Station')}</th>
              {access.map((a) => (
                <th key={a} className="c">
                  <span className="core-rg-plug">
                    <Logo icon={metaOf(a).icon} size={16} />
                    {nameOf(a)}
                  </span>
                </th>
              ))}
              <th className="r" />
            </tr>
          </thead>
          <tbody>
            {seats.map((seat) => {
              const x = stationOf(seat.id)!;
              const live = x.lastSeen != null && Date.now() - x.lastSeen < 120000;
              const on = allowed(seat);
              return (
                <tr key={seat.id} onContextMenu={(e) => stationMenu(e, x)}>
                  <td>
                    <span className="core-rg-name">
                      <span className={`core-room-dot${live ? ' on' : ''}`} />
                      {x.name}
                      {x.id === snap.here && <span className="st-badge">{t('This computer')}</span>}
                    </span>
                  </td>
                  {access.map((a) => (
                    <td key={a} className="c">
                      <Switch checked={on.includes(a)} title={nameOf(a)} onChange={(v) => flip(room, seat.id, a, v)} />
                    </td>
                  ))}
                  <td className="r">
                    <button type="button" className="st-icon-btn ghost small" title={t('More')} aria-label={t('More')} onClick={(e) => stationMenu(e, x)}>
                      <Ellipsis size={14} />
                    </button>
                  </td>
                </tr>
              );
            })}
            {!seats.length && (
              <tr>
                <td colSpan={access.length + 2} className="core-rg-none">
                  —
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      <div className="core-rg-foot">
        <button type="button" className="st-btn small ghost" onClick={pickStation}>
          <Plus size={13} /> {t('Add')}
        </button>
      </div>
    </section>
  );

  return (
    <>
      {head}
      {tab === 'res' ? resources : stations}
      <nav className="core-bottom-tabs" aria-label={t('Control room')}>
        <button type="button" className={tab === 'res' ? 'on' : undefined} aria-pressed={tab === 'res'} onClick={() => setTab('res')}>
          {t('Resources')}
          <small>{cur.items.filter((k) => g.items.has(k)).length}</small>
        </button>
        <button type="button" className={tab === 'seats' ? 'on' : undefined} aria-pressed={tab === 'seats'} onClick={() => setTab('seats')}>
          {t('Stations')}
          <small>{seats.length}</small>
        </button>
      </nav>
      {modal}
    </>
  );
}
