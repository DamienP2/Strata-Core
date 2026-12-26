// Exploitation › Postes, sans React (testé par `npm test`) : les flux de chaque plugin d'après le
// graphe du Routage, le document de la page (les régies, les postes, leurs accès) et ce qu'on envoie.
//
// Un accès est une liste de flux (l'autre bout de chaque lien du Routage) ; `*` : tous, les prochains
// aussi. Le document de la page les déplie, chacun avec son nom, pour les suivre un par un ; ce qui
// n'a pas changé repart comme il était, et tout coché redevient `*`.
import type { Graph } from '../routing/model';

/** Tous les plugins, tous les flux ; aussi l'id des « Autres ordinateurs ». */
export const ALL = '*';
export type Access = Record<string, string[]>;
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

/** Ce flux se choisit (le plugin suit ce choix) ; sinon il vient avec l'accès au plugin. */
export const canPick = (app: AppLite, f: Flow) => !!app.stations?.includes(f.side);

/** Les flux d'un plugin, sans doublon, avec leur nom. */
const named = (flows: Flow[]): Named[] => [...new Map(flows.map((f) => [f.key, { id: f.key, name: f.name }])).values()];

/** L'accès entier à un plugin. */
export const whole = (app: AppLite, flows: Flow[]): AppDoc => ({ id: app.id, name: app.name, flows: named(flows) });

const listOf = (a: Access, app: string): string[] | undefined => a[app] ?? a[ALL];

function unfold(a: Access, apps: AppLite[], flows: Flows): AppDoc[] {
  return shown(apps).flatMap((app) => {
    const l = listOf(a, app.id);
    if (!l) return [];
    const mine = flows[app.id].filter((f) => l.includes(ALL) || !canPick(app, f) || l.includes(f.key));
    return [whole(app, mine)];
  });
}

export function docOf(s: StationsState, apps: AppLite[], flows: Flows, others: string): StationsDoc {
  return {
    rooms: s.rooms.map((r) => ({ id: r, name: r })),
    stations: [
      ...s.stations.map((x) => ({ id: x.id, name: x.name, room: s.rooms.includes(x.room) ? x.room : '', access: unfold(x.access, apps, flows) })),
      { id: ALL, name: others, room: '', access: unfold(s.others, apps, flows) },
    ],
  };
}

const ids = (l: Named[]) => l.map((x) => x.id);
const sameSet = (a: string[], b: string[]) => a.length === b.length && a.every((x) => b.includes(x));

/** L'accès à écrire : ce qui n'a pas changé (`was`, lu comme `raw`) reste tel quel, comme l'accès aux
 *  plugins arrêtés, absents de la page ; plus aucun accès : aucun, eux compris. */
export function fold(now: AppDoc[], was: AppDoc[], raw: Access, apps: AppLite[], flows: Flows): Access {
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
    const mine = ids(a.flows);
    if (before && kept && sameSet(ids(before.flows), mine)) out[a.id] = kept;
    else out[a.id] = named(flows[a.id]).every((f) => mine.includes(f.id)) ? [ALL] : mine;
  }
  return apps.length && apps.every((a) => out[a.id]?.includes(ALL)) ? { [ALL]: [ALL] } : out;
}

export interface SaveBody {
  rooms: string[];
  stations: { id: string; name: string; room: string; access: Access }[];
  remove: string[];
  others?: Access;
}

/** Ce qu'envoie « Enregistrer » : les postes changés seulement. `null` : deux régies du même nom. */
export function bodyOf(next: StationsDoc, base: StationsDoc, s: StationsState, apps: AppLite[], flows: Flows): SaveBody | null {
  const rooms = next.rooms.map((r) => r.name.trim());
  if (rooms.some((n) => !n) || new Set(rooms).size !== rooms.length) return null;
  const roomName = (id: string) => next.rooms.find((r) => r.id === id)?.name.trim() ?? '';
  const body: SaveBody = { rooms, stations: [], remove: base.stations.filter((x) => !next.stations.some((y) => y.id === x.id)).map((x) => x.id) };
  for (const x of next.stations) {
    const was = base.stations.find((y) => y.id === x.id);
    if (!was) continue;
    const raw = x.id === ALL ? s.others : (s.stations.find((y) => y.id === x.id)?.access ?? {});
    const access = fold(x.access, was.access, raw, apps, flows);
    if (x.id === ALL) {
      if (!sameAccess(access, raw)) body.others = access;
    } else {
      const room = roomName(x.room);
      if (x.name !== was.name || room !== was.room || !sameAccess(access, raw)) body.stations.push({ id: x.id, name: x.name, room, access });
    }
  }
  return body;
}

const sameAccess = (a: Access, b: Access) => sameSet(Object.keys(a), Object.keys(b)) && Object.keys(a).every((k) => sameSet(a[k], b[k]));

// ---------- Les gestes ----------

const appOf = (s: StationDoc, app: string) => s.access.find((a) => a.id === app);
export const hasApp = (s: StationDoc, app: string) => !!appOf(s, app);
export const hasFlow = (s: StationDoc, app: string, key: string) => !!appOf(s, app)?.flows.some((f) => f.id === key);

/** Donne l'accès entier à un plugin, ou le retire. */
export function setApp(s: StationDoc, app: AppLite, flows: Flow[], on: boolean) {
  s.access = s.access.filter((a) => a.id !== app.id);
  if (on) s.access.push(whole(app, flows));
}

/** Donne ou retire un flux ; d'un plugin sans accès : le plugin, avec ce seul flux à choisir. */
export function setFlow(s: StationDoc, app: AppLite, flows: Flow[], f: Flow, on: boolean) {
  if (!canPick(app, f)) {
    if (!hasApp(s, app.id)) setApp(s, app, flows, true);
    return;
  }
  let a = appOf(s, app.id);
  if (!a) s.access.push((a = whole(app, flows.filter((x) => !canPick(app, x)))));
  a.flows = named(flows).filter((x) => (x.id === f.key ? on : a.flows.some((y) => y.id === x.id)));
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
