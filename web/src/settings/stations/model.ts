// Exploitation › Postes, sans React (testé par `npm test`) : les flux de chaque plugin d'après le
// graphe du Routage, le document de la page (les régies, les postes, leurs accès) et ce qu'on envoie.
//
// Un accès est une liste de flux (l'autre bout de chaque lien du Routage) ; `*` : tous, les prochains
// aussi. Le document de la page les déplie, chacun avec son nom, pour les suivre un par un ; ce qui
// n'a pas changé repart comme il était, et tout coché redevient `*`.
//
// Un plugin qui touche une antenne (`prep`) a deux droits par canal, relié ou non : le préparer, et y
// passer à l'antenne. Tant qu'ils ne sont pas réglés : tout se prépare, l'antenne suit les flux.
import type { Graph } from '../routing/model';

/** Tous les plugins, tous les flux ; aussi l'id des « Autres ordinateurs ». */
export const ALL = '*';
export interface Levels {
  flows: string[];
  /** Les canaux (`i:<entrée>`, `o:<canal>`). */
  prep: string[];
  air: string[];
}
type Grant = string[] | Levels;
export type Access = Record<string, Grant>;
type Side = 'inputs' | 'outputs';

/** Ce que rend `GET /api/stations`. */
export interface StationsState {
  rooms: string[];
  stations: { id: string; name: string; room: string; access: Access; lastSeen: number | null }[];
  others: Access;
  here: string | null;
}

/** Un plugin installé ; `stations` : ce qu'il ne laisse commander qu'aux postes qui y ont droit. */
export interface AppLite {
  id: string;
  name: string;
  icon: string;
  active?: boolean;
  stations?: Side[];
  /** Parmi eux, ceux où préparer et passer à l'antenne sont deux droits. */
  prep?: Side[];
}

/** Les plugins de la page : ceux activés dans la Bibliothèque. */
export const shown = (apps: AppLite[]) => apps.filter((a) => a.active !== false);

/** Un flux d'un plugin dans le Routage : son autre bout (`key`), le port du plugin. */
export interface Flow {
  key: string;
  side: Side;
  port: string;
  portName: string;
  name: string;
  /** Le type d'une source ou d'une destination ; absent : un autre plugin. */
  kind?: string;
  plugin?: string;
}

export interface Named {
  id: string;
  name: string;
}
export interface AppDoc extends Named {
  flows: Named[];
  prep: Named[];
  air: Named[];
}
/** Ce qu'un poste peut sur un canal. */
export interface Level {
  p: boolean;
  a: boolean;
}
/** Une entrée ou un canal d'un plugin, relié ou non ; `levels` : il a les deux droits. */
export interface Port {
  key: string;
  side: Side;
  name: string;
  levels: boolean;
  flows: Flow[];
}
export interface StationDoc extends Named {
  /** L'id de sa régie ('' : aucune). */
  room: string;
  access: AppDoc[];
}
export interface StationsDoc {
  /** L'id d'une régie : son nom sur le serveur (ou à sa création). */
  rooms: Named[];
  /** Les postes, puis les autres ordinateurs (`*`). */
  stations: StationDoc[];
}

/** Les flux de ce plugin : ses entrées reliées, puis ses canaux reliés, dans l'ordre de ses ports. */
export function flowsOf(g: Graph, app: string, names: Record<string, string> = {}): Flow[] {
  const nodes = new Map(g.nodes.map((n) => [n.id, n]));
  const node = nodes.get(`p:${app}`);
  if (node?.type !== 'plugin') return [];
  const far = (key: string): Pick<Flow, 'name' | 'kind' | 'plugin'> | null => {
    const n = nodes.get(key);
    if (n && n.type !== 'plugin') return { name: n.label, kind: n.kind };
    for (const p of g.nodes) {
      if (p.type !== 'plugin') continue;
      const x = [...p.inputs, ...p.outputs].find((y) => y.port === key);
      if (x) return { name: `${names[p.plugin] ?? p.label} · ${x.name}`, plugin: p.plugin };
    }
    return null;
  };
  const out: Flow[] = [];
  const add = (side: Side, port: { port: string; name: string }, key: string) => {
    const f = far(key);
    if (f) out.push({ key, side, port: port.port, portName: port.name, ...f });
  };
  const links = g.links.filter((l) => l.kind !== 'reader');
  for (const i of node.inputs) for (const l of links) if (l.to === i.port) add('inputs', i, l.from);
  for (const o of node.outputs) if (o.kind === 'channel') for (const l of links) if (l.from === o.port) add('outputs', o, l.to);
  return out;
}

