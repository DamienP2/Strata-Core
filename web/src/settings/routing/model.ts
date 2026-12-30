// Flux › Routage, sans React (testé par `npm test`) : le graphe de `GET /api/flows/graph`, ses ports,
// ce qui peut se relier, la chaîne d'un flux, le placement des blocs (les liens directs en haut, une
// bande par plugin, ce qui est libre en bas) et le dessin des liens, l'annulation et les anciennes
// adresses de Gestion des flux.

/** L'état d'un nœud ou d'un lien. */
export type St = 'active' | 'standby' | 'warming' | 'fault' | 'off';

export interface SourceNode {
  id: string;
  type: 'source';
  key: string;
  kind: string;
  label: string;
  name: string;
  logo?: string | null;
  state: St;
  cause: string;
  /** Ce qui est reçu ou envoyé en ce moment (« 1080i50 »). */
  format?: string | null;
  /** Son interrupteur ; null : elle n'en a pas (écrite par un plugin). */
  enabled?: boolean | null;
  nmos: boolean;
  preview?: string | null;
  /** Ce qu'une destination envoie pour l'envoyer ; null : pas vers une destination. */
  feed: string | null;
  /** Sans image (AES67, un flux ST 2110 son seul) : seulement vers une destination sans image. */
  audioOnly?: boolean;
  /** Dans le routage d'un plugin : la sortie d'un autre plugin, celui-ci. */
  owner?: PluginNode;
}

export interface PluginIn {
  port: string;
  id: string;
  name: string;
  kinds: string[];
  busy: boolean;
  locked: boolean;
  /** Elle ne fait que mesurer sa source : rien n'en repart, pas de boucle par elle. */
  monitor?: boolean;
  /** Le port « + » d'un plugin à entrées multiples : y relier une source lui crée une entrée. */
  add?: boolean;
  /** Ce qui va ensemble (un canal) : ses entrées et ses sorties face à face. */
  group?: string;
  /** Dans un studio : ce que porte l'entrée (« Tout relier » n'y met que cela). */
  role?: string;
}

/** Un canal : les types de destinations que le plugin alimente (vide : tous), `audio` (du son
 * seulement), `feed` (le flux qu'il écrit déjà, pour une destination qu'il n'alimente pas). */
export type PluginOut = { group?: string } & (
  | { port: string; kind: 'channel'; id: string; name: string; many: boolean; kinds?: string[]; audio?: boolean; feed?: string | null }
  | { port: string; kind: 'flow'; id: string; name: string; feed: string | null });

/** Une carte : un plugin (`p:<plugin>`), ou un de ses blocs (un studio : `p:<plugin>/<bloc>`). */
export interface PluginNode {
  id: string;
  type: 'plugin';
  plugin: string;
  block?: string;
  label: string;
  icon: string;
  state: St;
  cause: string;
  inputs: PluginIn[];
  outputs: PluginOut[];
  /** Autant d'entrées qu'on relie de sources (un port « + » en plus). */
  multiple?: boolean;
  /** Un titre au-dessus de chaque groupe : celui de ses entrées, celui de ses sorties. */
  titles?: Record<string, [string, string]>;
}

export interface DestNode {
  id: string;
  type: 'destination';
  dest: string;
  kind: string;
  label: string;
  state: St;
  cause: string;
  /** Ce qui est reçu ou envoyé en ce moment (« 1080i50 »). */
  format?: string | null;
  enabled: boolean;
  /** Réservée à un plugin : lui seul la lance et l'arrête. */
  held?: boolean;
  /** L'aperçu de ce qu'elle envoie ; aucun tant qu'aucune image ne part. */
  preview?: string | null;
  audioOnly: boolean;
  nmos: boolean;
  /** Dans le routage d'un plugin : l'entrée d'un autre plugin, celui-ci. */
  owner?: PluginNode;
}

export type GNode = SourceNode | PluginNode | DestNode;

export interface GLink {
  from: string;
  to: string;
  kind: 'route' | 'plugin' | 'input' | 'reader';
  state: St;
  cause?: string;
  nmos?: boolean;
}

export interface Graph {
  nodes: GNode[];
  links: GLink[];
}

