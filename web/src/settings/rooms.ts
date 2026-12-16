// Production › Régies, sans React : ce que la page lit du serveur, comment elle le range (une régie,
// ses canaux et ses postes) et comment elle l'écrit. Le Core ne garde que les postes : chaque plugin
// décrit ses choix par régie dans un champ `sets` d'une section `place: "newsroom/rooms"`
// (docs/APPLIS.md) ; on les réunit par nom de régie et on renvoie à chacun sa part
// (PUT /api/apps/<id>/settings), toutes les régies dans chacun.
//
// Sur un maître, les plugins des membres joignables en apportent aussi (GET /api/cluster/rooms) :
// leurs éléments ont une clé préfixée par le serveur (ceux de ce serveur : sans préfixe), et leur
// part s'enregistre chez eux (PUT /api/cluster/members/<id>/apps/<plugin>/settings). Les postes
// restent ceux de ce serveur.
//
// Les changements attendent l'« Enregistrer » du Core (le réglage `rooms`, changes/kinds.ts) : le
// document est `RoomsDoc`, lu ici pour la page comme pour l'enregistrement (`readRooms`).
import { t } from '@strata/ui';
import { api } from '../api';
import { plainName } from '../icons';
import type { SettingField, SettingsDoc } from './AppSettings';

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
export interface Source {
  server: string;
  name: string;
  mos: MosApp[];
  docs: Record<string, SettingsDoc>;
}

interface ClusterRooms {
  name: string;
  servers: { server: { id: string; name: string }; mos: MosState; docs: Record<string, SettingsDoc>; apps?: { id: string; name: string; icon: string }[] }[];
}

export type Cat = 'play' | 'rec' | 'gfx' | 'str' | 'out';