/** Les flux de chaque plugin. */
export type Flows = Record<string, Flow[]>;
export const allFlows = (g: Graph, apps: AppLite[]): Flows => {
  const names = Object.fromEntries(apps.map((a) => [a.id, a.name]));
  return Object.fromEntries(apps.map((a) => [a.id, flowsOf(g, a.id, names)]));
};

const split = (app: AppLite, side: Side) => !!app.prep?.includes(side);

/** Les entrées puis les canaux de chaque plugin, dans l'ordre de ses ports. */
export type Ports = Record<string, Port[]>;
export function allPorts(g: Graph, apps: AppLite[], flows: Flows): Ports {
  const of = (app: AppLite): Port[] => {
    const n = g.nodes.find((x) => x.id === `p:${app.id}`);
    if (n?.type !== 'plugin') return [];
    const mk = (side: Side) => (p: { port: string; id: string; name: string }): Port => ({
      key: `${side === 'inputs' ? 'i' : 'o'}:${p.id}`,
      side,
      name: p.name,
      levels: split(app, side),
      flows: flows[app.id].filter((f) => f.port === p.port),
    });
    return [...n.inputs.map(mk('inputs')), ...n.outputs.filter((o) => o.kind === 'channel').map(mk('outputs'))];
  };
  return Object.fromEntries(apps.map((a) => [a.id, of(a)]));
}

/** Ce flux se choisit seul (le plugin suit ce choix) ; sinon il vient avec l'accès au plugin, ou avec
 *  les droits de son canal. */
export const canPick = (app: AppLite, f: Flow) => !!app.stations?.includes(f.side) && !split(app, f.side);

/** Les flux d'un plugin, sans doublon, avec leur nom. */
const named = (flows: Flow[]): Named[] => [...new Map(flows.map((f) => [f.key, { id: f.key, name: f.name }])).values()];

/** Les flux d'un plugin hors des canaux à deux droits. */
const free = (app: AppLite, flows: Flow[]) => flows.filter((f) => !split(app, f.side));
/** Les canaux à deux droits d'un plugin, avec leur nom. */
const channels = (ports: Port[]): Named[] => ports.filter((p) => p.levels).map((p) => ({ id: p.key, name: p.name }));

/** L'accès à un plugin : tous ces flux, tout se prépare, rien à l'antenne. */
export const whole = (app: AppLite, flows: Flow[], ports: Port[]): AppDoc => ({ id: app.id, name: app.name, flows: named(free(app, flows)), prep: channels(ports), air: [] });

const listOf = (a: Access, app: string): Grant | undefined => a[app] ?? a[ALL];
const flowsIn = (g: Grant) => (Array.isArray(g) ? g : g.flows);

function unfold(a: Access, apps: AppLite[], flows: Flows, ports: Ports): AppDoc[] {
  return shown(apps).flatMap((app) => {
    const g = listOf(a, app.id);
    if (!g) return [];
    const l = flowsIn(g);
    const mine = flows[app.id].filter((f) => l.includes(ALL) || !canPick(app, f) || l.includes(f.key));
    const doc = whole(app, mine, ports[app.id]);
    const on = (list: string[]) => channels(ports[app.id]).filter((c) => list.includes(ALL) || list.includes(c.id));
    if (!Array.isArray(g)) return [{ ...doc, prep: on(g.prep), air: on(g.air) }];
    const reached = ports[app.id].filter((p) => !p.flows.length || p.flows.some((f) => l.includes(f.key))).map((p) => p.key);
    return [{ ...doc, air: on(l.includes(ALL) ? [ALL] : reached) }];
  });
}