/** Les types de sources, dans l'ordre des groupes ; ceux des destinations. */
export const SRC_KINDS = ['2110', 'sdi', 'ndi', 'ip', 'mire', 'audio', 'mxl'] as const;
export const DST_KINDS = ['2110', 'sdi', 'ndi', 'ip'] as const;
export const KIND_LABEL: Record<string, string> = { '2110': '2110', sdi: 'SDI', ndi: 'NDI', ip: 'IP', mire: 'Mires', audio: 'AES67', mxl: 'MXL' };

// ---------- Les ports ----------

/** Un port : `emits` (il envoie : une source, une sortie d'un plugin), sa colonne, son groupe. */
export interface Port {
  id: string;
  emits: boolean;
  col: 0 | 1 | 2;
  name: string;
  /** « Plugin · port » pour un port de plugin. */
  full: string;
  /** Le groupe repliable : `S:<type>`, `D:<type>`, `P:<plugin>`. */
  group: string;
  /** Le nœud (`p:<plugin>` pour les ports d'un plugin). */
  node: string;
  plugin?: string;
  /** Le type d'une source ou d'une destination. */
  kind?: string;
  /** Vers une destination : ce qu'elle enverrait (null : pas vers une destination). */
  feed?: string | null;
  /** Un canal de sortie d'un plugin (vers les destinations seulement) : les types qu'il alimente
   * (vide : tous), du son seulement. */
  channel?: boolean;
  many?: boolean;
  feeds?: string[];
  audio?: boolean;
  /** Sans image (une source son seul, une destination son seul). */
  audioOnly?: boolean;
  /** Une entrée d'un plugin : ce qu'elle prend, s'il s'en sert, si elle ne change pas. */
  kinds?: string[];
  busy?: boolean;
  locked?: boolean;
  monitor?: boolean;
  /** Le port « + » d'un plugin à entrées multiples. */
  add?: boolean;
}

export type Ix = Map<string, Port>;

export function indexGraph(g: Graph): Ix {
  const ix: Ix = new Map();
  for (const n of g.nodes) {
    if (n.type === 'source') ix.set(n.id, { id: n.id, emits: true, col: 0, name: n.label, full: n.label, group: `S:${n.kind}`, node: n.id, kind: n.kind, feed: n.feed, audioOnly: !!n.audioOnly });
    else if (n.type === 'destination') ix.set(n.id, { id: n.id, emits: false, col: 2, name: n.label, full: n.label, group: `D:${n.kind}`, node: n.id, kind: n.kind, audioOnly: n.audioOnly });
    else {
      const base = { col: 1 as const, group: `P:${cardOf(n.id)}`, node: n.id, plugin: n.plugin };
      for (const i of n.inputs) ix.set(i.port, { ...base, id: i.port, emits: false, name: i.name, full: i.add ? n.label : `${n.label} · ${i.name}`, kinds: i.kinds, busy: i.busy, locked: i.locked, ...(i.monitor ? { monitor: true } : {}), ...(i.add ? { add: true } : {}) });
      for (const o of n.outputs)
        ix.set(o.port, {
          ...base,
          id: o.port,
          emits: true,
          name: o.name,
          full: `${n.label} · ${o.name}`,
          ...(o.kind === 'channel' ? { channel: true, many: o.many, feeds: o.kinds ?? [], audio: !!o.audio, feed: o.feed ?? null } : { feed: o.feed }),
        });
    }
  }
  return ix;
}

/** La carte d'un nœud `p:…` : « air », « studio/<studio> ». */
export const cardOf = (node: string) => node.slice(2);

/** Le plugin d'un port `i:`, `o:` ou `p:`. */
export function pluginOf(port: string): string | null {
  const m = /^[iop]:([^/]+)/.exec(port);
  return m ? m[1] : null;
}

/** Peut-on relier ces deux ports (dans un sens ou dans l'autre) ? `routes` : les liens en place (pas
 * de boucle entre plugins). Le serveur a le dernier mot. */
export const fits = (ix: Ix, a: string, b: string, routes?: Routes): boolean => refusal(ix, a, b, routes) === null;