/** Un choix d'un plugin : `app` (sur `server`) règle le champ `field`, qui coche `value`. */
export interface Item {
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
  /** Le plugin dont c'est la voie (sa bande). */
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

export interface Station {
  id: string;
  name: string;
  rooms: { name: string; apps: string[] }[];
  lastSeen: number | null;
}

/** Un plugin installé sur ce serveur : les colonnes des postes. */
export interface AppLite {
  id: string;
  name: string;
  icon: string;
  active?: boolean;
  run?: { managed: boolean; answers: boolean; state: string };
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
export const tagOf = (s: string) => TAGS[s] ?? (s.length <= 4 ? s : s.slice(0, 3).toUpperCase());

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
export function gather(sources: Source[], stations: Station[], held: Held[] = []) {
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

export type Gathered = ReturnType<typeof gather>;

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

/** Ce que la page lit du serveur. */
export interface Snap {
  held: Held[];
  mos: MosApp[];
  docs: Record<string, SettingsDoc>;
  cluster: ClusterRooms;
  stations: Station[];
  here: string | null;
  apps: AppLite[];
}

/** L'état du serveur : ses plugins MOS, leurs réglages, ceux des membres, les postes, les plugins. */
export async function readAll(): Promise<Snap> {
  const [mos, sts, cluster, dests, apps] = await Promise.all([
    api<MosState>('GET', '/api/mos'),
    api<{ stations: Station[]; here: string | null }>('GET', '/api/stations'),
    api<ClusterRooms>('GET', '/api/cluster/rooms').catch(() => ({ name: '', servers: [] })),
    api<{ destinations: Held[] }>('GET', '/api/destinations').catch(() => ({ destinations: [] })),
    api<{ apps: AppLite[] }>('GET', '/api/apps').catch(() => ({ apps: [] })),
  ]);
  const docs = await Promise.all((mos.settingsOf ?? []).map(async (id) => [id, await api<SettingsDoc>('GET', `/api/apps/${id}/settings`).catch(() => null)] as const));
  return {
    held: dests.destinations.filter((d) => d.plugin && d.channel).map(({ id, plugin, channel }) => ({ id, plugin, channel })),
    mos: mos.apps,
    docs: Object.fromEntries(docs.filter((x): x is readonly [string, SettingsDoc] => !!x[1])),
    cluster,
    stations: sts.stations,
    here: sts.here,
    apps: apps.apps,
  };
}

export const sourcesOf = (s: Snap): Source[] => [
  { server: '', name: s.cluster.name, mos: s.mos, docs: s.docs },
  ...s.cluster.servers.map((x) => ({ server: x.server.id, name: x.server.name, mos: x.mos?.apps ?? [], docs: x.docs ?? {} })),
];

/** Les plugins auxquels un poste peut avoir accès : ceux de ce serveur, par nom. */
export const accessOf = (s: Snap) => [...s.apps].sort((a, b) => plainName(a.name).localeCompare(plainName(b.name)));

// ---------- Le document des changements en attente ----------

/** Un objet nommé (pour le récapitulatif). */
export interface Named {
  id: string;
  name: string;
}
export interface RoomDoc {
  /** Le nom de la régie sur le serveur (une régie créée ici : `new-…`). */
  id: string;
  name: string;
  /** Ses canaux (clé, « Plugin · canal »). */
  items: Named[];
  /** Ses postes et les plugins auxquels ils y ont accès (`*` déplié). */
  stations: (Named & { apps: Named[] })[];
}
export interface RoomsDoc {
  rooms: RoomDoc[];
}

/** Ce que l'enregistrement doit savoir en plus du document. */
export interface RoomsCtx {
  g: Gathered;
  stations: Station[];
  access: string[];
}

/** « Graphics · PGM A » (« · Strata 02 » pour un autre serveur). */
export function itemLabel(s: Snap, i: Item): string {
  const src = sourcesOf(s);
  const app = s.apps.find((a) => a.id === i.plugin) ?? src.flatMap((x) => x.mos).find((a) => a.id === i.plugin) ?? s.cluster.servers.flatMap((x) => x.apps ?? []).find((a) => a.id === i.plugin);
  const server = i.server ? src.find((x) => x.server === i.server)?.name ?? i.server : '';
  return [app ? plainName(app.name) : i.plugin, i.name, server].filter(Boolean).join(' · ');
}

/** Le document des régies lues. */
export function docOf(s: Snap): { doc: RoomsDoc; ctx: RoomsCtx } {
  const g = gather(sourcesOf(s), s.stations, s.held);
  const access = accessOf(s);
  const app = (id: string): Named => ({ id, name: plainName(access.find((a) => a.id === id)?.name ?? id) });
  const doc: RoomsDoc = {
    rooms: g.rooms.map((r) => ({
      id: r.name,
      name: r.name,
      items: r.items.map((k) => ({ id: k, name: itemLabel(s, g.items.get(k)!) })),
      stations: r.stations.map((x) => ({
        id: x.id,
        name: s.stations.find((y) => y.id === x.id)?.name ?? x.id,
        apps: (x.apps.includes('*') ? access.map((a) => a.id) : x.apps).map(app),
      })),
    })),
  };
  return { doc, ctx: { g, stations: s.stations, access: access.map((a) => a.id) } };
}

/** Relit les régies (la base des changements et des conflits). */
export async function readRooms(): Promise<{ doc: RoomsDoc; ctx: RoomsCtx }> {
  return docOf(await readAll());
}

/** Écrit les régies du document : la part de chaque plugin chez lui, puis les postes. Un poste
 * qui a accès à tous les plugins de ce serveur : `*` (et à ceux qui viendront). */
export async function writeRooms(doc: RoomsDoc, ctx: RoomsCtx) {
  const { g, stations, access } = ctx;
  const next: Room[] = doc.rooms.map((r) => ({
    name: r.name.trim(),
    items: r.items.map((i) => i.id).filter((k) => g.items.has(k)),
    stations: r.stations.map((x) => {
      const ids = x.apps.map((a) => a.id);
      // Pas changé : écrit comme il était.
      const was = g.rooms.find((y) => y.name === r.id)?.stations.find((y) => y.id === x.id)?.apps;
      const wasIds = was && (was.includes('*') ? access : was);
      if (was && wasIds && wasIds.length === ids.length && ids.every((a) => wasIds.includes(a))) return { id: x.id, apps: was };
      return { id: x.id, apps: access.length && access.every((a) => ids.includes(a)) ? ['*'] : ids };
    }),
  }));
  const names = next.map((r) => r.name);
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
    const want = next.flatMap((r) => r.stations.filter((y) => y.id === x.id).map((y) => ({ name: r.name, apps: y.apps })));
    if (JSON.stringify(want) !== JSON.stringify(x.rooms)) await api('PUT', `/api/stations/${x.id}`, { rooms: want });
  }
}
