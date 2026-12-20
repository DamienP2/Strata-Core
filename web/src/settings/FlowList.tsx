// Exploitation › Entrées, Sorties et Générateur de signaux : une seule liste des flux du serveur
// (2110, SDI, NDI, IP ; les mires dans le Générateur), filtrée par type (onglets du bas). Chaque ligne a un seul état, celui du graphe du Routage
// (`GET /api/flows/graph`), en point collé au nom, sa cause en infobulle ; son type ; ce qu'elle alimente (une entrée) ou sa source (une
// sortie), en lecture : un lien vers le Routage, seul endroit où l'on relie ; son interrupteur. Un clic ouvre la fenêtre
// du flux : celle de son type, dont la page est montée sans sa liste (flowAsk.ts).
import { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react';
import { AudioLines, AudioWaveform, ChevronDown, Ellipsis, Layers, LogIn, LogOut, Pin, PinOff, Plus, Settings2, Undo2, Waypoints } from 'lucide-react';
import { Empty, Switch, Table, TableActions, Tabs, Thumb, openContextMenu, t, tc, toast, type MenuEntry } from '@strata/ui';
import { api } from '../api';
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
import { FlowDot, publishGraph, stateWord } from './flowState';
import { cleanStreams } from '../changes/kinds';
import { filterOfKind, filtersOf, isGen, listPath, targetOf, thumbOf, type FlowFilterId, type ListId, type Side, type ThumbLogo } from './nav';
import { indexGraph, routesOf, routingPath, type DestNode, type Graph, type PluginNode, type SourceNode } from './routing/model';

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

/** Ce qu'on peut créer, par liste (les connecteurs SDI se règlent dans Système › Cartes vidéo). */
const CREATE: Record<ListId, FlowFilterId[]> = { in: ['2110', 'ip'], out: ['2110', 'ndi', 'ip'], gen: ['mires'] };

/** Le bouton de création, filtré : « Nouvelle sortie NDI », « Nouvelle mire »… */
const newLabel = (side: ListId, f: FlowFilterId) =>
  f === 'mires' ? t('New test pattern') : side === 'in' ? t('New {type} input', { type: FILTER_LABEL(f) }) : t('New {type} output', { type: FILTER_LABEL(f) });

/** Rien dans la liste. */
const noneLabel = (side: ListId, f: FlowFilterId | 'all') =>
  side === 'in' ? t('No input') : side === 'out' ? t('No output') : f === 'mires' ? t('No test pattern') : t('No signal');

export function FlowListPage({ side, filter: asked }: { side: ListId; filter: FlowFilterId | 'all' }) {
  const res = useResource<Graph>('/api/flows/graph', ['outputs', 'sources', 'apps', 'hardware', 'streams', 'patterns'], { ms: 2000 });
  const g = res.data ?? EMPTY;
  useEffect(() => publishGraph(res.data), [res.data]);
  const features = useFeatures((s) => s.list);
  // Les interrupteurs des sorties 2110, SDI et NDI passent par les réglages du matériel.
  const hwc = useHardware()?.[0].config;
  const filters = filtersOf(side).filter((f) => !FEATURE[f] || featureOn(features, FEATURE[f]!));
  // Le Générateur d'un seul type : ni onglets ni colonne Type, ce type tout de suite.
  const single = side === 'gen' && filters.length === 1;
  const filter = single ? filters[0] : asked;
  // Les fenêtres des flux sont celles des pages des types : une source du Générateur est une entrée.
  const way: Side = side === 'out' ? 'out' : 'in';
  const ix = useMemo(() => indexGraph(g), [g]);
  const routes = useMemo(() => routesOf(g), [g]);
  const rows = useMemo(
    () =>
      side === 'out'
        ? g.nodes.filter((n): n is DestNode => n.type === 'destination')
        : g.nodes.filter((n): n is SourceNode => n.type === 'source' && n.id.startsWith('s:') && isGen(filterOfKind(n.kind)) === (side === 'gen')),
    [g, side],
  );
  const kindOf = (n: SourceNode | DestNode) => filterOfKind(n.kind);
  const shown = rows.filter((n) => filter === 'all' || kindOf(n) === filter);
  // La page du type montée sans sa liste : celle du filtre, ou celle du dernier flux ouvert.
  const [win, setWin] = useState<FlowFilterId | null>(null);
  const bare = filter !== 'all' ? filter : win;
  useEffect(() => {
    remember(`list.${side}`, asked);
  }, [side, asked]);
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
    askFlow({ filter, side: way, id });
  }, [filter, way]);

  const open = (n: SourceNode | DestNode) => {
    const to = targetOf(n);
    if (!to) return;
    setWin(to.filter);
    askFlow(to);
  };
  // La fenêtre de création du type, sans changer le filtre.
  const add = (f: FlowFilterId) => {
    setWin(f);
    askFlow({ filter: f, side: way, add: true });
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

  const title = side === 'in' ? t('Inputs') : side === 'out' ? t('Outputs') : t('Signal generator');
  const Icon = side === 'in' ? LogIn : side === 'out' ? LogOut : AudioWaveform;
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
                <Plus size={14} /> {newLabel(side, filter)}
              </button>
            ) : filter === 'all' ? (
              <button type="button" className="st-btn primary" onClick={addMenu}>
                <Plus size={14} /> {side === 'in' ? t('New input') : side === 'out' ? t('New output') : t('New signal')} <ChevronDown size={14} />
              </button>
            ) : null}
          </>
        }
      />
      {res.data && !shown.length ? (
        <div className="core-empty">
          <Empty icon={filter === 'all' ? Icon : ICON[filter]} text={noneLabel(side, filter)} />
        </div>
      ) : (
        shown.length > 0 && (
          <Table media="preview" className="core-fl">
            <thead>
              <tr>
                <th className="core-fl-pic" />
                <th>{t('Name')}</th>
                {!single && <th className="core-fl-wide">{t('Type')}</th>}
                <th className="core-fl-wide">{side === 'out' ? t('Source') : t('Destinations')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {shown.map((n) => {
                const pic = thumbOf(n, g, routes, hwc?.flows);
                const can = !!targetOf(n);
                const f = kindOf(n);
                const TypeIcon = f ? ICON[f] : null;
                const type = !single && f && TypeIcon && (
                  <span className="core-fl-type">
                    <TypeIcon size={14} /> {FILTER_LABEL(f)}
                  </span>
                );
                const link =
                  n.type === 'source' ? (
                    <Users port={n.id} routes={routes} name={full} plugin={pluginOfPort} go={toRouting} />
                  ) : (
                    <SourceOf d={n} routes={routes} name={full} plugin={pluginOfPort} go={toRouting} />
                  );
                return (
                  <tr key={n.id} className={can ? 'click' : undefined} onClick={() => can && open(n)}>
                    <td className="core-fl-pic">
                      <FlowThumb url={pic.url} icon={logoOf(pic.logo)} on={pic.on} />
                    </td>
                    <td className="core-fl-main">
                      <div className="core-fl-name">
                        <span className="core-fl-title">
                          <FlowDot s={n.state} cause={n.cause} />
                          <b>{n.label}</b>
                        </span>
                        {n.type === 'source' && n.name && n.name !== n.label && <small>{n.name}</small>}
                      </div>
                      <div className="core-fl-narrow">
                        {type}
                        <div onClick={(e) => e.stopPropagation()}>{link}</div>
                      </div>
                    </td>
                    {!single && <td className="core-fl-wide">{type}</td>}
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
      {!single && (
        <Tabs
          pos="bottom"
          bar
          label={t('Type')}
          items={[{ id: 'all' as const, label: tc('fem', 'All'), count: rows.length }, ...filters.map((f) => ({ id: f, label: FILTER_LABEL(f), count: rows.filter((n) => kindOf(n) === f).length }))]}
          value={filter}
          onChange={(v) => navigate(listPath(side, v))}
        />
      )}
      {bare && (
        <Suspense fallback={null}>
          <Bare filter={bare} side={way} />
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

/** La source d'une sortie, en lecture : un lien vers le Routage, la sortie sélectionnée (elle ne
 * se choisit que là). */
function SourceOf({ d, routes, name, plugin, go }: { d: DestNode; routes: Record<string, string>; name: (p: string) => string; plugin: (p: string) => PluginNode | undefined; go: (p: string) => void }) {
  const from = routes[d.id] ?? '';
  const p = from ? plugin(from) : undefined;
  return (
    <span className="core-fl-users">
      <a href={routingPath(d.id)} onClick={(e) => (e.preventDefault(), go(d.id))}>
        {p && <PluginIcon icon={p.icon} size={13} />}
        {from ? name(from) : '—'}
      </a>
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
  return <Switch checked={on} disabled={busy} onChange={(v) => void set(v)} title={stateWord(d.state)} />;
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