/** Pourquoi deux ports ne se relient pas : `side` (deux sources, deux destinations), `self` (le même
 * plugin), `locked`, `kind` (un type que le plugin n'alimente pas), `sound` (du son seul vers une
 * sortie qui a une image), `picture` (une entrée qui attend une image), `only` (une entrée qui ne prend
 * que certains types), `empty` (rien à envoyer),
 * `unfed` (un canal qui n'écrit qu'une fois relié à une destination), `loop`. */
export type Refusal = 'side' | 'self' | 'locked' | 'kind' | 'sound' | 'picture' | 'only' | 'empty' | 'unfed' | 'loop';

/** Ce qui empêche de relier ces deux ports (null : rien). */
export function refusal(ix: Ix, a: string, b: string, routes?: Routes): Refusal | null {
  const A = ix.get(a);
  const B = ix.get(b);
  if (!A || !B || A.emits === B.emits) return 'side';
  const [s, d] = A.emits ? [A, B] : [B, A];
  if (s.plugin && s.plugin === d.plugin) return 'self';
  if (d.locked) return 'locked';
  if (d.id.startsWith('d:')) {
    // Un canal : une destination que le plugin alimente, sinon le flux qu'il écrit déjà.
    // Un plugin qui n'a que du son n'a pas d'image à renvoyer ailleurs.
    if (s.channel) {
      const own = feedsKind(s.feeds ?? [], d.kind ?? '');
      if (s.audio) return !own ? 'kind' : d.audioOnly ? null : 'sound';
      return own || s.feed ? null : 'kind';
    }
    return !s.feed ? 'empty' : s.audioOnly && !d.audioOnly ? 'sound' : null;
  }
  // Un canal vers l'entrée d'un plugin : le flux qu'il écrit (il a une destination).
  if (s.channel && !s.feed) return 'unfed';
  const k = (d.kinds ?? []).map((x) => x.trim().toLowerCase());
  if (k.length && !k.includes('audio') && k.includes('video') && (s.kind === 'audio' || s.audio || s.audioOnly)) return 'picture';
  if (onlyOf(d).length && !onlyOf(d).includes(transportOf(s))) return 'only';
  if (!routes || d.monitor) return null;
  return loops(Object.fromEntries(Object.entries(routes).filter(([to]) => !ix.get(to)?.monitor)), s.id, d.id) ? 'loop' : null;
}

/** Les types qu'une entrée est seule à prendre (vide : tous). */
export const onlyOf = (d: Port): string[] => (d.kinds ?? []).map((x) => x.trim().toLowerCase()).map((x) => (x === 'stream' ? 'ip' : x)).filter((x) => ['2110', 'sdi', 'ndi', 'ip'].includes(x));

/** Par où une source arrive : une entrée 2110 sans image est rangée avec le son. */
const transportOf = (s: Port): string => (s.id.startsWith('s:2110in/') ? '2110' : (s.kind ?? ''));

/** Relier la sortie d'un plugin (`from`) à l'entrée d'un autre (`to`) ferait-il une boucle : l'autre
 * l'alimente déjà, directement ou en chaîne ? */
export function loops(routes: Routes, from: string, to: string): boolean {
  const w = from.startsWith('o:') ? pluginOf(from) : null;
  const r = to.startsWith('i:') ? pluginOf(to) : null;
  if (!w || !r) return false;
  const edges = Object.entries(routes)
    .filter(([t, f]) => t.startsWith('i:') && f.startsWith('o:'))
    .map(([t, f]) => [pluginOf(f), pluginOf(t)] as const);
  const seen = new Set([r]);
  const todo = [r];
  while (todo.length) {
    const n = todo.pop()!;
    if (n === w) return true;
    for (const [a, b] of edges) if (a === n && b && !seen.has(b)) (seen.add(b), todo.push(b));
  }
  return false;
}

/** Le plugin alimente-t-il ce type de destination (`[outputs].kinds`, vide : tous) ? */
function feedsKind(kinds: string[], kind: string): boolean {
  const k = kinds.map((x) => x.trim().toLowerCase()).map((x) => (x === 'stream' ? 'ip' : x));
  return !k.length || k.includes(kind);
}

/** Les plugins montrés : ceux qui tournent (un plugin arrêté, coupé ou absent n'est pas montré). */
export function livePlugins(g: Graph): PluginNode[] {
  return g.nodes.filter((n): n is PluginNode => n.type === 'plugin' && n.state !== 'off');
}

