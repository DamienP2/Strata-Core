// Flux › Routage : le graphe (lu, suivi) et les gestes (relier, couper, allumer, annuler).
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { create } from 'zustand';
import { ArrowRight, Power, PowerOff, Undo2, Unlink } from 'lucide-react';
import { confirmDialog, openContextMenu, t, toast, type MenuEntry } from '@strata/ui';
import { api, ApiError } from '../../api';
import { friendly } from '../../errors';
import { useResource } from '../../resource';
import { useGraphFrom } from '../flowState';
import { alreadyIn, cutsOf, indexGraph, livePlugins, overlay, routesOf, undoOf, type DestNode, type GLink, type GNode, type Graph, type LinkBody, type Previous, type Routes, type SourceNode, type St } from './model';

const EMPTY: Graph = { nodes: [], links: [] };

/** Un lien fait depuis une fenêtre (« Tout relier ») : le tableau derrière se relit aussitôt. */
const useChanged = create<{ n: number }>(() => ({ n: 0 }));

export function useModel() {
  const res = useResource<Graph>('/api/flows/graph', ['outputs', 'sources', 'apps', 'hardware', 'streams', 'patterns'], { ms: 2000 });
  useGraphFrom(res.data);
  const changed = useChanged((s) => s.n);
  const seen = useRef(changed);
  useEffect(() => {
    if (seen.current === changed) return;
    seen.current = changed;
    res.reload().catch(() => undefined);
  }, [changed]); // eslint-disable-line react-hooks/exhaustive-deps
  const g = res.data ?? EMPTY;
  const [pending, setPending] = useState<Routes>({});
  const ix = useMemo(() => indexGraph(g), [g]);
  const nodes = useMemo(() => new Map<string, GNode>(g.nodes.map((n) => [n.id, n])), [g]);
  const server = useMemo(() => routesOf(g), [g]);
  const routes = useMemo(() => overlay(server, pending), [server, pending]);
  const readers = useMemo(() => g.links.filter((l) => l.kind === 'reader'), [g]);
  const linkBy = useMemo(() => new Map<string, GLink>(g.links.filter((l) => l.kind !== 'reader').map((l) => [l.to, l])), [g]);
  const sources = useMemo(() => g.nodes.filter((n): n is SourceNode => n.type === 'source'), [g]);
  const plugins = useMemo(() => livePlugins(g), [g]);
  const dests = useMemo(() => g.nodes.filter((n): n is DestNode => n.type === 'destination'), [g]);
  const used = useMemo(() => {
    const m = new Map<string, string[]>();
    for (const [to, from] of Object.entries(routes)) m.set(from, [...(m.get(from) ?? []), to]);
    for (const r of readers) m.set(r.from, [...(m.get(r.from) ?? []), r.to]);
    return m;
  }, [routes, readers]);

  const usersOf = (p: string) => used.get(p) ?? [];
  const linked = (p: string) => !!routes[p] || used.has(p);
  const full = (p: string): string => {
    if (!p) return '—';
    if (p.startsWith('?:')) return p.slice(2);
    const P = ix.get(p);
    if (P) return P.full;
    const n = nodes.get(p);
    return n ? n.label : p;
  };
  /** L'état du nœud d'un port. */
  const stOf = (p: string): St => {
    const n = nodes.get(ix.get(p)?.node ?? p);
    return n ? n.state : 'fault';
  };
  /** L'état d'un lien : le serveur ; pas encore relu, en préchauffe. */
  const linkSt = (to: string): St => (to in pending ? 'warming' : (linkBy.get(to)?.state ?? 'active'));

  const refresh = async (keys: string[]) => {
    try {
      await res.reload();
    } catch {
      /* relu au tour suivant */
    }
    setPending((p) => Object.fromEntries(Object.entries(p).filter(([k]) => !keys.includes(k))));
    seen.current = useChanged.getState().n + 1;
    useChanged.setState({ n: seen.current });
  };

  /** Un lien ; 409 (un plugin s'en sert) : forcer, demandé d'abord. Rend l'état d'avant (null : abandonné). */
  const post = async (b: LinkBody): Promise<Previous | null> => {
    try {
      const r = await api<{ ok: boolean; previous: Previous }>('POST', '/api/flows/link', { to: b.to, from: b.from, force: !!b.force, ...(b.enabled !== undefined ? { enabled: b.enabled } : {}) });
      return r.previous;
    } catch (e) {
      if (e instanceof ApiError && e.status === 409 && !b.force) {
        const why = friendly(e);
        const ok = await confirmDialog({ title: t('{name} is in use', { name: full(b.to) }), message: `${why && why !== 'busy' ? `${why}. ` : ''}${t('Take it anyway?')}`, confirm: t('Take it'), danger: true });
        return ok ? post({ ...b, force: true }) : null;
      }
      throw e;
    }
  };

  /** Envoie ces liens tout de suite (vus aussitôt, en préchauffe), puis « Annuler » pendant 5 s. */
  const apply = async (bodies: LinkBody[], text: string, icon: ReactNode) => {
    const keys = bodies.map((b) => b.to);
    setPending((p) => ({ ...p, ...Object.fromEntries(bodies.map((b) => [b.to, b.from])) }));
    const done: Previous[] = [];
    // Un refus n'arrête pas les autres ; la même cause n'est dite qu'une fois.
    const failed = new Set<string>();
    for (const b of bodies) {
      try {
        const prev = await post(b);
        if (prev && prev.from !== b.from) done.push(prev);
      } catch (e) {
        failed.add(friendly(e));
      }
    }
    failed.forEach((x) => toast(x, 'error'));
    await refresh(keys);
    if (done.length) toast(text, 'info', { icon, action: { label: t('Undo it'), icon: <Undo2 size={13} />, run: () => void undo(done) } });
  };

  const undo = async (done: Previous[]) => {
    const bodies = undoOf(done);
    setPending((p) => ({ ...p, ...Object.fromEntries(bodies.map((b) => [b.to, b.from])) }));
    try {
      for (const b of bodies) await post(b);
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await refresh(bodies.map((b) => b.to));
  };

  /** Un plugin se sert de ce port (son entrée enregistre, sa sortie est à l'antenne) : le prendre
   * est demandé d'abord, puis envoyé forcé (sinon le serveur refuse : 409, demandé alors). */
  const inUse = (to: string) => !!ix.get(to)?.busy || (linkBy.get(to)?.kind === 'plugin' && linkBy.get(to)?.state === 'active');
  const takeUsed = async (tos: string[]): Promise<boolean | null> => {
    const used = tos.filter(inUse);
    if (!used.length) return false;
    const ok = await confirmDialog({ title: t('{name} is in use', { name: used.map(full).join(', ') }), message: t('Take it anyway?'), confirm: t('Take it'), danger: true });
    return ok ? true : null;
  };

  /** Relie `to` à `from` ; déjà alimenté : remplacer, demandé d'abord ; piloté par NMOS : aussi. */
  const link = async (to: string, from: string) => {
    const was = routes[to];
    if (was === from || alreadyIn(ix, routes, to, from)) return;
    const d = nodes.get(to);
    if (was) {
      const ok = await confirmDialog({
        title: t('{dest} already receives {source}', { dest: full(to), source: full(was) }),
        message: t('Replace with {source}?', { source: full(from) }),
        confirm: t('Replace'),
        cancel: t('Cancel'),
      });
      if (!ok) return;
    } else if (d?.type === 'destination' && d.nmos) {
      if (!(await confirmDialog({ title: t('{dest} is driven by NMOS', { dest: full(to) }), message: t('Link anyway?'), confirm: t('Link it') }))) return;
    }
    const force = await takeUsed([to]);
    if (force === null) return;
    await apply([{ to, from, force }], `${full(from)} → ${full(to)}`, <ArrowRight size={14} />);
  };
  /** Plusieurs liens d'un coup, vers des entrées libres : un seul « Annuler ». */
  const linkMany = (bodies: LinkBody[], text: string) => apply(bodies, text, <ArrowRight size={14} />);
  const connect = (a: string, b: string) => {
    const A = ix.get(a);
    if (A) void (A.emits ? link(b, a) : link(a, b));
  };
  const cut = async (to: string) => {
    if (!routes[to]) return;
    const force = await takeUsed([to]);
    if (force !== null) await apply([{ to, from: '', force }], `${full(routes[to])} → ${full(to)}`, <Unlink size={14} />);
  };
  const cutAll = async (ports: string[], name: string, among: Routes = routes) => {
    const tos = cutsOf(among, ports);
    if (!tos.length) return;
    const force = await takeUsed(tos);
    if (force !== null) await apply(tos.map((to) => ({ to, from: '', force })), name, <Unlink size={14} />);
  };
  /** Une destination qu'on active ou désactive ici, reliée ou non (pas réservée à un plugin, qui la
   * lance lui-même). */
  const switchable = (to: string) => {
    const d = nodes.get(to);
    return d?.type === 'destination' && !d.held;
  };
  /** Active ou désactive une destination, le lien gardé ; « Annuler » aussi. */
  const enable = async (to: string, on: boolean) => {
    const put = (enabled: boolean) => api<{ previous: { node: string; enabled: boolean } }>('PUT', '/api/flows/enable', { node: to, enabled });
    try {
      const r = await put(on);
      await refresh([]);
      if (r.previous.enabled !== on)
        toast(full(to), 'info', {
          icon: on ? <Power size={14} /> : <PowerOff size={14} />,
          action: { label: t('Undo it'), icon: <Undo2 size={13} />, run: () => void put(r.previous.enabled).then(() => refresh([]), (e) => toast(friendly(e), 'error')) },
        });
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  /** Le petit menu d'un lien vers une destination : l'activer ou la désactiver, le couper. */
  const linkMenu = (e: Parameters<typeof openContextMenu>[0], to: string) => {
    const from = routes[to];
    if (!from) return;
    const d = nodes.get(to);
    const items: MenuEntry[] = [{ note: `${full(from)} → ${full(to)}` }];
    if (switchable(to) && d?.type === 'destination')
      items.push(d.enabled ? { label: t('Turn off'), icon: <PowerOff size={14} />, onClick: () => void enable(to, false) } : { label: t('Turn on'), icon: <Power size={14} />, onClick: () => void enable(to, true) });
    items.push({ label: t('Cut it'), icon: <Unlink size={14} />, onClick: () => void cut(to) });
    openContextMenu(e, items);
  };
  return { loaded: !!res.data, g, ix, nodes, routes, readers, sources, plugins, dests, usersOf, linked, full, stOf, linkSt, link, linkMany, connect, cut, cutAll, switchable, enable, linkMenu };
}

export type Model = ReturnType<typeof useModel>;
