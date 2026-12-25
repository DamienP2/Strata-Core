// Les changements d'un formulaire, champ par champ (sans React) : voir draft.ts.
/** Un pas dans l'objet : une clé, un rang, ou l'élément d'une liste qui porte cet `id`. */
export type Seg = string | number | { id: string };
export type Path = Seg[];
/** Un champ changé ici : sa valeur sur le serveur au moment du changement (`base`), la nouvelle. */
export interface Edit {
  path: Path;
  base: unknown;
  value: unknown;
  /** La page où il a été fait (`/reglages/…`) : son nombre dans le menu et les onglets. */
  page?: string;
}

/** Égaux en valeur (l'ordre des clés ne compte pas). */
export function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || !a || !b) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a)) return a.length === (b as unknown[]).length && a.every((x, i) => same(x, (b as unknown[])[i]));
  const ka = Object.keys(a).filter((k) => (a as Record<string, unknown>)[k] !== undefined);
  const kb = Object.keys(b).filter((k) => (b as Record<string, unknown>)[k] !== undefined);
  return ka.length === kb.length && ka.every((k) => same((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}
const clone = <T>(v: T): T => (v === undefined ? v : structuredClone(v));
const plain = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
const idList = (a: unknown[]) => a.every((x) => plain(x) && typeof x.id === 'string');
const segSame = (a: Seg, b: Seg) => (typeof a === 'object' ? typeof b === 'object' && a.id === b.id : a === b);
const isPrefix = (p: Path, q: Path) => p.length <= q.length && p.every((s, i) => segSame(s, q[i]));

/** La valeur au bout du chemin (undefined si elle n'y est pas). */
export function getAt(obj: unknown, path: Path): unknown {
  let cur = obj;
  for (const s of path) {
    if (cur == null || typeof cur !== 'object') return undefined;
    if (typeof s === 'object') cur = Array.isArray(cur) ? cur.find((x) => plain(x) && x.id === s.id) : undefined;
    else cur = (cur as Record<string | number, unknown>)[s];
  }
  return cur;
}

/** Pose `value` au bout du chemin (undefined : retire) ; rien si le parent n'existe plus. */
function setAt(obj: unknown, path: Path, value: unknown) {
  const parent = getAt(obj, path.slice(0, -1));
  const last = path[path.length - 1];
  if (parent == null || typeof parent !== 'object') return;
  if (typeof last === 'object') {
    if (!Array.isArray(parent)) return;
    const i = parent.findIndex((x) => plain(x) && x.id === last.id);
    if (value === undefined) {
      if (i >= 0) parent.splice(i, 1);
    } else if (i >= 0) parent[i] = clone(value);
    else parent.push(clone(value));
  } else if (value === undefined && !Array.isArray(parent)) delete (parent as Record<string, unknown>)[last];
  else (parent as Record<string | number, unknown>)[last] = clone(value);
}

/**
 * Les champs qui diffèrent entre `a` et `b`. Les listes d'objets qui portent un `id` sont suivies
 * par `id` (un flux changé ici, un autre ailleurs : pas de conflit) ; les listes d'objets de même
 * longueur, par rang ; les autres listes sont un seul champ.
 */
export function diffPaths(a: unknown, b: unknown, path: Path = [], out: Path[] = []): Path[] {
  if (same(a, b)) return out;
  if (plain(a) && plain(b)) {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) diffPaths(a[k], b[k], [...path, k], out);
  } else if (Array.isArray(a) && Array.isArray(b) && (a.length || b.length) && idList(a) && idList(b)) {
    const ids = [...new Set([...a, ...b].map((x) => (x as { id: string }).id))];
    for (const id of ids) diffPaths(getAt(a, [{ id }]), getAt(b, [{ id }]), [...path, { id }], out);
  } else if (Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every(plain) && b.every(plain)) {
    a.forEach((x, i) => diffPaths(x, b[i], [...path, i], out));
  } else out.push(path);
  return out;
}

/** Le serveur, avec les changements faits ici par-dessus. */
export function applyEdits<T>(server: T, edits: Edit[]): T {
  const out = clone(server);
  for (const e of edits) setAt(out, e.path, e.value);
  return out;
}

/**
 * Les changements une fois `view` devenu `next` (ce que l'utilisateur vient de faire). Un champ
 * revenu à la valeur du serveur n'est plus un changement.
 */
export function recordEdits(server: unknown, edits: Edit[], view: unknown, next: unknown): Edit[] {
  let out = edits.map((e) => ({ ...e }));
  for (const p of diffPaths(view, next)) {
    const outer = out.find((e) => isPrefix(e.path, p));
    if (outer) {
      outer.value = clone(getAt(next, outer.path));
      if (same(outer.value, outer.base)) out = out.filter((e) => e !== outer);
      continue;
    }
    out = out.filter((e) => !isPrefix(p, e.path));
    const base = getAt(server, p);
    const value = getAt(next, p);
    if (!same(base, value)) out.push({ path: p, base: clone(base), value: clone(value) });
  }
  return out;
}

/**
 * Sans le changement d'un champ (`path`) : il revient à la valeur du serveur. Les changements de ses
 * sous-champs partent aussi ; un changement qui l'englobe (tout un objet) y reprend la valeur du
 * serveur, et part s'il redevient pareil.
 */
export function revertPath(server: unknown, edits: Edit[], path: Path): Edit[] {
  return edits.flatMap((e) => {
    if (isPrefix(path, e.path)) return [];
    if (!isPrefix(e.path, path)) return [e];
    const holder = { v: clone(e.value) };
    setAt(holder, ['v', ...path.slice(e.path.length)], getAt(server, path));
    return same(holder.v, e.base) ? [] : [{ ...e, value: holder.v }];
  });
}

/** Le chemin `path` (ou un de ses sous-champs, ou ce qui l'englobe) est changé. */
export const touches = (edits: Edit[], path: Path) => edits.some((e) => isPrefix(path, e.path) || isPrefix(e.path, path));

/** Les changements faits ici sur des champs que le serveur a changés depuis (autrement). */
export const conflictsOf = (server: unknown, edits: Edit[]) =>
  edits.filter((e) => {
    const now = getAt(server, e.path);
    return !same(now, e.base) && !same(now, e.value);
  });

/** Ce chemin (exactement) est dans la liste. */
export const hasPath = (list: Path[], path: Path) => list.some((p) => p.length === path.length && isPrefix(p, path));

/** Sans les changements que le serveur a déjà (faits pareil ailleurs, ou enregistrés). */
export const pruneEdits = (server: unknown, edits: Edit[]) => edits.filter((e) => !same(getAt(server, e.path), e.value));

/** Rebase : la valeur du serveur devient la base des changements qui ne sont pas en conflit. */
export const dropConflicts = (server: unknown, edits: Edit[]) => {
  const bad = conflictsOf(server, edits);
  return pruneEdits(server, edits.filter((e) => !bad.includes(e)));
};

/**
 * Les valeurs changées d'un document de réglages (clé → valeur). Revenue à celle du serveur, une
 * clé n'est plus un changement (sinon la barre resterait sur une page pareille au serveur).
 */
export function setValue(edits: Record<string, unknown>, key: string, value: unknown, server: unknown): Record<string, unknown> {
  const out = { ...edits };
  if (same(value, server)) delete out[key];
  else out[key] = value;
  return out;
}

/**
 * Pose l'entrée `key` d'une table où une entrée absente vaut `blank` (les espaces de stockage d'une
 * appli). Revenue à ce qu'en a le serveur, c'est la sienne, absente s'il n'en a pas : une entrée
 * par défaut qu'il n'a pas resterait un changement.
 */
export function putEntry<T>(table: Record<string, T>, key: string, value: T, server: Record<string, T>, blank: T): Record<string, T> {
  const out = { ...table };
  const was = server[key];
  if (!same(value, was ?? blank)) out[key] = value;
  else if (was === undefined) delete out[key];
  else out[key] = clone(was);
  return out;
}