/** Les types présents, dans l'ordre (`order`), puis les autres. */
export function kindsOf(list: { kind: string }[], order: readonly string[]): string[] {
  const seen = new Set(list.map((x) => x.kind));
  return [...order.filter((k) => seen.has(k)), ...[...seen].filter((k) => !order.includes(k)).sort()];
}

/** Le type choisi s'il est encore là, sinon tous. */
export const kindOr = (kind: string, present: string[]) => (present.includes(kind) ? kind : 'all');

/** Ce qui arrive à chaque port (destination ou entrée) : `to` → `from`. Sans les lectures. */
export type Routes = Record<string, string>;

export function routesOf(g: Graph): Routes {
  const r: Routes = {};
  for (const l of g.links) if (l.kind !== 'reader') r[l.to] = l.from;
  return r;
}

/** Relier `from` au « + » d'un plugin (`to`) ne ferait rien : il prend déjà cette source. */
export function alreadyIn(ix: Ix, routes: Routes, to: string, from: string): boolean {
  const T = ix.get(to);
  return !!T?.add && Object.entries(routes).some(([k, f]) => f === from && k !== to && ix.get(k)?.node === T.node);
}

/** Les ports qui reçoivent ce port (ce qu'il alimente). */
export function usersOf(routes: Routes, port: string): string[] {
  return Object.keys(routes).filter((to) => routes[to] === port);
}

/** Les routes, avec les changements pas encore relus (`''` : coupé). */
export function overlay(routes: Routes, pending: Routes): Routes {
  const out = { ...routes };
  for (const [to, from] of Object.entries(pending)) {
    if (from) out[to] = from;
    else delete out[to];
  }
  return out;
}

/** Couper tout ce qui touche ces ports : ce qui leur arrive et ce qu'ils alimentent. */
export function cutsOf(routes: Routes, ports: string[]): string[] {
  const out = new Set<string>();
  for (const p of ports) {
    if (routes[p]) out.add(p);
    for (const u of usersOf(routes, p)) out.add(u);
  }
  return [...out];
}

// ---------- Le routage d'un seul plugin ----------

/** Ce que montre le tableau : tout (Flux › Routage), ou ce qui touche un plugin (`plugin`, son onglet
 * Flux). */
export interface Scope {
  plugin?: string;
  sources: SourceNode[];
  plugins: PluginNode[];
  dests: DestNode[];
  routes: Routes;
  readers: GLink[];
}

/** Le type donné aux ports des autres plugins, rangés avec les sources et les destinations. */
export const APP_KIND = 'app';

/**
 * Le routage réduit à un plugin : lui seul au milieu ; à gauche ce qui l'alimente et ce qui pourrait
 * (les sorties des autres plugins comprises), à droite ce qu'il alimente et ce qu'il pourrait ; ses
 * liens seulement. `block` : un seul de ses blocs (un studio) ; sinon tous.
 */
export function scopeTo(x: { ix: Ix; sources: SourceNode[]; plugins: PluginNode[]; dests: DestNode[]; routes: Routes; readers: GLink[] }, plugin: string, block?: string): Scope {
  const mes = x.plugins.filter((p) => p.plugin === plugin && (block === undefined || p.block === block));
  const none: Scope = { plugin, sources: [], plugins: [], dests: [], routes: {}, readers: [] };
  if (!mes.length) return none;
  const inputs = mes.flatMap((p) => p.inputs);
  const outputs = mes.flatMap((p) => p.outputs);
  const mine = new Set([...mes.map((p) => p.id), ...[...inputs, ...outputs].map((p) => p.port)]);
  const routes = Object.fromEntries(Object.entries(x.routes).filter(([to, from]) => mine.has(to) || mine.has(from)));
  const readers = x.readers.filter((r) => mine.has(r.to));
  const feeds = new Set([...Object.values(routes), ...readers.map((r) => r.from)]);
  const others = x.plugins.filter((p) => p.plugin !== plugin);
  const base = { cause: '', nmos: false, kind: APP_KIND };
  const outs = others.flatMap((p) => p.outputs.map((o): SourceNode => ({ ...base, id: o.port, type: 'source', key: o.port, label: `${p.label} · ${o.name}`, name: o.name, state: p.state, feed: o.feed ?? null, owner: p })));
  const ins = others.flatMap((p) => p.inputs.map((i): DestNode => ({ ...base, id: i.port, type: 'destination', dest: i.port, label: i.add ? p.label : `${p.label} · ${i.name}`, state: p.state, enabled: true, audioOnly: false, owner: p })));
  const takes = (id: string) => feeds.has(id) || inputs.some((i) => fits(x.ix, i.port, id, x.routes));
  // L'entrée déjà prise d'un plugin qui en crée une par source : c'est à son « + » qu'on relie.
  const taken = (d: DestNode) => !!d.owner?.multiple && d.id in x.routes && !(d.id in routes);
  const gives = (id: string) => id in routes || outputs.some((o) => fits(x.ix, o.port, id, x.routes));
  return { plugin, sources: [...x.sources, ...outs].filter((s) => takes(s.id)), plugins: mes, dests: [...x.dests, ...ins].filter((d) => gives(d.id) && !taken(d)), routes, readers };
}

