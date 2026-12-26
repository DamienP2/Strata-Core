// Le menu des réglages par tâches (Exploitation, Plugins, Surveillance, Accès, Système), sans React
// (testé par `npm test`) : les filtres d'Entrées, de Sorties et de Mires, les anciennes adresses et où elles
// mènent maintenant, la fenêtre d'un flux d'après son nœud du graphe, et la page où se règle la
// cause d'une alerte.
import { legacyRouting, type DestNode, type Graph, type SourceNode } from './routing/model.ts';

/** Les filtres (onglets du bas) d'Entrées et de Sorties. */
export const IN_FILTERS = ['2110', 'sdi', 'ndi', 'ip'] as const;
export const OUT_FILTERS = ['2110', 'sdi', 'ndi', 'ip'] as const;
/** Les types de Mires (des sources faites par le Core). */
export const GEN_FILTERS = ['mires'] as const;
export type FlowFilterId = (typeof IN_FILTERS)[number] | (typeof GEN_FILTERS)[number];
export type Side = 'in' | 'out';
/** Une liste de flux : Entrées, Sorties ou Mires. */
export type ListId = Side | 'gen';

export const IN_PATH = '/reglages/entrees';
export const OUT_PATH = '/reglages/sorties';
export const GEN_PATH = '/reglages/generateur';

const BASE: Record<ListId, string> = { in: IN_PATH, out: OUT_PATH, gen: GEN_PATH };
const SLUG: Record<string, ListId> = { entrees: 'in', sorties: 'out', generateur: 'gen' };
const FILTERS: Record<ListId, readonly FlowFilterId[]> = { in: IN_FILTERS, out: OUT_FILTERS, gen: GEN_FILTERS };

/** Les filtres d'une liste. */
export const filtersOf = (list: ListId): readonly FlowFilterId[] => FILTERS[list];

/** Un type de Mires. */
export const isGen = (f?: string | null) => !!f && (GEN_FILTERS as readonly string[]).includes(f);

/** L'adresse d'une liste, filtrée (rien : tout ; une liste d'un seul type : jamais de filtre). */
export function listPath(list: ListId, filter?: string | null): string {
  const base = BASE[list];
  return filter && filter !== 'all' && FILTERS[list].length > 1 ? `${base}/${filter}` : base;
}

/** L'adresse des flux d'un côté et d'un type : un type de Mires y mène. */
export const flowPath = (side: Side, filter?: string | null) => listPath(isGen(filter) ? 'gen' : side, filter);

/** `entrees`, `entrees/<filtre>`, `generateur`… : la liste et le filtre ; une autre page : null. */
export function parseList(path: string): { side: ListId; filter: FlowFilterId | 'all' } | null {
  const m = /^(entrees|sorties|generateur)(?:\/([a-z0-9]+))?$/.exec(path);
  if (!m) return null;
  const side = SLUG[m[1]];
  const list = FILTERS[side];
  if (!m[2]) return { side, filter: 'all' };
  return list.length > 1 && list.includes(m[2] as FlowFilterId) ? { side, filter: m[2] as FlowFilterId } : null;
}

/** Le filtre d'un type de flux d'avant (`st2110`, `mire`…) ou du graphe (`2110`, `audio`…). */
export function filterOfKind(kind: string): FlowFilterId | null {
  if (kind === 'st2110' || kind === '2110' || kind === 'audio' || kind === 'dante') return '2110';
  if (kind === 'mire' || kind === 'mires' || kind === 'pattern') return 'mires';
  if (kind === 'sdi' || kind === 'ndi' || kind === 'ip') return kind;
  if (kind === 'flux' || kind === 'stream') return 'ip';
  return null;
}

/** Les onglets de chaque type d'avant (/reglages/flux/<type>/<onglet>) : le côté, ou ses réglages. */
const OLD_TABS: Record<string, Record<string, Side | 'settings'>> = {
  st2110: { receivers: 'in', senders: 'out', reglages: 'settings' },
  sdi: { in: 'in', out: 'out', reglages: 'settings' },
  ndi: { sources: 'in', destinations: 'out', reglages: 'settings' },
  ip: { sources: 'in', destinations: 'out' },
  mire: {},
};

/** Les onglets de Système › Réseau : /reglages/reseau (Interfaces), /reglages/reseau/<onglet>. */
export const NET_TABS = ['interfaces', 'st2110', 'ndi', 'nmos'] as const;
export type NetTab = (typeof NET_TABS)[number];
export const NET_PATH = '/reglages/reseau';

/** L'adresse d'un onglet de Réseau. */
export const netPath = (tab: NetTab) => (tab === 'interfaces' ? NET_PATH : `${NET_PATH}/${tab}`);

