// Flux › Gestion des flux : ses adresses, /reglages/flux/gestion/<entrees|sorties>/<type>, et
// l'ancienne page Sorties (/reglages/flux/sorties) qui y mène. Sans React : testé par `npm test`.

/** Le sens : les entrées du serveur, ou ses sorties. */
export type Side = 'in' | 'out';
/** Le type de flux, un onglet en bas de la page ; `all` : tous les types (« Tous », le premier) ;
 * `plugin` : les entrées des plugins (des sorties comme les autres). */
export type ManageKind = 'all' | '2110' | 'sdi' | 'ndi' | 'ip' | 'mire' | 'plugin';
/** Un type de flux (sans « Tous » ni « Plugins »). */
export type FlowType = Exclude<ManageKind, 'all' | 'plugin'>;

export const SIDE_SLUG: Record<Side, string> = { in: 'entrees', out: 'sorties' };
/** Les types de chaque sens, dans l'ordre des onglets (une mire n'est qu'une entrée). */
export const KINDS: Record<Side, ManageKind[]> = { in: ['all', '2110', 'sdi', 'ndi', 'ip', 'mire'], out: ['all', '2110', 'sdi', 'ndi', 'ip', 'plugin'] };
/** Le type de flux du menu (FlowHead) dont dépend chaque onglet (sa fonction coupée : pas d'onglet). */
export const FLOW_OF: Record<FlowType, 'st2110' | 'sdi' | 'ndi' | 'ip' | 'mire'> = { '2110': 'st2110', sdi: 'sdi', ndi: 'ndi', ip: 'ip', mire: 'mire' };
/** Le type d'une sortie de `/api/destinations` (`stream` : IP). */
export const kindOfDest = (k: string): FlowType => (k === 'stream' ? 'ip' : (k as FlowType));
/** Le type de sortie (`/api/destinations`) d'un onglet. */
export const destKindOf = (k: ManageKind): string => (k === 'ip' ? 'stream' : k);
/** L'adresse d'un onglet (« Tous » : `tous`). */
const KIND_SLUG = (k: ManageKind) => (k === 'all' ? 'tous' : k === 'plugin' ? 'plugins' : k);

export function managePath(side: Side, kind: ManageKind): string {
  return `/reglages/flux/gestion/${SIDE_SLUG[side]}/${KIND_SLUG(kind)}`;
}

/** Ce que gardent les onglets : le dernier sens ouvert, le dernier type de chaque sens. */
export interface Kept {
  side?: string;
  in?: string;
  out?: string;
}

/**
 * Ce qui répond à `path` (ce qui suit /reglages/) : la page (son sens et son type) ; une adresse
 * incomplète, d'un type absent (`allowed` : `all` et les types dont la fonction est en marche) ou
 * d'avant (`flux/sorties`) : où aller ; une autre page : rien.
 */
export function resolveManage(path: string, allowed: ManageKind[], kept: Kept = {}): { side: Side; kind: ManageKind } | { redirect: string } | null {
  if (path === 'flux/sorties') return { redirect: pathFor('out', undefined, allowed, kept) };
  const m = /^flux\/gestion(?:\/([a-z]+)(?:\/([a-z0-9]+))?)?\/?$/.exec(path);
  if (!m) return null;
  const side = (Object.keys(SIDE_SLUG) as Side[]).find((s) => SIDE_SLUG[s] === m[1]);
  if (!side) return { redirect: pathFor(kept.side === 'out' ? 'out' : 'in', undefined, allowed, kept) };
  const kinds = KINDS[side].filter((k) => allowed.includes(k));
  const kind = kinds.find((k) => KIND_SLUG(k) === m[2]);
  if (!kind) return { redirect: pathFor(side, undefined, allowed, kept) };
  return { side, kind };
}

/** L'adresse d'un sens : son type gardé, sinon le premier. */
function pathFor(side: Side, kind: string | undefined, allowed: ManageKind[], kept: Kept): string {
  const kinds = KINDS[side].filter((k) => allowed.includes(k));
  const want = kind ?? kept[side];
  return managePath(side, kinds.find((k) => k === want) ?? kinds[0] ?? KINDS[side][1]);
}

/** L'onglet (des sorties) d'une destination : `in:<plugin>/<entrée>`, une entrée d'un plugin ;
 * `sdi:`, `ndi:`, `2110:` ; un flux réseau sinon. */
export function destTab(id: string): ManageKind {
  const head = /^(in|sdi|ndi|2110):/.exec(id)?.[1];
  return head === 'in' ? 'plugin' : ((head as ManageKind | undefined) ?? 'ip');
}

/** L'adresse de la ligne d'une destination dans Gestion des flux › Sorties. */
export const destPath = (id: string) => `${managePath('out', destTab(id))}#${encodeURIComponent(id)}`;