/** Les sources qu'un plugin ne prend pas encore et pourrait prendre (pas celles qui sont coupées). */
export function unlinkedSources(ix: Ix, scope: Scope): SourceNode[] {
  const ins = scope.plugins[0]?.inputs ?? [];
  const has = new Set(ins.map((i) => scope.routes[i.port]).filter(Boolean));
  return scope.sources.filter((s) => !has.has(s.id) && s.enabled !== false && ins.some((i) => fits(ix, i.port, s.id, scope.routes)));
}

/** Une entrée réservée à un usage : une source de ce type seulement. */
function suits(ix: Ix, i: PluginIn, from: string): boolean {
  const s = ix.get(from);
  const sound = s?.kind === 'audio' || !!s?.audio || !!s?.audioOnly;
  const graphics = s?.plugin === 'graphics';
  switch (i.role) {
    case undefined:
      return true;
    case 'audio':
      return sound;
    case 'graphics':
      return graphics;
    case 'camera':
      return !sound && !s?.plugin;
    case 'other':
      return !sound && !graphics;
    default:
      return false;
  }
}

/** Relier ces sources à un plugin, dans l'ordre : chacune sur une entrée libre qui la prend, ou sur
 * le « + » d'un plugin à entrées multiples. Rien n'est remplacé ; sans place, une source n'y est pas. */
export function linkPlan(ix: Ix, routes: Routes, plugin: PluginNode, from: string[]): LinkBody[] {
  const now = { ...routes };
  const out: LinkBody[] = [];
  for (const f of from) {
    const i = plugin.inputs.find((p) => (p.add || (!now[p.port] && !p.busy)) && suits(ix, p, f) && fits(ix, p.port, f, now));
    if (!i) continue;
    out.push({ to: i.port, from: f });
    if (!i.add) now[i.port] = f;
  }
  return out;
}

/** Le graphe avec ces liens à faire : chacun sur son entrée, celles du « + » déjà là, au nom de leur
 * source. `from` : la source de chaque lien à faire, par son port. */
export function planned(x: { ix: Ix; routes: Routes; plugins: PluginNode[] }, plugin: PluginNode, plan: LinkBody[]) {
  const ix: Ix = new Map(x.ix);
  const routes = { ...x.routes };
  const from = new Map<string, string>();
  const fresh: PluginIn[] = [];
  for (const l of plan) {
    const T = x.ix.get(l.to);
    let to = l.to;
    if (T?.add) {
      const name = x.ix.get(l.from)?.full ?? l.from;
      to = `i:${plugin.plugin}/~${l.from}`;
      ix.set(to, { ...T, id: to, name, full: `${plugin.label} · ${name}`, add: false });
      fresh.push({ port: to, id: to, name, kinds: [], busy: false, locked: false, group: '' });
    }
    routes[to] = l.from;
    from.set(to, l.from);
  }
  const inputs = [...plugin.inputs.filter((i) => !i.add), ...fresh, ...plugin.inputs.filter((i) => i.add)];
  return { ix, routes, from, plugins: x.plugins.map((p) => (p === plugin ? { ...p, inputs } : p)) };
}

