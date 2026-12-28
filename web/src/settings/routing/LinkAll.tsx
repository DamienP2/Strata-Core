// « Tout relier » : les liens à faire vers un plugin se montrent dans le tableau lui-même, en
// pointillé comme un lien qui démarre. Un clic sur un port ou sur un lien en retire ou en remet un, les
// types en bas en gardent un seul ; « Relier » les fait d'un coup (un seul « Annuler »), Échap sort.
// Rien n'est remplacé : une entrée libre chacune, ou une entrée créée par source.
import { useEffect, useMemo } from 'react';
import { ArrowRight, Waypoints } from 'lucide-react';
import { create } from 'zustand';
import { openContextMenu, t, Tabs, tn, toast } from '@strata/ui';
import { PluginIcon } from '../hardware/Dest';
import type { View } from './columns';
import { APP_KIND, KIND_LABEL, kindsOf, linkPlan, planned, scopeTo, SRC_KINDS, unlinkedSources, type PluginNode } from './model';
import type { Model } from './useModel';

/** Le plugin visé (ou l'un de ses blocs : la carte `p:…`) et les sources choisies (null : toutes celles qui ont une place). */
const useAll = create<{ plugin: string | null; pick: string[] | null; kind: string }>(() => ({ plugin: null, pick: null, kind: 'all' }));
const stop = () => useAll.setState({ plugin: null, pick: null, kind: 'all' });
const start = (plugin: string) => useAll.setState({ plugin, pick: null, kind: 'all' });

/** Le bouton ; `targets` : les plugins à choisir (Flux › Routage), sinon `plugin`. */
export function LinkAllButton({ plugin, targets }: { plugin?: string; targets?: PluginNode[] }) {
  const on = useAll((s) => !!s.plugin);
  const open = (e: React.MouseEvent) => {
    if (plugin) return start(plugin);
    const list = (targets ?? []).filter((p) => p.inputs.some((i) => !i.locked));
    if (!list.length) return toast(t('No free input'), 'info');
    openContextMenu(e, list.map((p) => ({ label: p.label, icon: <PluginIcon icon={p.icon} />, onClick: () => start(p.id) })));
  };
  return (
    <button type="button" className="st-btn sm" disabled={on} onClick={open}>
      <Waypoints size={13} /> {t('Link all')}
    </button>
  );
}

export interface LinkAll {
  /** Le graphe avec les liens à faire. */
  m: Model;
  plugin: PluginNode;
  kinds: { id: string; n: number }[];
  kind: string;
  n: number;
  setKind: (k: string) => void;
  /** Retire ou remet la source de ce port. */
  toggle: (port: string) => void;
  go: () => void;
}

/** Les liens à faire, quand « Tout relier » est ouvert (sinon null). `only` : la page d'un plugin. */
export function useLinkAll(m: Model, only?: string): LinkAll | null {
  const { plugin, pick, kind } = useAll();
  const p = plugin ? m.plugins.find((x) => (x.id === plugin || x.plugin === plugin) && (!only || only === x.id || only === x.plugin)) : undefined;
  const x = useMemo(() => {
    if (!p) return null;
    const list = unlinkedSources(m.ix, scopeTo(m, p.plugin, p.block));
    const ids = kindsOf(list, SRC_KINDS).flatMap((k) => list.filter((s) => s.kind === k));
    const wanted = ids.filter((s) => (pick ? pick.includes(s.id) : kind === 'all' || s.kind === kind)).map((s) => s.id);
    const plan = linkPlan(m.ix, m.routes, p, wanted);
    return { ids, plan, ...planned(m, p, plan) };
  }, [m.ix, m.routes, m.plugins, p, pick, kind]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => stop, []);
  // Rien à relier : le dire, sans rien ouvrir.
  const none = !x || !p ? '' : !x.ids.length ? t('No source left to link') : !x.plan.length && !pick && kind === 'all' ? t('No free input') : '';
  useEffect(() => {
    if (!none) return;
    toast(none, 'info');
    stop();
  }, [none]);
  const on = !!x && !none;
  useEffect(() => {
    if (!on) return;
    const key = (e: KeyboardEvent) => e.key === 'Escape' && !document.querySelector('.st-modal-back, .st-menu') && stop();
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  }, [on]);
  if (!x || !p || none) return null;

  const now = x.plan.map((l) => l.from);
  const toggle = (port: string) => {
    const from = x.from.get(port) ?? port;
    if (now.includes(from)) return useAll.setState({ pick: now.filter((f) => f !== from) });
    if (!x.ids.some((s) => s.id === from)) return;
    if (!linkPlan(m.ix, m.routes, p, [...now, from]).some((l) => l.from === from)) return toast(t('No free input'), 'info');
    useAll.setState({ pick: [...now, from] });
  };
  const usersOf = (id: string) => [...Object.keys(x.routes).filter((to) => x.routes[to] === id), ...m.readers.filter((r) => r.from === id).map((r) => r.to)];
  return {
    m: {
      ...m,
      ix: x.ix,
      plugins: x.plugins,
      routes: x.routes,
      usersOf,
      linked: (id) => !!x.routes[id] || usersOf(id).length > 0,
      full: (id) => x.ix.get(id)?.full ?? m.full(id),
      linkSt: (to) => (x.from.has(to) ? 'warming' : m.linkSt(to)),
      link: async (_, from) => void toggle(from),
      connect: () => undefined,
      linkMenu: (_, to) => toggle(to),
    },
    plugin: p,
    kinds: [{ id: 'all', n: x.ids.length }, ...kindsOf(x.ids, SRC_KINDS).map((k) => ({ id: k, n: x.ids.filter((s) => s.kind === k).length }))],
    kind,
    n: x.plan.length,
    setKind: (k) => useAll.setState({ kind: k, pick: null }),
    toggle,
    go: () => {
      stop();
      void m.linkMany(x.plan, `${tn(x.plan.length, '{n} source', '{n} sources')} → ${p.label}`);
    },
  };
}

/** Le tableau pendant « Tout relier » : un clic sur un port retire ou remet son lien. */
export const allView = (v: View, all: LinkAll | null): View => (all ? { ...v, onPort: all.toggle, onPortDown: () => undefined } : v);

/** La barre du bas, à la place de la légende : les types, puis Annuler et Relier. */
export function LinkAllBar({ all }: { all: LinkAll }) {
  return (
    <div className="rt-foot">
      <div className="rt-fg">
        <Tabs pos="bottom" label={t('Sources')} value={all.kind} onChange={all.setKind} items={all.kinds.map((k) => ({ id: k.id, label: k.id === 'all' ? t('All') : k.id === APP_KIND ? t('Plugins') : (KIND_LABEL[k.id] ?? k.id), count: k.n }))} />
      </div>
      <div className="rt-fg rt-go">
        <button type="button" className="st-btn small ghost" onClick={stop}>
          {t('Cancel')}
        </button>
        <button type="button" className="st-btn small primary" disabled={!all.n} onClick={all.go}>
          <ArrowRight size={14} /> {tn(all.n, 'Link {n} source', 'Link {n} sources')}
        </button>
      </div>
    </div>
  );
}
