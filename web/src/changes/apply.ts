// Enregistrer les changements en attente : chaque document relu, ses conflits cherchés (un champ
// changé ailleurs entre-temps), puis écrit avec la révision lue, dans l'ordre des réglages
// (kinds.ts). Un document refusé reste en attente avec son erreur ; les autres passent.
import { t } from '@strata/ui';
import { applyEdits, conflictsOf, recordEdits, type Edit, type Path } from '../edits';
import { friendly } from '../errors';
import { KINDS, type Read } from './kinds';
import { dropChange, editsOf, idOf, setEdits, usePendingStore, type Change } from './store';

export interface Check {
  read?: Read;
  /** Les champs changés ailleurs entre-temps (leur chemin : une ligne retirée change les rangs). */
  conflicts: Path[];
  error?: string;
}

const isDelete = (e: Edit) => e.path[e.path.length - 1] === '$delete';

/** Relit le document d'un changement et cherche ses conflits. */
export async function check(c: Change): Promise<Check> {
  const k = KINDS[c.kind];
  if (!k) return { conflicts: [], error: t('Unknown setting') };
  try {
    const read = await k.read(c.key);
    const bad = conflictsOf(read.doc, c.edits.filter((e) => !isDelete(e)));
    return { read, conflicts: bad.map((e) => e.path) };
  } catch (e) {
    return { conflicts: [], error: friendly(e) };
  }
}

/** Les vérifications de tous les changements, par `idOf`. */
export async function checkAll(list: Change[]): Promise<Record<string, Check>> {
  const all = await Promise.all(list.map(async (c) => [idOf(c), await check(c)] as const));
  return Object.fromEntries(all);
}

/** Enregistre tout ; rend les erreurs, par `idOf` (vide : tout est passé). */
export async function applyAll(): Promise<Record<string, string>> {
  const list = [...usePendingStore.getState().list].sort((a, b) => (KINDS[a.kind]?.order ?? 999) - (KINDS[b.kind]?.order ?? 999) || a.at - b.at);
  const errors: Record<string, string> = {};
  for (const c of list) {
    const k = KINDS[c.kind];
    if (!k) {
      errors[idOf(c)] = t('Unknown setting');
      continue;
    }
    try {
      if (c.edits.some(isDelete)) {
        if (!k.remove) throw new Error('cannot delete');
        await k.remove(c.key);
      } else {
        const read = await k.read(c.key);
        if (conflictsOf(read.doc, c.edits).length) {
          errors[idOf(c)] = t('Changed elsewhere.');
          continue;
        }
        const doc = applyEdits(read.doc, c.edits);
        await k.write(c.key, doc, read);
        k.after?.(doc);
      }
      dropChange(c.kind, c.key);
    } catch (e) {
      errors[idOf(c)] = friendly(e) || t('Error');
    }
  }
  return errors;
}

/**
 * Un changement en attente fait hors de sa page (« Nouveau flux » du Routage) : le document relu, les
 * changements en attente par-dessus, puis `fn`.
 */
export async function editKind<T>(kind: string, key: string, fn: (d: T) => void, meta: { page?: string; item?: string } = {}) {
  const k = KINDS[kind];
  if (!k) throw new Error('unknown setting');
  const server = (await k.read(key)).doc as T;
  const es = editsOf(kind, key);
  const cur = applyEdits(server, es);
  const next = structuredClone(cur);
  fn(next);
  setEdits(kind, key, recordEdits(server, es, cur, next), meta);
}