// ---------- La chaîne d'un flux ----------

/** Le nœud d'un port (un plugin est un nœud). */
export function nodeOf(ix: Ix, port: string): string {
  const p = ix.get(port);
  if (p) return p.node;
  const plug = pluginOf(port);
  return plug ? `p:${plug}` : port;
}

/** La chaîne d'un nœud ou d'un port (amont et aval) : ses nœuds, ses liens (par `to`), ses ports. */
export function chainOf(ix: Ix, routes: Routes, readers: { from: string; to: string }[], focus: string | null) {
  if (!focus) return null;
  const edges = [...Object.entries(routes).map(([to, from]) => ({ key: to, to, from })), ...readers.map((r) => ({ key: `${r.from}>${r.to}`, to: r.to, from: r.from }))].map((e) => ({ ...e, a: nodeOf(ix, e.from), b: nodeOf(ix, e.to) }));
  const start = nodeOf(ix, focus);
  const walk = (down: boolean) => {
    const seen = new Set([start]);
    const todo = [start];
    while (todo.length) {
      const n = todo.pop()!;
      for (const e of edges) {
        const [x, y] = down ? [e.a, e.b] : [e.b, e.a];
        if (x === n && !seen.has(y)) (seen.add(y), todo.push(y));
      }
    }
    return seen;
  };
  const down = walk(true);
  const up = walk(false);
  const links = new Set(edges.filter((e) => (down.has(e.a) && down.has(e.b)) || (up.has(e.a) && up.has(e.b))).map((e) => e.key));
  const ports = new Set<string>();
  for (const e of edges) if (links.has(e.key)) (ports.add(e.to), ports.add(e.from));
  return { nodes: new Set([...down, ...up]), links, ports };
}

// ---------- Le placement des blocs ----------

/** Une source ou une destination dans la bande d'un plugin, à sa hauteur (en lignes). */
export interface Placed<T> {
  node: T;
  row: number;
}

/** Une source reliée directement, face à ses destinations. */
export interface Direct {
  id: string;
  src: SourceNode;
  dsts: DestNode[];
}

export interface Lane {
  plugin: PluginNode;
  srcs: Placed<SourceNode>[];
  dsts: Placed<DestNode>[];
}

export interface Blocks {
  /** Il y a un lien direct : les deux blocs du haut. */
  direct: boolean;
  pairs: Direct[];
  lanes: Lane[];
  /** Reliées à un plugin arrêté ou à une source disparue : pas de carte en face. */
  lostS: SourceNode[];
  lostD: DestNode[];
  freeS: SourceNode[];
  freeD: DestNode[];
}

/** Chacun à la hauteur voulue, sinon à la suite : un lien vers le port en face est droit. */
function placed<T>(list: { node: T; want: number }[]): Placed<T>[] {
  let next = 0;
  return [...list]
    .sort((p, q) => p.want - q.want)
    .map(({ node, want }) => {
      const row = Math.max(next, want);
      next = row + 1;
      return { node, row };
    });
}

/**
 * Ce que montre la page : en haut les liens directs (source → destination, une ligne chacun) ; en
 * dessous une bande par plugin, ses sources et ses destinations en face de ses ports ; en bas ce qui
 * n'est relié à rien. Une source qui va aussi à un plugin est montrée deux fois. `showS`, `showD` :
 * le filtre de type de chaque côté.
 */
/** La ligne de chaque port d'un plugin : les ports d'un même groupe face à face, un groupe après
 * l'autre ; puis la lecture seule. `starts` : la première ligne de chaque groupe. */
export function portRows(p: PluginNode): { rows: Map<string, number>; starts: number[]; read: number; heads: { row: number; ins: string; outs: string }[] } {
  const heads: { row: number; ins: string; outs: string }[] = [];
  const rows = new Map<string, number>();
  const starts: number[] = [];
  const groups = [...new Set([...p.inputs, ...p.outputs].map((x) => x.group ?? ''))];
  let line = 0;
  let ins = 0;
  for (const g of groups) {
    const title = p.titles?.[g];
    if (title) heads.push({ row: line++, ins: title[0], outs: title[1] });
    else starts.push(line);
    const a = p.inputs.filter((x) => (x.group ?? '') === g);
    const b = p.outputs.filter((x) => (x.group ?? '') === g);
    a.forEach((x, i) => rows.set(x.port, line + i));
    b.forEach((x, i) => rows.set(x.port, line + i));
    if (a.length) ins = line + a.length;
    line += Math.max(a.length, b.length);
  }
  return { rows, starts, read: groups.length > 1 ? line : ins, heads };
}