/** `reseau`, `reseau/st2110`… : l'onglet ; une autre page : null. */
export function netTabOf(path: string): NetTab | null {
  if (path === 'reseau') return 'interfaces';
  const m = /^reseau\/([a-z0-9]+)$/.exec(path);
  return m && m[1] !== 'interfaces' && (NET_TABS as readonly string[]).includes(m[1]) ? (m[1] as NetTab) : null;
}

/** Les réglages d'un type, maintenant dans Système : les onglets de Réseau, les cartes SDI. */
const SETTINGS_OF: Record<string, string> = { st2110: netPath('st2110'), ndi: netPath('ndi'), sdi: '/reglages/cartes' };

/**
 * Une ancienne adresse des réglages (`path` : ce qui suit /reglages/, `hash` : son ancre) : la page qui
 * y répond maintenant ; une page d'aujourd'hui : null. L'ancre suit (un flux, un port à sélectionner).
 */
export function redirectOf(path: string, hash = ''): string | null {
  const keep = (to: string) => (hash && hash !== '#' && !to.includes('#') ? `${to}${hash.startsWith('#') ? hash : `#${hash}`}` : to);
  // Gestion des flux et ses sorties (les plugins y renvoient) : le Routage, le port sélectionné.
  const routing = legacyRouting(path, hash);
  if (routing) return routing;
  if (path === 'flux' || path === 'flux/tous') return IN_PATH;
  const fm = /^flux\/([a-z0-9]+)(?:\/([a-z]+))?\/?$/.exec(path);
  if (fm && fm[1] in OLD_TABS) {
    const [, kind, tab] = fm;
    const to = tab ? OLD_TABS[kind][tab] : undefined;
    if (to === 'settings') return SETTINGS_OF[kind];
    return keep(flowPath(to ?? 'in', filterOfKind(kind)));
  }
  // Les toutes premières adresses : Sources et Destinations par type, Dante.
  const old = /^(sources|destinations|dante)(?:\/([a-z0-9]+))?/.exec(path);
  if (old) {
    const f = old[1] === 'dante' ? '2110' : filterOfKind(old[2] ?? '');
    return keep(flowPath(old[1] === 'destinations' ? 'out' : 'in', f));
  }
  // Les mires, autrefois un filtre d'Entrées : Mires.
  const gm = /^entrees\/([a-z0-9]+)$/.exec(path);
  if (gm && isGen(gm[1])) return keep(listPath('gen', gm[1]));
  // Les anciennes pages Matériel › Cartes SDI, Réseau › ST 2110 et NDI.
  if (path === 'sdi' || path === 'ndi' || path === 'st2110') return SETTINGS_OF[path];
  if (path === 'ressources') return '/reglages/serveur';
  if (path === 'disques') return '/reglages/stockage';
  if (path === 'alertes') return '/reglages/envoi-alertes';
  if (path === 'redaction/regies' || path === 'regies') return '/reglages/postes';
  if (path.startsWith('mos/') || path === 'redaction' || path.startsWith('redaction/')) return '/reglages/mos';
  return null;
}

// ---------- La fenêtre d'un flux ----------

/** Un nœud du graphe (`GET /api/flows/graph`), réduit à ce qu'il faut pour ouvrir sa fenêtre. */
export interface FlowNodeRef {
  type: 'source' | 'destination' | 'plugin';
  key?: string;
  dest?: string;
  kind: string;
}

/** La page (son filtre) et l'objet à ouvrir pour un nœud : un groupe 2110, un connecteur, un id. */
export function targetOf(n: FlowNodeRef): { filter: FlowFilterId; side: Side; id: string } | null {
  if (n.type === 'source' && n.key) {
    const [head, ...rest] = n.key.split('/');
    const id = rest.join('/');
    if (!id) return null;
    if (head === '2110in') return { filter: '2110', side: 'in', id };
    if (head === 'sdi') return { filter: 'sdi', side: 'in', id };
    if (head === 'ndi-in') return { filter: 'ndi', side: 'in', id };
    if (head === 'stream-in') return { filter: 'ip', side: 'in', id };
    if (head === 'pattern') return { filter: 'mires', side: 'in', id };
    return null;
  }
  if (n.type === 'destination' && n.dest) {
    const d = n.dest;
    if (n.kind === '2110' && d.startsWith('2110:')) return { filter: '2110', side: 'out', id: d.slice(5) };
    if (n.kind === 'sdi') return { filter: 'sdi', side: 'out', id: d };
    if (n.kind === 'ndi' && d.startsWith('ndi:')) return { filter: 'ndi', side: 'out', id: d.slice(4) };
    if (n.kind === 'ip') return { filter: 'ip', side: 'out', id: d };
  }
  return null;
}

// ---------- Les vignettes ----------

/** Le logo d'une vignette sans image : son type, le son seul, MXL ; null : aucun type connu. */
export type ThumbLogo = FlowFilterId | 'audio' | 'mxl' | null;

/** Un flux ST 2110 réglé, réduit à ce qu'il faut pour savoir si un groupe reçu a une image. */
export interface HwFlowRef {
  id: string;
  group?: string;
  direction: 'input' | 'output';
  essence: string;
}

/** Une source 2110 reçue sans vidéo (son seul) : aucun flux vidéo dans son groupe. */
function audio2110(key: string, flows?: HwFlowRef[]): boolean {
  if (!key.startsWith('2110in/') || !flows) return false;
  const g = key.slice(7);
  const mine = flows.filter((f) => f.direction === 'input' && (f.group || f.id) === g);
  return mine.length > 0 && !mine.some((f) => f.essence === 'video');
}

/**
 * La vignette d'une ligne d'Entrées ou de Sorties : l'image d'une source active (une source en
 * veille, coupée ou en défaut n'est jamais réveillée pour elle), et pour une sortie celle de sa
 * source active ou du plugin actif qui l'alimente ; sinon le logo du type. Le son seul : son icône.
 * `on` : ce qu'elle montre tourne.
 */
export function thumbOf(n: SourceNode | DestNode, g: Graph, routes: Record<string, string>, flows?: HwFlowRef[]): { url: string | null; logo: ThumbLogo; on: boolean } {
  const enc = encodeURIComponent;
  const logo: ThumbLogo = n.kind === 'mxl' ? 'mxl' : filterOfKind(n.kind);
  if (n.type === 'source') {
    const on = n.state === 'active';
    if (n.kind === 'audio' || audio2110(n.key, flows)) return { url: null, logo: 'audio', on };
    // Reliée ou non, une entrée se voit : la regarder la fait recevoir.
    // Pas une source NDI absente, ni celle qu'un plugin n'écrit pas : rien à recevoir.
    const absent = n.key.startsWith('ndi-in/') ? n.state === 'fault' : n.kind === 'mxl' && !on;
    return { url: n.state !== 'off' && !absent ? `/api/sources/thumb.jpg?source=${enc(n.key)}` : null, logo, on };
  }
  const from = routes[n.id];
  const up = from ? g.nodes.find((x) => (x.type === 'plugin' ? from.startsWith(`o:${x.plugin}/`) : x.id === from)) : undefined;
  const live = !!up && up.type !== 'destination' && up.state === 'active';
  if (n.audioOnly) return { url: null, logo: 'audio', on: live };
  const on = live && !(up?.type === 'source' && (up.kind === 'audio' || audio2110(up.key, flows)));
  return { url: on ? `/api/sources/thumb.jpg?dest=${enc(n.dest)}` : null, logo, on };
}

// ---------- Les alertes ----------

/** La page où se règle la cause d'une alerte (sa clé : `disk:/`, `app:livecut`, `media-link:eno1`…). */
export function alertLink(key: string): string | null {
  const [head, ...rest] = key.split(':');
  const a = rest[0] ?? '';
  switch (head) {
    case 'memory':
    case 'cpu':
      return '/reglages/serveur';
    case 'full-warn':
    case 'full-critical':
    case 'rec-stop':
      return '/reglages/stockage#seuils';
    case 'disk':
    case 'store':
    case 'space':
    case 'limit':
      return '/reglages/stockage';
    case 'app':
    case 'declared':
      return a ? `/reglages/applis/${a}` : '/reglages/bibliotheque';
    case 'crash':
      return rest[1] ? `/reglages/applis/${rest[1]}` : '/reglages/bibliotheque';
    case 'card':
    case 'ref':
      return '/reglages/cartes';
    case 'media-link':
    case 'net-role':
    case 'net-address':
      return NET_PATH;
    case 'media-mtl':
    case 'media-plan':
    case 'media-load':
      return netPath('st2110');
    case 'input':
    case 'input-sync':
      return a ? `${listPath('in', 'sdi')}#${encodeURIComponent(`${a}/${rest[1] ?? ''}`)}` : listPath('in', 'sdi');
    case 'stream-in':
      return a ? `${listPath('in', 'ip')}#${encodeURIComponent(a)}` : listPath('in', 'ip');
    case 'stream-out':
      return a ? `${listPath('out', 'ip')}#${encodeURIComponent(a)}` : listPath('out', 'ip');
    case 'ptp':
    case 'ptp-offset':
    case 'time':
      return '/reglages/horloge';
    default:
      return null;
  }
}
