// Une ressource du serveur lue par une page : chargée, relue quand elle change sur le serveur
// (révision de son domaine, poussée par /api/events ou vue au battement de /api/health) et après
// chaque action de la page elle-même.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from '@strata/ui';
import { ApiError, api, revOf, useApp } from './api';
import { friendly } from './errors';
import { inOrder } from './order';
import { useJsonState, useMounted } from './poll';

export interface Resource<T> {
  data: T | null;
  /** Ce qu'a répondu la dernière lecture, si elle a échoué. */
  error: string | null;
  /** Relit (et rend la valeur à jour). */
  reload: () => Promise<T>;
  /** Pose une valeur reçue autrement (la réponse d'une écriture). */
  set: (v: T | ((prev: T | null) => T | null)) => void;
  /** La révision de la valeur affichée : à renvoyer en écrivant (409 si le domaine a changé). */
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
  const [failed, setFailed] = useState<{ why: string; retry: boolean } | null>(null);
  const mounted = useMounted();
  const cur = useRef(path);
  cur.current = path;
  const quiet = useRef(opts?.quiet);
  quiet.current = opts?.quiet;
  const first = useRef(true);
  const turn = useMemo(inOrder, []);
  // La dernière valeur prise et sa révision ; `flying` : les lectures en cours.
  const taken = useRef<{ v: T | null; rev?: number }>({ v: null });
  const flying = useRef(0);
  const reload = useCallback(async () => {
    const p = cur.current;
    if (!p) throw new Error('nothing to read');
    const mine = turn();
    const before = taken.current;
    flying.current++;
    try {
      const v = await api<T>('GET', p);
      const rev = revOf(p);
      if (!mounted() || cur.current !== p) return v;
      // Arrivée après une lecture partie plus tard : c'est celle-là qui compte.
      if (!mine()) return taken.current.v ?? v;
      taken.current = { v, rev };
      setData(v);
      setFailed(null);
      return v;
    } catch (e) {
      const why = friendly(e);
      // Refusée (4xx) : la relire tout de suite donnerait la même réponse.
      const retry = !(e instanceof ApiError && e.status >= 400 && e.status < 500);
      if (mounted() && cur.current === p && taken.current === before) setFailed((x) => (x?.why === why && x.retry === retry ? x : { why, retry }));
      throw e;
    } finally {
      flying.current--;
    }
  }, [mounted, setData, turn]);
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
    taken.current = { v: null };
    setData(null);
    setFailed(null);
    if (path) read();
  }, [path]); // eslint-disable-line react-hooks/exhaustive-deps
  // Rien n'a encore pu être lu (le serveur redémarre) : redemandé jusqu'à une réponse.
  const again = !!path && data === null && !!failed?.retry;
  useEffect(() => {
    if (!again) return;
    const id = setInterval(() => !document.hidden && !flying.current && read(), 3000);
    return () => clearInterval(id);
  }, [again, path, read]);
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
  const set = useCallback<Resource<T>['set']>(
    (v) => {
      // Une lecture partie avant ne la remplace plus ; s'il y en avait une, elle est refaite.
      turn()();
      const next = typeof v === 'function' ? (v as (prev: T | null) => T | null)(taken.current.v) : v;
      taken.current = { ...taken.current, v: next };
      setData(next);
      if (flying.current) read();
    },
    [setData, turn, read],
  );
  const rev = useCallback(() => (cur.current ? taken.current.rev : undefined), []);
  return { data, error: failed?.why ?? null, reload, set, rev };
}