export function blocksOf(x: {
  sources: SourceNode[];
  plugins: PluginNode[];
  dests: DestNode[];
  routes: Routes;
  readers: { from: string; to: string }[];
}): Blocks {
  const rank = (order: readonly string[], k: string) => (order.indexOf(k) + order.length + 1) % (order.length + 1);
  const sources = [...x.sources].sort((p, q) => rank(SRC_KINDS, p.kind) - rank(SRC_KINDS, q.kind));
  const dests = [...x.dests].sort((p, q) => rank(DST_KINDS, p.kind) - rank(DST_KINDS, q.kind));
  const known = new Set(sources.map((s) => s.id));
  const out: Blocks = { direct: false, pairs: [], lanes: [], lostS: [], lostD: [], freeS: [], freeD: [] };

  const ins = new Map<string, { lane: number; row: number }>();
  const outs = new Map<string, { lane: number; row: number }>();
  const srcs = x.plugins.map(() => [] as { node: SourceNode; want: number }[]);
  const dsts = x.plugins.map(() => [] as { node: DestNode; want: number }[]);
  x.plugins.forEach((p, lane) => {
    const at = portRows(p);
    p.inputs.forEach((i) => ins.set(i.port, { lane, row: at.rows.get(i.port)! }));
    p.outputs.forEach((o) => outs.set(o.port, { lane, row: at.rows.get(o.port)! }));
    // Une source seulement lue : son port vient après les entrées.
    ins.set(p.id, { lane, row: at.read });
  });
  const uses = new Map<string, string[]>();
  for (const [to, from] of Object.entries(x.routes)) uses.set(from, [...(uses.get(from) ?? []), to]);
  for (const r of x.readers) uses.set(r.from, [...(uses.get(r.from) ?? []), r.to]);

  for (const s of sources) {
    const to = uses.get(s.id) ?? [];
    const direct = dests.filter((d) => x.routes[d.id] === s.id);
    if (direct.length) {
      out.direct = true;
      out.pairs.push({ id: s.id, src: s, dsts: direct });
    }
    // Une entrée d'abord, une lecture sinon ; la première bande qui s'en sert.
    const at = to
      .filter((p) => !p.startsWith('d:'))
      .map((p) => ({ read: p.startsWith('p:'), at: ins.get(p) }))
      .filter((p) => p.at)
      .sort((p, q) => Number(p.read) - Number(q.read) || p.at!.lane - q.at!.lane || p.at!.row - q.at!.row)[0]?.at;
    if (at) srcs[at.lane].push({ node: s, want: at.row });
    else if (to.length > direct.length) out.lostS.push(s);
    else if (!to.length) out.freeS.push(s);
  }
  for (const d of dests) {
    const from = x.routes[d.id];
    if (known.has(from)) continue;
    const at = outs.get(from);
    if (at) dsts[at.lane].push({ node: d, want: at.row });
    else (from ? out.lostD : out.freeD).push(d);
  }
  out.lanes = x.plugins.map((plugin, i) => ({ plugin, srcs: placed(srcs[i]), dsts: placed(dsts[i]) }));
  return out;
}

// ---------- Le dessin des liens ----------

/** D'un point à un autre : un trait droit à la même hauteur, sinon une courbe. */
export function curve(x1: number, y1: number, x2: number, y2: number): string {
  if (Math.abs(y1 - y2) < 1.5) return `M${x1},${y1} L${x2},${y1}`;
  const c = Math.max(24, (x2 - x1) * 0.5);
  return `M${x1},${y1} C${x1 + c},${y1} ${x2 - c},${y2} ${x2},${y2}`;
}

