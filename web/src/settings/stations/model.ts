// Exploitation › Postes, sans React (testé par `npm test`) : les canaux d'antenne de chaque plugin
// d'après le graphe du Routage, le document de la page (les régies, les postes, leurs canaux) et ce
// qu'on envoie.
//
// Un poste ne règle que l'antenne, canal par canal, relié ou non : tout se prépare de partout, selon les
// droits de la personne, et un administrateur passe à l'antenne de partout. Seuls les plugins qui
// touchent une antenne (`prep` de leur fiche) sont donc sur la page.
import type { Graph, PluginNode } from '../routing/model';

/** Tous les plugins, tous les canaux. */
export const ALL = '*';
/** Les canaux (`i:<entrée>`, `o:<canal>`) ; une liste : des flux du Routage, d'avant, dont les canaux ont l'antenne. */
type Grant = string[] | { air: string[] };
export type Access = Record<string, Grant>;
type Side = 'inputs' | 'outputs';

/** Ce que rend `GET /api/stations`. */
export interface StationsState {
  rooms: string[];
  /** Les régies qui sont des studios : leur nom se règle dans le plugin Studio. */
  studios?: string[];
  stations: { id: string; name: string; room: string; access: Access; lastSeen: number | null }[];
  here: string | null;
}

/** Un plugin installé ; `prep` : ses côtés qui touchent une antenne. */
export interface AppLite {
  id: string;
  name: string;
  icon: string;
  active?: boolean;
  prep?: Side[];
}

/** Les plugins de la page : ceux activés dans la Bibliothèque qui touchent une antenne. */
export const shown = (apps: AppLite[]) => apps.filter((a) => a.active !== false && !!a.prep?.length);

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
/** Un plugin d'un poste : ses canaux à l'antenne. */
export interface AppDoc extends Named {
  air: Named[];
}
/** Un canal d'antenne d'un plugin (une entrée ou un canal), relié ou non. */
export interface Port {
  key: string;
  side: Side;
  name: string;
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
  stations: StationDoc[];
}

/** Les ports d'un plugin, toutes ses cartes réunies : en blocs (des studios), chacun dit le sien. */
function nodeOf(g: Graph, app: string): Pick<PluginNode, 'inputs' | 'outputs'> | null {
  const l = g.nodes.filter((n): n is PluginNode => n.type === 'plugin' && n.plugin === app);
  if (!l.length) return null;
  const named = <P extends { name: string }>(p: P, n: PluginNode): P => (l.length > 1 ? { ...p, name: `${n.label} · ${p.name}` } : p);
  return { inputs: l.flatMap((n) => n.inputs.filter((i) => !i.add || !n.block).map((i) => named(i, n))), outputs: l.flatMap((n) => n.outputs.map((o) => named(o, n))) };
}