export function docOf(s: StationsState, apps: AppLite[], flows: Flows, ports: Ports, others: string): StationsDoc {
  return {
    rooms: s.rooms.map((r) => ({ id: r, name: r })),
    stations: [
      ...s.stations.map((x) => ({ id: x.id, name: x.name, room: s.rooms.includes(x.room) ? x.room : '', access: unfold(x.access, apps, flows, ports) })),
      { id: ALL, name: others, room: '', access: unfold(s.others, apps, flows, ports) },
    ],
  };
}

const ids = (l: Named[]) => l.map((x) => x.id);
const sameSet = (a: string[], b: string[]) => a.length === b.length && a.every((x) => b.includes(x));

/** L'accès à écrire : ce qui n'a pas changé (`was`, lu comme `raw`) reste tel quel, comme l'accès aux
 *  plugins arrêtés, absents de la page ; plus aucun accès : aucun, eux compris. */
export function fold(now: AppDoc[], was: AppDoc[], raw: Access, apps: AppLite[], flows: Flows, ports: Ports): Access {
  const out: Access = {};
  if (!now.length && was.length) return out;
  for (const a of apps) {
    const kept = a.active === false && listOf(raw, a.id);
    if (kept) out[a.id] = kept;
  }
  for (const a of now) {
    const app = apps.find((x) => x.id === a.id);
    if (!app) continue;
    const before = was.find((x) => x.id === a.id);
    const kept = listOf(raw, a.id);
    const still = (k: 'flows' | 'prep' | 'air') => !!before && !!kept && sameSet(ids(before[k]), ids(a[k]));
    if (kept && still('flows') && still('prep') && still('air')) {
      out[a.id] = kept;
      continue;
    }
    const all = (l: Named[], of: Named[]) => (of.every((x) => ids(l).includes(x.id)) ? [ALL] : ids(l));
    const f = still('flows') ? flowsIn(kept!) : all(a.flows, named(free(app, flows[a.id])));
    if (!app.prep?.length) {
      out[a.id] = f;
      continue;
    }
    // L'antenne se donne canal par canal : un canal à venir ne l'a que si tout était déjà permis.
    const levels = kept && !Array.isArray(kept) ? kept : null;
    const air = still('air') && (levels ? levels.air.includes(ALL) : flowsIn(kept!).includes(ALL)) ? [ALL] : ids(a.air);
    out[a.id] = { flows: f, prep: still('prep') && levels ? levels.prep : all(a.prep, channels(ports[a.id])), air };
  }
  const full = (g?: Grant) => Array.isArray(g) && g.includes(ALL);
  return apps.length && apps.every((a) => full(out[a.id])) ? { [ALL]: [ALL] } : out;
}

export interface SaveBody {
  rooms: string[];
  stations: { id: string; name: string; room: string; access: Access }[];
  remove: string[];
  others?: Access;
}

/** Ce qu'envoie « Enregistrer » : les postes changés seulement. `null` : deux régies du même nom. */
export function bodyOf(next: StationsDoc, base: StationsDoc, s: StationsState, apps: AppLite[], flows: Flows, ports: Ports): SaveBody | null {
  const rooms = next.rooms.map((r) => r.name.trim());
  if (rooms.some((n) => !n) || new Set(rooms).size !== rooms.length) return null;
  const roomName = (id: string) => next.rooms.find((r) => r.id === id)?.name.trim() ?? '';
  const body: SaveBody = { rooms, stations: [], remove: base.stations.filter((x) => !next.stations.some((y) => y.id === x.id)).map((x) => x.id) };
  for (const x of next.stations) {
    const was = base.stations.find((y) => y.id === x.id);
    if (!was) continue;
    const raw = x.id === ALL ? s.others : (s.stations.find((y) => y.id === x.id)?.access ?? {});
    const access = fold(x.access, was.access, raw, apps, flows, ports);
    if (x.id === ALL) {
      if (!sameAccess(access, raw)) body.others = access;
    } else {
      const room = roomName(x.room);
      if (x.name !== was.name || room !== was.room || !sameAccess(access, raw)) body.stations.push({ id: x.id, name: x.name, room, access });
    }
  }
  return body;
}