/** Une suite de points à angles droits, les coins arrondis (au plus `r`). */
export function rounded(pts: [number, number][], r = 11): string {
  const len = (a: [number, number], b: [number, number]) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]);
  const toward = (a: [number, number], b: [number, number], d: number) => `${a[0] + Math.sign(b[0] - a[0]) * d},${a[1] + Math.sign(b[1] - a[1]) * d}`;
  let d = `M${pts[0].join(',')}`;
  for (let i = 1; i < pts.length - 1; i++) {
    const [a, b, c] = [pts[i - 1], pts[i], pts[i + 1]];
    const k = Math.min(r, len(a, b) / 2, len(b, c) / 2);
    d += ` L${toward(b, a, k)} Q${b.join(',')} ${toward(b, c, k)}`;
  }
  return `${d} L${pts[pts.length - 1].join(',')}`;
}

/** D'une sortie de plugin à un plugin : descend à droite des cartes (`xr`), passe entre deux cartes
 * (`y`), arrive par la gauche (`xl`). */
export const loopPath = (x1: number, y1: number, x2: number, y2: number, y: number, xl: number, xr: number) =>
  rounded([[x1, y1], [xr, y1], [xr, y], [xl, y], [xl, y2], [x2, y2]]);

// ---------- Les états ----------

/** La classe d'un lien : vert actif, pointillé en préchauffe, rouge en défaut, gris coupé. */
export function linkClass(s: St): 'ok' | 'pre' | 'bad' | 'off' {
  return s === 'active' ? 'ok' : s === 'warming' ? 'pre' : s === 'fault' ? 'bad' : 'off';
}

// ---------- Annuler ----------

export interface LinkBody {
  to: string;
  from: string;
  force?: boolean;
  /** L'interrupteur de la destination, une fois reliée (pour annuler : celui d'avant). */
  enabled?: boolean;
}

/** Ce que rend le serveur d'un lien fait : d'où venait ce qui arrivait, et l'interrupteur d'une
 * destination. */
export interface Previous {
  to: string;
  from: string;
  enabled?: boolean | null;
}

/** Ce qu'il faut renvoyer pour annuler des liens faits (`previous` de chaque réponse, dans l'ordre) :
 * dans l'ordre inverse, forcés (le geste a déjà été demandé une fois), l'interrupteur d'avant
 * remis. */
export function undoOf(previous: Previous[]): LinkBody[] {
  return [...previous].reverse().map((p) => ({ to: p.to, from: p.from, force: true, ...(typeof p.enabled === 'boolean' ? { enabled: p.enabled } : {}) }));
}

// ---------- Les adresses ----------

export const ROUTING = '/reglages/flux/routage';

/** L'adresse du Routage, un port sélectionné. */
export const routingPath = (port?: string | null) => (port ? `${ROUTING}#${encodeURIComponent(port)}` : ROUTING);

/** Le port d'une destination d'avant (`in:<plugin>/<entrée>` : une entrée d'un plugin). */
export const portOfDest = (id: string) => (id.startsWith('in:') ? `i:${id.slice(3)}` : `d:${id}`);

/** Le port demandé par l'ancre de l'adresse (`#d%3Ayt`), ou rien. */
export function portOfHash(hash: string): string | null {
  const h = hash.replace(/^#/, '');
  if (!h) return null;
  try {
    const p = decodeURIComponent(h);
    return /^[sdiop?]:/.test(p) ? p : null;
  } catch {
    return null;
  }
}

/**
 * Les anciennes adresses de Gestion des flux (`path` : ce qui suit /reglages/) : le Routage, le port
 * de l'ancre sélectionné (`flux/sorties/<type>#<destination>`, `gestion/sorties/<type>#<destination>`, `sorties/plugins#in:<plugin>/<entrée>`) ;
 * une autre page : null.
 */
export function legacyRouting(path: string, hash: string): string | null {
  if (!/^flux\/(gestion|sorties)(\/|$)/.test(path)) return null;
  let id = '';
  try {
    id = decodeURIComponent(hash.replace(/^#/, ''));
  } catch {
    id = '';
  }
  if (!id) return ROUTING;
  const side = /^flux\/gestion\/([a-z]+)/.exec(path)?.[1];
  return routingPath(side === 'entrees' ? `s:${id}` : portOfDest(id));
}