/** Les flux de ce plugin : ses entrées reliées, puis ses canaux reliés, dans l'ordre de ses ports. */
export function flowsOf(g: Graph, app: string, names: Record<string, string> = {}): Flow[] {
  const nodes = new Map(g.nodes.map((n) => [n.id, n]));
  const node = nodeOf(g, app);
  if (!node) return [];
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

/** Les canaux d'antenne de chaque plugin : ses entrées, puis ses canaux, dans l'ordre de ses ports. */
export type Ports = Record<string, Port[]>;
export function allPorts(g: Graph, apps: AppLite[], flows: Flows): Ports {
  const of = (app: AppLite): Port[] => {
    const n = nodeOf(g, app.id);
    if (!n) return [];
    const mk = (side: Side) => (p: { port: string; id: string; name: string }): Port => ({
      key: `${side === 'inputs' ? 'i' : 'o'}:${p.id}`,
      side,
      name: p.name,
      flows: flows[app.id].filter((f) => f.port === p.port),
    });
    const on = (side: Side) => !!app.prep?.includes(side);
    return [...(on('inputs') ? n.inputs.map(mk('inputs')) : []), ...(on('outputs') ? n.outputs.filter((o) => o.kind === 'channel').map(mk('outputs')) : [])];
  };
  return Object.fromEntries(apps.map((a) => [a.id, of(a)]));
}

const listOf = (a: Access, app: string): Grant | undefined => a[app] ?? a[ALL];

/** Les canaux où cet accès passe à l'antenne. */
function onAir(g: Grant | undefined, ports: Port[]): Named[] {
  if (!g) return [];
  const l = Array.isArray(g) ? g : g.air;
  const on = (p: Port) => l.includes(ALL) || (Array.isArray(g) ? !p.flows.length || p.flows.some((f) => l.includes(f.key)) : l.includes(p.key));
  return ports.filter(on).map((p) => ({ id: p.key, name: p.name }));
}

export function docOf(s: StationsState, apps: AppLite[], ports: Ports): StationsDoc {
  return {
    rooms: s.rooms.map((r) => ({ id: r, name: r })),
    stations: s.stations.map((x) => ({
      id: x.id,
      name: x.name,
      room: s.rooms.includes(x.room) ? x.room : '',
      access: shown(apps).map((a) => ({ id: a.id, name: a.name, air: onAir(listOf(x.access, a.id), ports[a.id]) })),
    })),
  };
}

const ids = (l: Named[]) => l.map((x) => x.id);
const sameSet = (a: string[], b: string[]) => a.length === b.length && a.every((x) => b.includes(x));

/** L'accès à écrire : un plugin dont rien n'a changé (`was`, lu comme `raw`) reste tel quel, comme ceux
 *  absents de la page. Un canal à venir n'a l'antenne que si tout était déjà permis. */
export function fold(now: AppDoc[], was: AppDoc[], raw: Access, apps: AppLite[]): Access {
  const next = (id: string) => {
    const [a, b] = [now, was].map((l) => ids(l.find((x) => x.id === id)?.air ?? []));
    return sameSet(a, b) ? listOf(raw, id) : { air: a };
  };
  if (apps.every((a) => next(a.id) === listOf(raw, a.id))) return raw;
  const out: Access = {};
  for (const a of apps) {
    const g = next(a.id);
    if (g) out[a.id] = g;
  }
  return out;
}

export interface SaveBody {
  rooms: string[];
  stations: { id: string; name: string; room: string; access: Access }[];
  remove: string[];
}

/** Ce qu'envoie « Enregistrer » : les postes changés seulement. `null` : deux régies du même nom. */
export function bodyOf(next: StationsDoc, base: StationsDoc, s: StationsState, apps: AppLite[]): SaveBody | null {
  const rooms = next.rooms.map((r) => r.name.trim());
  if (rooms.some((n) => !n) || new Set(rooms).size !== rooms.length) return null;
  const roomName = (id: string) => next.rooms.find((r) => r.id === id)?.name.trim() ?? '';
  const body: SaveBody = { rooms, stations: [], remove: base.stations.filter((x) => !next.stations.some((y) => y.id === x.id)).map((x) => x.id) };
  for (const x of next.stations) {
    const was = base.stations.find((y) => y.id === x.id);
    if (!was) continue;
    const raw = s.stations.find((y) => y.id === x.id)?.access ?? {};
    const access = fold(x.access, was.access, raw, apps);
    const room = roomName(x.room);
    if (x.name !== was.name || room !== was.room || access !== raw) body.stations.push({ id: x.id, name: x.name, room, access });
  }
  return body;
}

// ---------- Les gestes ----------

const airOf = (s: StationDoc, app: string) => s.access.find((a) => a.id === app)?.air ?? [];
/** Ce poste passe à l'antenne sur ce canal ; sans canal : sur un canal au moins de ce plugin. */
export const hasAir = (s: StationDoc, app: string, port?: Port) => airOf(s, app).some((x) => !port || x.id === port.key);

/** Donne ou retire l'antenne d'un canal. */
export function setAir(s: StationDoc, app: string, ports: Port[], port: Port, on: boolean) {
  const a = s.access.find((x) => x.id === app);
  if (a) a.air = ports.filter((p) => (p.key === port.key ? on : hasAir(s, app, p))).map((p) => ({ id: p.key, name: p.name }));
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