const sameGrant = (a: Grant, b: Grant) =>
  Array.isArray(a) || Array.isArray(b) ? Array.isArray(a) && Array.isArray(b) && sameSet(a, b) : sameSet(a.flows, b.flows) && sameSet(a.prep, b.prep) && sameSet(a.air, b.air);
const sameAccess = (a: Access, b: Access) => sameSet(Object.keys(a), Object.keys(b)) && Object.keys(a).every((k) => sameGrant(a[k], b[k]));

// ---------- Les gestes ----------

const appOf = (s: StationDoc, app: string) => s.access.find((a) => a.id === app);
export const hasApp = (s: StationDoc, app: string) => !!appOf(s, app);
export const hasFlow = (s: StationDoc, app: string, key: string) => !!appOf(s, app)?.flows.some((f) => f.id === key);

/** Donne l'accès à un plugin (tout se prépare, rien à l'antenne), ou le retire. */
export function setApp(s: StationDoc, app: AppLite, flows: Flow[], ports: Port[], on: boolean) {
  s.access = s.access.filter((a) => a.id !== app.id);
  if (on) s.access.push(whole(app, flows, ports));
}

/** Les droits d'un poste sur un canal. */
export function levelOf(s: StationDoc, app: string, port: Port): Level {
  const a = appOf(s, app);
  const on = (l?: Named[]) => !!l?.some((x) => x.id === port.key);
  return { p: on(a?.prep), a: on(a?.air) };
}

/** Change les droits d'un poste sur un canal ; d'un plugin sans accès : le plugin, avec ce seul canal. */
export function setLevel(s: StationDoc, app: AppLite, flows: Flow[], ports: Port[], port: Port, l: Level) {
  let a = appOf(s, app.id);
  if (!a) s.access.push((a = { ...whole(app, flows, ports), prep: [] }));
  const put = (list: Named[], on: boolean) => channels(ports).filter((x) => (x.id === port.key ? on : list.some((y) => y.id === x.id)));
  a.prep = put(a.prep, l.p);
  a.air = put(a.air, l.a);
}

/** Donne ou retire un flux ; d'un plugin sans accès : le plugin, avec ce seul flux à choisir. */
export function setFlow(s: StationDoc, app: AppLite, flows: Flow[], ports: Port[], f: Flow, on: boolean) {
  if (!canPick(app, f)) {
    if (!hasApp(s, app.id)) setApp(s, app, flows, ports, true);
    return;
  }
  let a = appOf(s, app.id);
  if (!a) s.access.push((a = whole(app, flows.filter((x) => !canPick(app, x)), ports)));
  a.flows = named(free(app, flows)).filter((x) => (x.id === f.key ? on : a.flows.some((y) => y.id === x.id)));
}

/** Un nom de régie libre (`except` : celle qu'on renomme). */
export function freeRoom(d: StationsDoc, name: string, except?: string): boolean {
  const n = name.trim();
  return !!n && !d.rooms.some((r) => r.id !== except && r.name.trim() === n);
}

/** L'id d'une régie créée ici : son nom, sauf s'il sert déjà d'id (une régie renommée). */
export function roomId(d: StationsDoc, name: string): string {
  let id = name;
  while (d.rooms.some((r) => r.id === id)) id += ' ·';
  return id;
}

/** Les régies d'un champ `sets` d'un plugin après la page : renommées, ajoutées, retirées. */
export function setsAfter(value: { name: string; items?: string[] }[], next: StationsDoc) {
  return next.rooms.map((r) => ({ name: r.name.trim(), items: value.find((x) => x.name === r.id)?.items ?? value.find((x) => x.name === r.name.trim())?.items ?? [] }));
}
