// Les formulaires : la copie locale ne garde que les champs changés ici (avec la valeur du serveur
// au moment du changement) ; tout le reste suit le serveur. En enregistrant : relu, puis envoyé
// = serveur + changements. Un champ changé ici ET ailleurs : conflit, rien n'est écrasé.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { t } from '@strata/ui';
import { ApiError } from './api';
import { friendly } from './errors';
import { applyEdits, conflictsOf, dropConflicts, pruneEdits, recordEdits, type Edit } from './edits';

export * from './edits';

export interface DraftOptions<T> {
  /** Relit la ressource (et la met à jour là où elle est gardée) ; rend la valeur à jour. */
  read: () => Promise<T>;
  /** Envoie le tout (serveur à jour + changements). */
  write: (body: T) => Promise<unknown>;
  /** Après un enregistrement réussi. */
  done?: () => void;
}

export interface Draft<T> {
  /** Ce qu'on affiche : le serveur et les changements d'ici. */
  view: T | null;
  dirty: boolean;
  conflict: boolean;
  saving: boolean;
  error: string | null;
  /** Change la copie (sur un clone de ce qui est affiché). */
  edit: (fn: (d: T) => void) => void;
  /** Change quelques champs du premier niveau. */
  set: (patch: Partial<T>) => void;
  discard: () => void;
  save: () => Promise<boolean>;
  /** Les props de la barre d'enregistrement. */
  bar: { dirty: boolean; saving: boolean; error: string | null; conflict: boolean; onSave: () => void; onDiscard: () => void; onReload: () => void };
}

/** Un formulaire sur `server` (null tant qu'il n'est pas lu). */
export function useDraft<T>(server: T | null, opts: DraftOptions<T>): Draft<T> {
  const [edits, setEdits] = useState<Edit[]>([]);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [stale, setStale] = useState(false);
  const o = useRef(opts);
  o.current = opts;
  const view = useMemo(() => (server == null ? null : edits.length ? applyEdits(server, edits) : server), [server, edits]);
  const serverRef = useRef(server);
  serverRef.current = server;
  // Le serveur a pris ce qui était changé ici (enregistré, ou fait pareil ailleurs) : plus un changement.
  useEffect(() => {
    if (server != null) setEdits((es) => (es.length ? pruneEdits(server, es) : es));
  }, [server]);
  const conflict = stale || (server != null && conflictsOf(server, edits).length > 0);
  const edit = useCallback((fn: (d: T) => void) => {
    const server = serverRef.current;
    if (server == null) return;
    // Sur l'état le plus récent (deux changements de suite ne s'effacent pas).
    setEdits((es) => {
      const cur = applyEdits(server, es);
      const next = structuredClone(cur);
      fn(next);
      return recordEdits(server, es, cur, next);
    });
    setError(null);
  }, []);
  const set = useCallback((patch: Partial<T>) => edit((d) => Object.assign(d as object, patch)), [edit]);
  const discard = useCallback(() => {
    setEdits([]);
    setError(null);
    setStale(false);
  }, []);
  const reload = useCallback(async () => {
    setStale(false);
    setError(null);
    try {
      const fresh = await o.current.read();
      setEdits((es) => dropConflicts(fresh, es));
    } catch (e) {
      setError(friendly(e));
    }
  }, []);
  const editsRef = useRef(edits);
  editsRef.current = edits;
  const save = useCallback(async () => {
    setSaving(true);
    setError(null);
    try {
      const fresh = await o.current.read();
      const es = editsRef.current;
      if (conflictsOf(fresh, es).length) {
        setStale(true);
        return false;
      }
      await o.current.write(applyEdits(fresh, es));
      setEdits([]);
      setStale(false);
      try {
        await o.current.read();
      } catch {
        /* relu au prochain changement */
      }
      o.current.done?.();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) setStale(true);
      else setError(friendly(e) || t('Error'));
      return false;
    } finally {
      setSaving(false);
    }
  }, []);
  const dirty = edits.length > 0;
  return {
    view,
    dirty,
    conflict,
    saving,
    error,
    edit,
    set,
    discard,
    save,
    bar: { dirty, saving, error, conflict, onSave: () => void save(), onDiscard: discard, onReload: () => void reload() },
  };
}
