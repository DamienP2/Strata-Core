// Exploitation › Entrées et Sorties : une seule liste de tous les flux du serveur (2110, SDI, NDI, IP,
// mires), filtrée par type (onglets du bas). Chaque ligne a un seul état, celui du graphe du Routage
// (`GET /api/flows/graph`), avec sa cause ; ce qu'elle alimente (une entrée) ou sa source (une
// sortie, choisie ici, tout de suite, « Annuler » 5 s) ; son interrupteur. Un clic ouvre la fenêtre
// du flux : celle de son type, dont la page est montée sans sa liste (flowAsk.ts).
import { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react';
import { AudioLines, ChevronDown, Ellipsis, Layers, LogIn, LogOut, Pin, PinOff, Plus, Settings2, Undo2, Waypoints } from 'lucide-react';
import { Dropdown, Empty, Status, Switch, Table, TableActions, Tabs, Thumb, confirmDialog, openContextMenu, t, tc, toast, type DropOption, type MenuEntry, type StatusTone } from '@strata/ui';
import { ApiError, api } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';
import { usePageVisible } from '../poll';
import { remember } from '../remember';
import { useResource } from '../resource';
import { PageHero } from './PageHero';
import { FLOW_ICON } from './FlowHead';
import { SourceSw } from './FlowBand';
import { featureOn, useFeatures } from './Features';
import { PluginIcon } from './hardware/Dest';
import { useHardware } from './hardware/common';
import { switchHw } from './hardware/store';
import { useRoutingTarget } from './flowLinks';
import { askFlow } from './flowAsk';
import { cleanStreams } from '../changes/kinds';
import { IN_FILTERS, OUT_FILTERS, filterOfKind, listPath, targetOf, thumbOf, type FlowFilterId, type Side, type ThumbLogo } from './nav';
import { fits, indexGraph, routesOf, routingPath, type DestNode, type Graph, type PluginNode, type SourceNode, type St } from './routing/model';

const St2110Page = lazy(() => import('./hardware/St2110').then((m) => ({ default: m.St2110Page })));
const hw = () => import('./hardware/Hardware');
const SdiPage = lazy(() => hw().then((m) => ({ default: m.SdiPage })));
const NdiPage = lazy(() => hw().then((m) => ({ default: m.NdiPage })));
const StreamsPage = lazy(() => import('./Streams').then((m) => ({ default: m.StreamsPage })));
const PatternsPage = lazy(() => import('./Patterns').then((m) => ({ default: m.PatternsPage })));

const EMPTY: Graph = { nodes: [], links: [] };

const ICON: Record<FlowFilterId, typeof LogIn> = { '2110': FLOW_ICON.st2110, sdi: FLOW_ICON.sdi, ndi: FLOW_ICON.ndi, ip: FLOW_ICON.ip, mires: FLOW_ICON.mire };
const FILTER_LABEL = (f: FlowFilterId | 'all') => (f === 'all' ? tc('fem', 'All') : f === 'mires' ? t('Test patterns') : f === '2110' ? '2110' : f.toUpperCase());
/** La fonction (Système › Fonctions) qui montre un type. */
const FEATURE: Partial<Record<FlowFilterId, string>> = { '2110': 'st2110', ndi: 'ndi', ip: 'streams' };

/** Un seul mot par état : une entrée coupée, une sortie arrêtée. */
export function stateWord(s: St, side: Side): string {
  return { active: t('Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: side === 'in' ? t('Cut') : t('Stopped') }[s];
}
const TONE: Record<St, StatusTone> = { active: 'ok', standby: 'off', warming: 'wait', fault: 'err', off: 'off' };

function FlowState({ s, cause, side }: { s: St; cause: string; side: Side }) {
  const word = stateWord(s, side);
  // La cause, sauf quand elle redit l'état (« démarre »).
  const same = (a: string) => a.toLowerCase().replace(/[.…]/g, '').trim();
  return (
    <span className="core-fl-state">
      <Status tone={TONE[s]}>{word}</Status>
      {cause && same(cause) !== same(word) && <small title={cause}>{cause}</small>}
    </span>
  );
}

/** Ce qu'on peut créer, par côté (les connecteurs SDI se règlent dans Système › Cartes vidéo). */
const CREATE: Record<Side, FlowFilterId[]> = { in: ['2110', 'ndi', 'ip', 'mires'], out: ['2110', 'ndi', 'ip'] };

export function FlowListPage({ side, filter }: { side: Side; filter: FlowFilterId | 'all' }) {
  const res = useResource<Graph>('/api/flows/graph', ['outputs', 'sources', 'apps', 'hardware', 'streams', 'patterns'], { ms: 2000 });
  const g = res.data ?? EMPTY;
  const features = useFeatures((s) => s.list);
  // Les interrupteurs des sorties 2110, SDI et NDI passent par les réglages du matériel.
  const hwc = useHardware()?.[0].config;
  const filters = (side === 'in' ? IN_FILTERS : OUT_FILTERS).filter((f) => !FEATURE[f] || featureOn(features, FEATURE[f]!));
  const ix = useMemo(() => indexGraph(g), [g]);
  const routes = useMemo(() => routesOf(g), [g]);
  const rows = useMemo(
    () =>
      side === 'in'
        ? g.nodes.filter((n): n is SourceNode => n.type === 'source' && n.id.startsWith('s:'))
        : g.nodes.filter((n): n is DestNode => n.type === 'destination'),
    [g, side],
  );
  const kindOf = (n: SourceNode | DestNode) => filterOfKind(n.kind);
  const shown = rows.filter((n) => filter === 'all' || kindOf(n) === filter);
  // La page du type montée sans sa liste : celle du filtre, ou celle du dernier flux ouvert.
  const [win, setWin] = useState<FlowFilterId | null>(null);
  const bare = filter !== 'all' ? filter : win;
  useEffect(() => {
    remember(side === 'in' ? 'list.in' : 'list.out', filter);
  }, [side, filter]);
  // Une adresse `…#<flux>` (une alerte, un ancien lien) : sa fenêtre.
  useEffect(() => {
    const h = location.hash.slice(1);
    if (!h || filter === 'all') return;
    let id = h;
    try {
      id = decodeURIComponent(h);
    } catch {
      /* gardée telle quelle */
    }
    askFlow({ filter, side, id });
  }, [filter, side]);

  const open = (n: SourceNode | DestNode) => {
    const to = targetOf(n);
    if (!to) return;
    setWin(to.filter);
    askFlow(to);
  };
  const add = (f: FlowFilterId) => {
    if (f !== filter) navigate(listPath(side, f));
    setWin(f);
    askFlow({ filter: f, side, add: true });
  };
  const addMenu = (e: React.MouseEvent) =>
    openContextMenu(
      e,
      CREATE[side].filter((f) => filters.includes(f)).map((f) => ({ label: FILTER_LABEL(f), icon: (() => { const I = ICON[f]; return <I size={14} />; })(), onClick: () => add(f) })),
    );
  const full = (port: string) => ix.get(port)?.full ?? port;
  const pluginOfPort = (port: string) => g.nodes.find((n): n is PluginNode => n.type === 'plugin' && (n.inputs.some((i) => i.port === port) || n.outputs.some((o) => o.port === port)));

  /** Garder active (une entrée non reliée) ou garder le noir (une sortie sans source). */
  const pin = async (node: string, on: boolean, name: string) => {
    try {
      const r = await api<{ previous: { node: string; keepActive: boolean } }>('PUT', '/api/flows/pin', { node, keepActive: on });
      await res.reload();
      if (r.previous.keepActive !== on)
        toast(name, 'info', {
          icon: on ? <Pin size={14} /> : <PinOff size={14} />,
          action: { label: t('Undo it'), icon: <Undo2 size={13} />, run: () => void api('PUT', '/api/flows/pin', r.previous).then(() => res.reload(), (e) => toast(friendly(e), 'error')) },
        });
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const toRouting = (port: string) => {
    useRoutingTarget.setState({ port });
    navigate(routingPath(port));
  };
  const menu = (e: React.MouseEvent, n: SourceNode | DestNode) => {
    const items: MenuEntry[] = [];
    if (targetOf(n)) items.push({ label: t('Open'), icon: <Settings2 size={14} />, onClick: () => open(n) });
    items.push({ label: t('Routing'), icon: <Waypoints size={14} />, onClick: () => toRouting(n.id) });
    if (n.type === 'source' || n.pinnable)
      items.push({ label: n.keepActive ? t('Do not keep active') : t('Keep active'), icon: n.keepActive ? <PinOff size={14} /> : <Pin size={14} />, onClick: () => void pin(n.id, !n.keepActive, n.label) });
    openContextMenu(e, items);
  };

  const title = side === 'in' ? t('Inputs') : t('Outputs');
  const Icon = side === 'in' ? LogIn : LogOut;
  return (
    <>
      <PageHero
        icon={<Icon size={26} />}
        title={title}
        actions={
          <>
            {side === 'in' && filter === 'ip' && (
              <button type="button" className="st-btn" onClick={() => askFlow({ filter: 'ip', side: 'in', yt: true })}>
                <Settings2 size={14} /> YouTube
              </button>
            )}
            {filter !== 'all' && CREATE[side].includes(filter) ? (
              <button type="button" className="st-btn primary" onClick={() => add(filter)}>
                <Plus size={14} /> {side === 'in' ? t('New input') : t('New output')}
              </button>
            ) : filter === 'all' ? (
              <button type="button" className="st-btn primary" onClick={addMenu}>
                <Plus size={14} /> {side === 'in' ? t('New input') : t('New output')} <ChevronDown size={14} />
              </button>
            ) : null}
          </>
        }
      />
      {res.data && !shown.length ? (
        <div className="core-empty">
          <Empty icon={filter === 'all' ? Icon : ICON[filter]} text={side === 'in' ? t('No input') : t('No output')} />
        </div>
      ) : (
        shown.length > 0 && (
          <Table media="preview" className="core-fl">
            <thead>
              <tr>
                <th className="core-fl-pic" />
                <th>{t('Name')}</th>
                <th className="core-fl-wide">{t('State')}</th>
                <th className="core-fl-wide">{side === 'in' ? t('Destinations') : t('Source')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {shown.map((n) => {
                const pic = thumbOf(n, g, routes, hwc?.flows);
                const can = !!targetOf(n);
                const state = <FlowState s={n.state} cause={n.cause} side={side} />;
                const link =
                  n.type === 'source' ? (
                    <Users port={n.id} routes={routes} name={full} plugin={pluginOfPort} go={toRouting} />
                  ) : (
                    <SourcePick d={n} g={g} ix={ix} routes={routes} reload={() => void res.reload()} />
                  );
                return (
                  <tr key={n.id} className={can ? 'click' : undefined} onClick={() => can && open(n)}>
                    <td className="core-fl-pic">
                      <FlowThumb url={pic.url} icon={logoOf(pic.logo)} on={pic.on} />
                    </td>
                    <td>
                      <div className="core-fl-name">
                        <b>{n.label}</b>
                        {n.type === 'source' && n.name && n.name !== n.label && <small>{n.name}</small>}
                      </div>
                      <div className="core-fl-narrow">
                        {state}
                        <div onClick={(e) => e.stopPropagation()}>{link}</div>
                      </div>
                    </td>
                    <td className="core-fl-wide">{state}</td>
                    <td className="core-fl-wide" onClick={(e) => e.stopPropagation()}>
                      {link}
                    </td>
                    <td className="act" onClick={(e) => e.stopPropagation()}>
                      <TableActions>
                        {n.type === 'source' ? <SourceSw k={n.key} /> : <DestSw d={n} reload={() => void res.reload()} />}
                        <button type="button" className="st-icon-btn ghost small" aria-label={t('More')} onClick={(e) => menu(e, n)}>
                          <Ellipsis size={15} />
                        </button>
                      </TableActions>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </Table>
        )
      )}
      <Tabs
        pos="bottom"
        bar
        label={t('Type')}
        items={[{ id: 'all' as const, label: tc('fem', 'All'), count: rows.length }, ...filters.map((f) => ({ id: f, label: FILTER_LABEL(f), count: rows.filter((n) => kindOf(n) === f).length }))]}
        value={filter}
        onChange={(v) => navigate(listPath(side, v))}
      />
      {bare && (
        <Suspense fallback={null}>
          <Bare filter={bare} side={side} />
        </Suspense>
      )}
    </>
  );
}

// ---------- Les vignettes ----------

/** Le logo de chaque type, sur une vignette sans image. */
function logoOf(k: ThumbLogo): typeof LogIn {
  return k === 'audio' ? AudioLines : k === 'mxl' ? Layers : k ? ICON[k] : LogIn;
}

/** Une image toutes les 3 s, seulement visible (la ligne à l'écran, l'onglet affiché). */
function FlowThumb({ url, icon, on }: { url: string | null; icon: typeof LogIn; on: boolean }) {
  const box = useRef<HTMLSpanElement>(null);
  const [seen, setSeen] = useState(false);
  const visible = usePageVisible();
  const [img, setImg] = useState<string | null>(null);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setSeen(e.isIntersecting));
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => {
    if (!url) setImg(null);
    if (!url || !seen || !visible) return;
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const im = new Image();
    const load = () => {
      const u = `${url}&n=${Date.now()}`;
      im.onload = () => {
        if (gone) return;
        setImg(u);
        timer = setTimeout(load, 3000);
      };
      // Pas (encore) d'image : le logo, et un nouvel essai plus tard.
      im.onerror = () => {
        if (gone) return;
        setImg(null);
        timer = setTimeout(load, 10000);
      };
      im.src = u;
    };
    load();
    return () => {
      gone = true;
      clearTimeout(timer);
      im.onload = im.onerror = null;
      im.src = '';
    };
  }, [url, seen, visible]);
  return (
    <span ref={box} className="core-fl-thumb">
      <Thumb big src={url ? img : null} icon={icon} on={on} />
    </span>
  );
}

/** La page d'un type, sans sa liste : ses fenêtres seulement. */
function Bare({ filter, side }: { filter: FlowFilterId; side: Side }) {
  if (filter === '2110') return <St2110Page only={side === 'in' ? 'input' : 'output'} bare />;
  if (filter === 'sdi') return <SdiPage only={side === 'in' ? 'inputs' : 'outputs'} bare />;
  if (filter === 'ndi') return <NdiPage only={side === 'in' ? 'sources' : 'destinations'} bare />;
  if (filter === 'ip') return <StreamsPage only={side === 'in' ? 'sources' : 'destinations'} bare />;
  return side === 'in' ? <PatternsPage bare /> : null;
}

/** Ce qu'alimente une entrée : des liens vers le Routage. */
function Users({ port, routes, name, plugin, go }: { port: string; routes: Record<string, string>; name: (p: string) => string; plugin: (p: string) => PluginNode | undefined; go: (p: string) => void }) {
  const list = Object.keys(routes).filter((to) => routes[to] === port);
  if (!list.length) return <span className="st-muted">—</span>;
  return (
    <span className="core-fl-users">
      {list.map((to) => {
        const p = plugin(to);
        return (
          <a key={to} href={routingPath(port)} onClick={(e) => (e.preventDefault(), go(port))}>
            {p && <PluginIcon icon={p.icon} size={13} />}
            {name(to)}
          </a>
        );
      })}
    </span>
  );
}

/** La source d'une sortie : choisie ici, appliquée tout de suite (comme dans le Routage). */
function SourcePick({ d, g, ix, routes, reload }: { d: DestNode; g: Graph; ix: ReturnType<typeof indexGraph>; routes: Record<string, string>; reload: () => void }) {
  const [over, setOver] = useState<string | null>(null);
  const cur = over ?? routes[d.id] ?? '';
  const options: DropOption[] = [{ value: '', label: '—' }];
  for (const n of g.nodes) {
    if (n.type === 'source' && n.id.startsWith('s:') && fits(ix, n.id, d.id)) options.push({ value: n.id, label: n.label, group: FILTER_LABEL(filterOfKind(n.kind) ?? 'all') });
    if (n.type === 'plugin')
      for (const o of n.outputs)
        if (fits(ix, o.port, d.id)) options.push({ value: o.port, label: `${n.label} · ${o.name}`, group: t('Plugins'), icon: <PluginIcon icon={n.icon} size={13} /> });
  }
  if (cur && !options.some((o) => o.value === cur)) options.push({ value: cur, label: ix.get(cur)?.full ?? cur });
  const name = (p: string) => ix.get(p)?.full ?? p;
  const post = async (from: string, force = false): Promise<{ to: string; from: string } | null> => {
    try {
      const r = await api<{ previous: { to: string; from: string } }>('POST', '/api/flows/link', { to: d.id, from, force });
      return r.previous;
    } catch (e) {
      if (e instanceof ApiError && e.status === 409 && !force) {
        const ok = await confirmDialog({ title: t('{name} is in use', { name: d.label }), message: t('Take it anyway?'), confirm: t('Take it'), danger: true });
        return ok ? post(from, true) : null;
      }
      throw e;
    }
  };
  const pick = async (from: string) => {
    const was = routes[d.id] ?? '';
    if (from === was) return;
    if (was && from && d.state === 'active') {
      const ok = await confirmDialog({ title: t('{name} sends {source}', { name: d.label, source: name(was) }), message: t('Replace it with {source}?', { source: name(from) }), confirm: t('Replace') });
      if (!ok) return;
    }
    setOver(from);
    try {
      const prev = await post(from);
      if (prev && prev.from !== from)
        toast(from ? `${d.label} ← ${name(from)}` : t('{name}: no source', { name: d.label }), 'info', {
          icon: <Waypoints size={14} />,
          action: { label: t('Undo it'), icon: <Undo2 size={13} />, run: () => void api('POST', '/api/flows/link', { ...prev, force: true }).then(reload, (e) => toast(friendly(e), 'error')) },
        });
    } catch (e) {
      toast(friendly(e), 'error');
    }
    reload();
    setOver(null);
  };
  return (
    <span className="core-fl-src">
      <Dropdown value={cur} options={options} onChange={(v) => void pick(v)} />
    </span>
  );
}

/** L'interrupteur d'une sortie, quel que soit son type. */
function DestSw({ d, reload }: { d: DestNode; reload: () => void }) {
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState<boolean | null>(null);
  const on = over ?? d.enabled;
  const set = async (v: boolean) => {
    setBusy(true);
    setOver(v);
    try {
      await switchDest(d, v);
    } catch (e) {
      toast(friendly(e), 'error');
    }
    reload();
    setOver(null);
    setBusy(false);
  };
  return <Switch checked={on} disabled={busy} onChange={(v) => void set(v)} title={on ? t('On air') : t('Stopped')} />;
}

/** Allume ou arrête une sortie : le matériel (2110, SDI, NDI) ou les flux réseau (IP). */
async function switchDest(d: DestNode, on: boolean) {
  const id = d.dest;
  if (d.kind === '2110' && id.startsWith('2110:')) {
    const g = id.slice(5);
    return switchHw('flow', g, on, (x) => void x.flows.forEach((f) => (f.group || f.id) === g && f.direction === 'output' && (f.enabled = on)));
  }
  if (d.kind === 'sdi' && id.startsWith('sdi:')) {
    const [card, n] = id.slice(4).split('/');
    return switchHw('sdi', `${card}/${n}`, on, (x) => {
      const k = x.cards.find((c) => c.id === card)?.connectors[Number(n) - 1];
      if (k) k.off = !on;
    });
  }
  if (d.kind === 'ndi' && id.startsWith('ndi:')) {
    const o = id.slice(4);
    return switchHw('ndi', o, on, (x) => void (x.ndiOutputs ?? []).forEach((y) => y.id === o && (y.enabled = on)));
  }
  // IP : les réglages des flux réseau, relus puis renvoyés avec cette sortie changée.
  const cur = await api<{ inputs: unknown[]; outputs: { id: string; enabled: boolean }[]; youtube?: unknown }>('GET', '/api/streams');
  await api('PUT', '/api/streams', cleanStreams({ ...cur, outputs: cur.outputs.map((o) => (o.id === id ? { ...o, enabled: on } : o)) } as never));
}
