// Une ressource du serveur lue par une page : chargée, relue quand elle change sur le serveur
// (révision de son domaine, poussée par /api/events ou vue au battement de /api/health) et après
// chaque action de la page elle-même.
import { useCallback, useEffect, useRef } from 'react';
import { toast } from '@strata/ui';
import { api, revOf, useApp } from './api';
import { friendly } from './errors';
import { useJsonState, useMounted } from './poll';

export interface Resource<T> {
  data: T | null;
  /** Relit (et rend la valeur à jour). */
  reload: () => Promise<T>;
  /** Pose une valeur reçue autrement (la réponse d'une écriture). */
  set: (v: T | ((prev: T | null) => T | null)) => void;
  /** La révision de la dernière lecture : à renvoyer en écrivant (409 si le domaine a changé). */
  rev: () => number | undefined;
}

/** La clé des révisions de ces domaines (change quand l'un d'eux change). */
export function useRevs(domain?: string | string[]): string {
  const list = domain === undefined ? [] : Array.isArray(domain) ? domain : [domain];
  return useApp((s) => list.map((d) => s.revs[d] ?? 0).join(','));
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
  // Le domaine a changé sur le serveur (une autre page, un autre administrateur, NMOS…) : relu.
  const revs = useRevs(domain);
  const seen = useRef(revs);
  useEffect(() => {
    if (seen.current === revs) return;
    // Les premières révisions reçues (rien d'avant) : la lecture du chargement suffit.
    const before = seen.current;
    seen.current = revs;
    if (!/^[0,]*$/.test(before) && cur.current) read();
  }, [revs, read]);
  const ms = opts?.ms;
  useEffect(() => {
    if (!path || !ms) return;
    const id = setInterval(() => !document.hidden && read(), ms);
    return () => clearInterval(id);
  }, [path, ms, read]);
  const rev = useCallback(() => (cur.current ? revOf(cur.current) : undefined), []);
  return { data, reload, set: setData as Resource<T>['set'], rev };
}
