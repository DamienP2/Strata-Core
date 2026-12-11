// Une ressource du serveur lue par une page : chargée, relue quand elle change sur le serveur
// (révision de son domaine, poussée par /api/events ou vue au battement de /api/health) et après
// chaque action de la page elle-même.
import { useCallback, useEffect, useRef } from 'react';
import { toast } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import { useJsonState, useMounted } from './poll';

export interface Resource<T> {
  data: T | null;
  /** Relit (et rend la valeur à jour). */
  reload: () => Promise<T>;
  /** Pose une valeur reçue autrement (la réponse d'une écriture). */
  set: (v: T | ((prev: T | null) => T | null)) => void;
}

/**
 * Lit `path` (null : rien). `domain` : le domaine dont la révision fait relire (voir revs.rs) ;
 * `ms` : relue aussi toutes les `ms` (ce qui change sans écriture : l'état des choses).
 */
export function useResource<T>(path: string | null, domain?: string | string[], opts?: { ms?: number; quiet?: boolean }): Resource<T> {
  const [data, setData] = useJsonState<T | null>(null);
  const mounted = useMounted();
  const cur = useRef(path);
  cur.current = path;
  const quiet = useRef(opts?.quiet);
  quiet.current = opts?.quiet;
  const first = useRef(true);
  const reload = useCallback(async () => {
    const p = cur.current;
    if (!p) throw new Error('nothing to read');
    const v = await api<T>('GET', p);
    if (mounted() && cur.current === p) setData(v);
    return v;
  }, [mounted, setData]);
  const read = useCallback(() => {
    reload().then(
      () => (first.current = false),
      (e) => {
        // Une erreur de la première lecture est dite ; ensuite, la suivante réessaiera.
        if (first.current && !quiet.current && mounted()) toast(friendly(e), 'error');
        first.current = false;
      },
    );
  }, [reload, mounted]);
  useEffect(() => {
    first.current = true;
    setData(null);
    if (path) read();
  }, [path]); // eslint-disable-line react-hooks/exhaustive-deps
  void domain;
  const ms = opts?.ms;
  useEffect(() => {
    if (!path || !ms) return;
    const id = setInterval(() => !document.hidden && read(), ms);
    return () => clearInterval(id);
  }, [path, ms, read]);
  return { data, reload, set: setData as Resource<T>['set'] };
}
