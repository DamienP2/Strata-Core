// Flux › Routage (remplace Gestion des flux) : trois colonnes, les Sources (entrées du serveur), les
// Plugins (une carte chacun, ses entrées à gauche, ses sorties à droite) et les Destinations (sorties
// du serveur), et les liens entre eux, colorés selon leur état (`GET /api/flows/graph`, relu toutes
// les 2 s et à chaque changement). Un lien direct passe entre les cartes des plugins, jamais dessus.
// Relier : un clic sur un port le sélectionne, un clic sur la cible relie (ou glisser) ; remplacer
// une source le demande d'abord. Tout est immédiat (`POST /api/flows/link`), « Annuler » 5 s après.
// Aussi : couper (clic sur un lien), suivre la chaîne d'un flux (clic sur un nom), chercher,
// filtrer, « Garder actif » (`PUT /api/flows/pin`), la grille Sources × Destinations, et sur
// téléphone une colonne à la fois. Une ancienne adresse ou un lien d'une autre page ouvre la page,
// le port sélectionné (`#<port>`).
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ArrowDown, ArrowRight, ArrowUp, ChevronDown, ChevronRight, ChevronsLeftRight, ChevronsRightLeft, Ellipsis, Lock, Pin, PinOff, Search, Spline, Undo2, Unlink, X } from 'lucide-react';
import { Dropdown, IconButton, Tabs, confirmDialog, openContextMenu, t, toast, type MenuEntry } from '@strata/ui';
import { ApiError, api } from '../../api';
import { friendly } from '../../errors';
import { useResource } from '../../resource';
import { recall, remember, useRememberedTab } from '../../remember';
import { PageHero } from '../PageHero';
import { PluginIcon } from '../hardware/Dest';
import { Preview } from '../hardware/Inputs';
import { useRoutingTarget } from '../flowLinks';
import { AddOutput } from './AddOutput';
import {
  DST_KINDS, KIND_LABEL, SRC_KINDS, chainOf, curve, cutsOf, directPath, fits, indexGraph, lanesOf, linkClass, loopPath, overlay, placeInLanes, portOfHash, routesOf, undoOf,
  type DestNode, type GLink, type GNode, type Graph, type LinkBody, type PluginNode, type Routes, type SourceNode, type St, type StateFilter,
} from './model';
import './routing.css';

const EMPTY: Graph = { nodes: [], links: [] };
const cls = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');
const matches = (q: string, ...texts: string[]) => texts.some((x) => x.toLowerCase().includes(q));

const DOT: Record<St, string> = { active: 'st-dot ok', standby: 'st-dot rt-idle', warming: 'st-dot rt-warm', fault: 'st-dot bad', off: 'st-dot' };
const stLabel = (s: St) => ({ active: t('Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: t('Stopped') })[s];
const Dot = ({ st, cause }: { st: St; cause?: string }) => <span className={DOT[st]} data-tip={cause || stLabel(st)} />;

// ---------- Le graphe et les gestes ----------

function useModel() {
  const res = useResource<Graph>('/api/flows/graph', ['outputs', 'sources', 'apps', 'hardware', 'streams', 'patterns'], { ms: 2000 });
  const g = res.data ?? EMPTY;
  const [pending, setPending] = useState<Routes>({});
  const ix = useMemo(() => indexGraph(g), [g]);
  const nodes = useMemo(() => new Map<string, GNode>(g.nodes.map((n) => [n.id, n])), [g]);
  const server = useMemo(() => routesOf(g), [g]);
  const routes = useMemo(() => overlay(server, pending), [server, pending]);
  const readers = useMemo(() => g.links.filter((l) => l.kind === 'reader'), [g]);
  const linkBy = useMemo(() => new Map<string, GLink>(g.links.filter((l) => l.kind !== 'reader').map((l) => [l.to, l])), [g]);
  const sources = useMemo(() => g.nodes.filter((n): n is SourceNode => n.type === 'source'), [g]);
  const plugins = useMemo(() => g.nodes.filter((n): n is PluginNode => n.type === 'plugin'), [g]);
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
  };

  /** Un lien ; 409 (un plugin s'en sert) : forcer, demandé d'abord. Rend l'état d'avant (null : abandonné). */
  const post = async (b: LinkBody): Promise<{ to: string; from: string } | null> => {
    try {
      const r = await api<{ ok: boolean; previous: { to: string; from: string } }>('POST', '/api/flows/link', { to: b.to, from: b.from, force: !!b.force });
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
    const done: { to: string; from: string }[] = [];
    try {
      for (const b of bodies) {
        const prev = await post(b);
        if (prev && prev.from !== b.from) done.push(prev);
      }
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await refresh(keys);
    if (done.length) toast(text, 'info', { icon, action: { label: t('Undo it'), icon: <Undo2 size={13} />, run: () => void undo(done) } });
  };

  const undo = async (done: { to: string; from: string }[]) => {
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
    if (was === from) return;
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
  const connect = (a: string, b: string) => {
    const A = ix.get(a);
    if (A) void (A.emits ? link(b, a) : link(a, b));
  };
  const cut = async (to: string) => {
    if (!routes[to]) return;
    const force = await takeUsed([to]);
    if (force !== null) await apply([{ to, from: '', force }], `${full(routes[to])} → ${full(to)}`, <Unlink size={14} />);
  };
  const cutAll = async (ports: string[], name: string) => {
    const tos = cutsOf(routes, ports);
    if (!tos.length) return;
    const force = await takeUsed(tos);
    if (force !== null) await apply(tos.map((to) => ({ to, from: '', force })), name, <Unlink size={14} />);
  };
  /** Garder actif (une source) ou garder le noir (une destination) ; « Annuler » aussi. */
  const pin = async (node: string, on: boolean) => {
    try {
      const r = await api<{ previous: { node: string; keepActive: boolean } }>('PUT', '/api/flows/pin', { node, keepActive: on });
      await refresh([]);
      if (r.previous.keepActive !== on)
        toast(full(node), 'info', {
          icon: on ? <Pin size={14} /> : <PinOff size={14} />,
          action: {
            label: t('Undo it'),
            icon: <Undo2 size={13} />,
            run: () =>
              void api('PUT', '/api/flows/pin', r.previous).then(
                () => refresh([]),
                (e) => toast(friendly(e), 'error'),
              ),
          },
        });
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return { loaded: !!res.data, g, ix, nodes, routes, readers, sources, plugins, dests, usersOf, linked, full, stOf, linkSt, link, connect, cut, cutAll, pin };
}
type Model = ReturnType<typeof useModel>;

// ---------- Ce que montre la page ----------

interface View {
  m: Model;
  q: string;
  type: string;
  state: StateFilter;
  focus: string | null;
  setFocus: (n: string | null) => void;
  chain: ReturnType<typeof chainOf>;
  armed: string | null;
  closed: Set<string>;
  toggle: (g: string) => void;
  hov: string | null;
  setHov: (p: string | null) => void;
  phone: boolean;
  peek: Record<string, boolean>;
  doPeek: (id: string) => void;
  onPort: (id: string) => void;
  onPortDown: (id: string, e: React.PointerEvent) => void;
  reg: (id: string) => (el: HTMLElement | null) => void;
}

function passState(f: StateFilter, st: St, linked: boolean) {
  return f === 'all' || (f === 'linked' ? linked : f === 'idle' ? st === 'standby' || st === 'off' : st === 'fault');
}
const showSrc = (v: View, s: SourceNode) => (v.type === 'all' || s.kind === v.type) && passState(v.state, s.state, v.m.linked(s.id));
const showDst = (v: View, d: DestNode) => (v.type === 'all' || d.kind === v.type) && passState(v.state, d.state, !!v.m.routes[d.id]);
function showPort(v: View, p: PluginNode, port: string) {
  if (v.type !== 'all') return false;
  return v.state === 'all' || (v.state === 'linked' ? v.m.linked(port) : v.state === 'idle' ? !v.m.linked(port) : p.state === 'fault' || v.m.linkSt(port) === 'fault');
}
const portsOf = (p: PluginNode) => [...p.inputs.map((x) => x.port), ...p.outputs.map((x) => x.port)];

/** Estompé : hors recherche, hors de la chaîne suivie, ou pas reliable au port sélectionné. */
function dimmed(v: View, port: string | null, node: string, ...texts: string[]) {
  const q = v.q.trim().toLowerCase();
  if (q && !matches(q, ...texts)) return true;
  if (v.chain && !(v.chain.nodes.has(node) && (!port || port.startsWith('s:') || port.startsWith('d:') || v.chain.ports.has(port) || v.focus === node))) return true;
  if (v.armed && port && v.armed !== port && !fits(v.m.ix, v.armed, port)) return true;
  return false;
}
const hit = (v: View, ...texts: string[]) => !!v.q.trim() && matches(v.q.trim().toLowerCase(), ...texts);

// ---------- Les morceaux d'une colonne ----------

function PortBtn({ v, id }: { v: View; id: string }) {
  const { m } = v;
  const P = m.ix.get(id);
  if (!P) return null;
  const on = m.linked(id);
  const ok = !!v.armed && v.armed !== id && fits(m.ix, v.armed, id);
  const to = P.emits ? m.usersOf(id) : m.routes[id] ? [m.routes[id]] : [];
  const cause = !P.emits && m.routes[id] ? m.g.links.find((l) => l.to === id)?.cause : undefined;
  const tip = to.length ? `${P.emits ? '→' : '←'} ${to.map((x) => m.full(x)).join(', ')}${cause ? ` · ${cause}` : ''}` : P.locked ? t('Locked') : undefined;
  return (
    <button
      type="button"
      ref={v.reg(id)}
      data-port={id}
      data-tip={tip}
      aria-label={t('Link it')}
      disabled={P.locked}
      className={cls('rt-port', on && 'on', v.armed === id && 'arm', ok && 'ok')}
      onPointerDown={(e) => v.onPortDown(id, e)}
      onClick={() => v.onPort(id)}
    />
  );
}

/** La vignette : l'image d'une source active ; en veille, un aperçu à la demande (un clic). */
function Thumb({ v, src, peekId, live }: { v: View; src?: string | null; peekId?: string; live: boolean }) {
  if (!src) return <div className="core-input-pic" />;
  const on = live || (!!peekId && !!v.peek[peekId]);
  if (on) return <Preview src={src} on empty="" />;
  return (
    <div className="core-input-pic" data-tip={peekId ? t('Preview') : undefined} onClick={() => peekId && v.doPeek(peekId)}>
      <span />
    </div>
  );
}

function More({ onClick }: { onClick: (e: React.MouseEvent) => void }) {
  return <IconButton ghost tip={t('More')} icon={<Ellipsis size={14} />} className="rt-more" onClick={onClick} />;
}

/** Sur téléphone (les liens ne sont pas dessinés) : ce qui l'alimente, où elle va. */
function Peers({ v, port }: { v: View; port: string }) {
  const P = v.m.ix.get(port);
  const list = P?.emits ? v.m.usersOf(port) : v.m.routes[port] ? [v.m.routes[port]] : [];
  if (!list.length) return null;
  return (
    <span className="rt-to">
      {P?.emits ? <ArrowRight size={11} /> : <ArrowRight size={11} style={{ transform: 'scaleX(-1)' }} />}
      <span>{list.map((x) => v.m.full(x)).join(', ')}</span>
    </span>
  );
}

function nodeMenu(v: View, e: React.MouseEvent, node: string, ports: string[], name: string) {
  const items: MenuEntry[] = [];
  const n = v.m.nodes.get(node);
  if ((n?.type === 'source' && !n.always && !n.id.startsWith('s:mxl/')) || (n?.type === 'destination' && n.pinnable)) {
    const on = n.keepActive;
    items.push({ label: on ? t('Stop keeping active') : t('Keep active'), icon: on ? <PinOff size={14} /> : <Pin size={14} />, onClick: () => void v.m.pin(node, !on) });
  }
  items.push({ label: t('Follow the flow'), icon: <Spline size={14} />, onClick: () => v.setFocus(v.focus === node ? null : node) });
  if (ports.some((p) => v.m.routes[p] || v.m.usersOf(p).some((u) => !u.startsWith('p:')))) items.push({ label: t('Cut it'), icon: <Unlink size={14} />, onClick: () => void v.m.cutAll(ports, name) });
  openContextMenu(e, items);
}

/** Un groupe repliable (un type de flux) ; replié, ses liens arrivent sur son en-tête. */
function Group({ v, gkey, label, n, side, children }: { v: View; gkey: string; label: string; n: number; side: 'src' | 'dst'; children: ReactNode }) {
  const closed = v.closed.has(gkey) && !v.q.trim();
  const agg = closed && !v.phone && <span className="rt-port agg" ref={v.reg(`g:${gkey}`)} />;
  return (
    <>
      <div className="rt-group">
        {side === 'dst' && agg}
        <button type="button" className="rt-chev" onClick={() => v.toggle(gkey)} aria-expanded={!closed} aria-label={label}>
          {closed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
        </button>
        <button type="button" className="rt-glabel" onClick={() => v.toggle(gkey)}>
          {label}
        </button>
        <span className="st-count">{n}</span>
        <span className="rt-grow" />
        {side === 'src' && agg}
      </div>
      {!closed && children}
    </>
  );
}

function SrcRow({ v, s }: { v: View; s: SourceNode }) {
  const port = s.id;
  return (
    <div className={cls('rt-row', s.state === 'standby' && 'idle', dimmed(v, port, port, s.label, s.name) && 'rt-dim', (hit(v, s.label, s.name) || v.armed === port) && 'rt-hit')} data-row={port}>
      <Thumb v={v} src={s.preview} peekId={port} live={s.state === 'active' || s.state === 'warming'} />
      <div className="rt-txt">
        <button type="button" className={cls('rt-name', v.focus === port && 'on')} data-tip={s.name !== s.label ? s.name : undefined} onClick={() => v.setFocus(v.focus === port ? null : port)}>
          {s.label}
        </button>
        {v.phone && <Peers v={v} port={port} />}
      </div>
      {s.nmos && <span className="rt-note">NMOS</span>}
      {s.keepActive && !s.always && <Pin size={12} className="rt-ico" data-tip={t('Kept active')} />}
      <Dot st={s.state} cause={s.cause} />
      <More onClick={(e) => nodeMenu(v, e, port, [port], s.label)} />
      <PortBtn v={v} id={port} />
    </div>
  );
}

function DstRow({ v, d }: { v: View; d: DestNode }) {
  const port = d.id;
  const f = v.m.routes[port];
  const from = f ? v.m.nodes.get(f) : undefined;
  return (
    <div className={cls('rt-row', dimmed(v, port, port, d.label) && 'rt-dim', (hit(v, d.label) || v.armed === port) && 'rt-hit')} data-row={port}>
      <PortBtn v={v} id={port} />
      <Thumb v={v} src={from?.type === 'source' ? from.preview : undefined} live={d.state === 'active' && from?.type === 'source' && from.state === 'active'} />
      <div className="rt-txt">
        <button type="button" className={cls('rt-name', v.focus === port && 'on')} onClick={() => v.setFocus(v.focus === port ? null : port)}>
          {d.label}
        </button>
        {v.phone && <Peers v={v} port={port} />}
      </div>
      {d.nmos && <span className="rt-note">NMOS</span>}
      {d.keepActive && <Pin size={12} className="rt-ico" data-tip={t('Kept active')} />}
      {d.state === 'standby' && d.cause === 'noir' && <span className="rt-note">{t('Black')}</span>}
      <Dot st={d.state} cause={d.cause} />
      <More onClick={(e) => nodeMenu(v, e, port, [port], d.label)} />
    </div>
  );
}

function SrcList({ v }: { v: View }) {
  const kinds = [...SRC_KINDS, ...new Set(v.m.sources.map((s) => s.kind).filter((k) => !(SRC_KINDS as readonly string[]).includes(k)))];
  return (
    <>
      {kinds.map((k) => {
        const rows = v.m.sources.filter((s) => s.kind === k && showSrc(v, s));
        if (!rows.length) return null;
        return (
          <Group key={k} v={v} gkey={`S:${k}`} label={KIND_LABEL[k] ?? k} n={rows.length} side="src">
            {rows.map((s) => (
              <SrcRow key={s.id} v={v} s={s} />
            ))}
          </Group>
        );
      })}
    </>
  );
}

function DstList({ v }: { v: View }) {
  return (
    <>
      {DST_KINDS.map((k) => {
        const rows = v.m.dests.filter((d) => d.kind === k && showDst(v, d));
        if (!rows.length) return null;
        return (
          <Group key={k} v={v} gkey={`D:${k}`} label={KIND_LABEL[k]} n={rows.length} side="dst">
            {rows.map((d) => (
              <DstRow key={d.id} v={v} d={d} />
            ))}
          </Group>
        );
      })}
    </>
  );
}

/** Un plugin est une carte : ses entrées sur son bord gauche, ses sorties sur son bord droit. */
function PlugCards({ v }: { v: View }) {
  return (
    <>
      {v.m.plugins.map((p) => {
        const node = p.id;
        const ins = p.inputs.filter((x) => showPort(v, p, x.port));
        const outs = p.outputs.filter((x) => showPort(v, p, x.port));
        const reads = v.m.readers.some((r) => r.to === node);
        if (!ins.length && !outs.length && !(reads && v.type === 'all' && v.state === 'all')) return null;
        const closed = v.closed.has(`P:${p.plugin}`) && !v.q.trim();
        const texts = [p.label, ...p.inputs.map((x) => x.name), ...p.outputs.map((x) => x.name)];
        return (
          <div key={p.id} className={cls('rt-pcard', dimmed(v, null, node, ...texts) && 'rt-dim')} data-card>
            <div
              className={cls('rt-plug-h', (v.focus === node || v.hov === node) && 'lit', hit(v, p.label) && 'rt-hit')}
              ref={v.reg(`h:${p.plugin}`)}
              onMouseEnter={() => v.setHov(node)}
              onMouseLeave={() => v.setHov(null)}
            >
              {(ins.length > 0 || outs.length > 0) && (
                <button type="button" className="rt-chev" onClick={() => v.toggle(`P:${p.plugin}`)} aria-expanded={!closed} aria-label={p.label}>
                  {closed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
                </button>
              )}
              <PluginIcon icon={p.icon} size={16} />
              <div className="rt-txt">
                <button type="button" className={cls('rt-name', v.focus === node && 'on')} onClick={() => v.setFocus(v.focus === node ? null : node)}>
                  {p.label}
                </button>
              </div>
              <Dot st={p.state} cause={p.cause} />
              <More onClick={(e) => nodeMenu(v, e, node, portsOf(p), p.label)} />
            </div>
            {!closed && (ins.length > 0 || outs.length > 0) && (
              <div className="rt-plug-b">
                <div>
                  {ins.map((x) => (
                    <div key={x.port} className={cls('rt-row pi', dimmed(v, x.port, node, p.label, x.name) && 'rt-dim', (hit(v, x.name) || v.armed === x.port) && 'rt-hit')} data-row={x.port}>
                      <PortBtn v={v} id={x.port} />
                      <div className="rt-txt">
                        <span className="rt-pname">{x.name}</span>
                        {v.phone && <Peers v={v} port={x.port} />}
                      </div>
                      {x.locked && <Lock size={11} className="rt-ico" />}
                    </div>
                  ))}
                </div>
                <div>
                  {outs.map((x) => (
                    <div key={x.port} className={cls('rt-row po', dimmed(v, x.port, node, p.label, x.name) && 'rt-dim', (hit(v, x.name) || v.armed === x.port) && 'rt-hit')} data-row={x.port}>
                      <div className="rt-txt">
                        <span className="rt-pname">{x.name}</span>
                        {v.phone && <Peers v={v} port={x.port} />}
                      </div>
                      <PortBtn v={v} id={x.port} />
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}

// ---------- Les liens ----------

interface DrawnLink {
  key: string;
  to: string;
  from: string;
  d: string;
  c: string;
  ends: [number, number][];
  reader: boolean;
}
interface Geo {
  w: number;
  h: number;
  links: DrawnLink[];
  cnt: { col: number; dir: 'up' | 'down'; n: number; first: string }[];
  temp?: string;
}
const NO_GEO: Geo = { w: 0, h: 0, links: [], cnt: [] };

function Board({ v, band, setBand, drag }: { v: View; band: boolean; setBand: (b: boolean) => void; drag: { id: string; x: number; y: number } | null }) {
  const board = useRef<HTMLDivElement>(null);
  const lists = [useRef<HTMLDivElement>(null), useRef<HTMLDivElement>(null), useRef<HTMLDivElement>(null)];
  const mid = useRef<HTMLElement>(null);
  const [geo, setGeo] = useState<Geo>(NO_GEO);
  const [tip, setTip] = useState<{ x: number; y: number; key: string } | null>(null);
  const anchors = useRef(new Map<string, HTMLElement>());
  const key = useRef('');
  const frame = useRef(0);
  const { m } = v;

  const visible = (p: string): boolean => {
    if (p.startsWith('?:')) return true;
    const n = m.nodes.get(p);
    if (n?.type === 'source') return showSrc(v, n);
    if (n?.type === 'destination') return showDst(v, n);
    if (n?.type === 'plugin') return v.type === 'all';
    const P = m.ix.get(p);
    const plug = P?.plugin ? (m.nodes.get(`p:${P.plugin}`) as PluginNode | undefined) : undefined;
    return !!plug && showPort(v, plug, p);
  };
  const all: { key: string; to: string; from: string; reader: boolean }[] = [
    ...Object.entries(m.routes).map(([to, from]) => ({ key: to, to, from, reader: false })),
    ...m.readers.map((r) => ({ key: `${r.from}>${r.to}`, to: r.to, from: r.from, reader: true })),
  ].filter((l) => visible(l.to) && visible(l.from));
  const colOf = (p: string): number => m.ix.get(p)?.col ?? (p.startsWith('p:') ? 1 : p.startsWith('?:') ? 0 : 0);
  const anchorOf = (p: string): [string, 'L' | 'R' | 'C'] => {
    if (p.startsWith('p:')) return [band ? `b:${p.slice(2)}` : `h:${p.slice(2)}`, 'L'];
    const P = m.ix.get(p);
    if (!P) return [p, 'C'];
    if (P.col === 1) {
      if (band) return [`b:${P.plugin}`, P.emits ? 'R' : 'L'];
      if (v.closed.has(P.group) && !v.q.trim()) return [`h:${P.plugin}`, P.emits ? 'R' : 'L'];
      return [p, 'C'];
    }
    if (v.closed.has(P.group) && !v.q.trim()) return [`g:${P.group}`, 'C'];
    return [p, 'C'];
  };

  const draw = () => {
    const B = board.current;
    if (!B) return;
    const b = B.getBoundingClientRect();
    const lr = lists.map((l) => l.current?.getBoundingClientRect());
    const els = anchors.current;
    type Pt = { x: number; y: number; col: number; cut: number; a: string };
    const pt = (p: string): Pt | null => {
      const [an, edge] = anchorOf(p);
      const el = els.get(an);
      const col = colOf(p);
      const L = lr[col];
      if (!el || !L) return null;
      const r = el.getBoundingClientRect();
      let y = r.top + r.height / 2;
      let cut = 0;
      if (y < L.top + 2) (y = L.top, (cut = -1));
      else if (y > L.bottom - 2) (y = L.bottom, (cut = 1));
      const x = edge === 'L' ? r.left : edge === 'R' ? r.right : r.left + r.width / 2;
      return { x: x - b.left, y: y - b.top, col, cut, a: an };
    };
    const cnt = new Map<string, { col: number; dir: 'up' | 'down'; n: number; first: string }>();
    const count = (P: Pt) => {
      const dir = P.cut < 0 ? 'up' : 'down';
      const k = `${P.col}${dir}`;
      const c = cnt.get(k) ?? { col: P.col, dir, n: 0, first: P.a };
      c.n++;
      cnt.set(k, c);
    };
    const M = mid.current?.getBoundingClientRect();
    const xl = M ? M.left - b.left : 0;
    const xr = M ? M.right - b.left : 0;
    // Les couloirs de la colonne du milieu : entre les cartes, jamais dessus.
    const L1 = lr[1];
    const cards = [...(lists[1].current?.querySelectorAll<HTMLElement>('[data-card]') ?? [])].map((el) => {
      const r = el.getBoundingClientRect();
      return { top: r.top - b.top, bottom: r.bottom - b.top };
    });
    const lanes = L1 ? lanesOf({ top: L1.top - b.top, bottom: L1.bottom - b.top }, cards) : [];
    const ends = new Map<string, { A: Pt; Z: Pt; cross: boolean }>();
    for (const l of all) {
      const Z = pt(l.to);
      let A = l.from.startsWith('?:') ? (Z ? { ...Z, x: Z.x - 56, cut: 0 } : null) : pt(l.from);
      if (!A || !Z || (A.cut && Z.cut)) continue;
      if (l.from.startsWith('?:')) A = { ...A, col: Z.col };
      const cross = !!M && ((A.col === 0 && Z.col === 2) || (A.col === 1 && Z.col === 1 && !l.reader));
      ends.set(l.key, { A, Z, cross });
    }
    const laneY = placeInLanes(
      lanes,
      [...ends].filter(([, e]) => e.cross).map(([k, e]) => ({ id: k, y1: e.A.y, y2: e.Z.y })),
    );
    const out: DrawnLink[] = [];
    for (const l of all) {
      const e = ends.get(l.key);
      if (!e) continue;
      const { A, Z } = e;
      if (A.cut) count(A);
      if (Z.cut) count(Z);
      const dots: [number, number][] = [];
      if (A.cut) dots.push([A.x, A.y]);
      if (Z.cut) dots.push([Z.x, Z.y]);
      if (l.from.startsWith('?:')) dots.push([A.x, A.y]);
      const y = laneY.get(l.key);
      const d = y !== undefined && A.col === 0 ? directPath(A.x, A.y, Z.x, Z.y, y, xl, xr) : y !== undefined ? loopPath(A.x, A.y, Z.x, Z.y, y, xl, xr) : curve(A.x, A.y, Z.x, Z.y);
      const hi = v.chain ? v.chain.links.has(l.key) : v.armed ? l.to === v.armed || l.from === v.armed : false;
      const dim = (v.chain && !v.chain.links.has(l.key)) || (v.armed && !hi);
      const st = l.reader ? (m.readers.find((r) => r.from === l.from && r.to === l.to)?.state ?? 'active') : m.linkSt(l.to);
      out.push({ key: l.key, to: l.to, from: l.from, d, ends: dots, reader: l.reader, c: cls(linkClass(st), l.reader && 'reader', hi && 'hi', dim && 'dim') });
    }
    // Le premier lien caché de chaque bord : le plus proche (pour y aller).
    for (const c of cnt.values()) {
      const L = lr[c.col]!;
      let best = Infinity;
      for (const l of all)
        for (const p of [l.to, l.from]) {
          if (colOf(p) !== c.col) continue;
          const an = anchorOf(p)[0];
          const el = els.get(an);
          if (!el) continue;
          const y = el.getBoundingClientRect().top;
          const dist = c.dir === 'up' ? L.top - y : y - L.bottom;
          if (dist > 0 && dist < best) (best = dist, (c.first = an));
        }
    }
    let temp: string | undefined;
    if (drag) {
      const A = pt(drag.id);
      if (A) {
        const x = drag.x - b.left;
        const y = drag.y - b.top;
        temp = m.ix.get(drag.id)?.emits ? curve(A.x, A.y, x, y) : curve(x, y, A.x, A.y);
      }
    }
    const g: Geo = { w: b.width, h: b.height, links: out, cnt: [...cnt.values()], temp };
    const k = JSON.stringify(g);
    if (k !== key.current) {
      key.current = k;
      setGeo(g);
    }
  };
  const drawRef = useRef(draw);
  drawRef.current = draw;
  const schedule = useRef(() => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => drawRef.current());
  }).current;
  v.reg = useReg(anchors, schedule);
  useLayoutEffect(() => {
    draw();
  });
  useEffect(() => {
    const ro = new ResizeObserver(schedule);
    if (board.current) ro.observe(board.current);
    const ls = lists.map((l) => l.current).filter(Boolean) as HTMLElement[];
    ls.forEach((l) => l.addEventListener('scroll', schedule, { passive: true }));
    addEventListener('resize', schedule);
    return () => {
      ro.disconnect();
      ls.forEach((l) => l.removeEventListener('scroll', schedule));
      removeEventListener('resize', schedule);
    };
  }, [band]); // eslint-disable-line react-hooks/exhaustive-deps

  const goTo = (col: number, an: string) => {
    const el = anchors.current.get(an);
    const L = lists[col].current;
    if (!el || !L) return;
    const r = el.getBoundingClientRect();
    const lr = L.getBoundingClientRect();
    L.scrollBy({ top: r.top - lr.top - lr.height / 2, behavior: 'smooth' });
  };
  const linkMenu = (e: React.MouseEvent, l: DrawnLink) => {
    if (l.reader) return;
    openContextMenu(e, [{ note: `${m.full(l.from)} → ${m.full(l.to)}` }, { label: t('Cut it'), icon: <Unlink size={14} />, onClick: () => void m.cut(l.to) }]);
  };
  const counters = (col: number) =>
    geo.cnt
      .filter((c) => c.col === col)
      .map((c) => (
        <button key={c.dir} type="button" className={`rt-cnt ${c.dir}`} onClick={() => goTo(col, c.first)}>
          {c.dir === 'up' ? <ArrowUp size={12} /> : <ArrowDown size={12} />}
          {c.n}
        </button>
      ));
  const nSrc = m.sources.filter((s) => showSrc(v, s)).length;
  const nDst = m.dests.filter((d) => showDst(v, d)).length;
  const nPlugs = v.type === 'all' ? m.plugins.length : 0;
  const col = (i: 0 | 2, title: string, n: number, body: ReactNode) => (
    <section className={cls('st-card rt-col', i === 0 ? 'rt-src' : 'rt-dst')} style={{ gridColumn: i * 2 + 1 }}>
      <header>
        <h2>{title}</h2>
        <span className="st-count">{n}</span>
      </header>
      <div className="rt-wrap">
        <div ref={lists[i]} className="rt-list">
          {body}
        </div>
        {counters(i)}
      </div>
    </section>
  );
  const shown = tip ? geo.links.find((l) => l.key === tip.key) : undefined;
  const tipLink = shown && !shown.reader ? m.g.links.find((l) => l.to === shown.to) : shown ? m.readers.find((r) => `${r.from}>${r.to}` === shown.key) : undefined;
  return (
    <div ref={board} className={cls('rt-board rt-fill', band && 'band')}>
      {col(0, t('Sources'), nSrc, <SrcList v={v} />)}
      {band ? (
        <section ref={mid} className="st-card rt-col rt-plg band" style={{ gridColumn: 3 }}>
          <header>
            <IconButton ghost tip={t('Plugins')} icon={<ChevronsLeftRight size={15} />} onClick={() => setBand(false)} />
          </header>
          <div className="rt-wrap">
            <div ref={lists[1]} className="rt-list">
              {m.plugins.map((p) => (
                <button key={p.id} type="button" ref={v.reg(`b:${p.plugin}`)} data-card className={cls('rt-bandico', dimmed(v, null, p.id, p.label) && 'rt-dim')} data-tip={p.label} onClick={() => setBand(false)}>
                  <PluginIcon icon={p.icon} size={22} />
                </button>
              ))}
            </div>
            {counters(1)}
          </div>
        </section>
      ) : (
        <section ref={mid} className="st-card rt-col rt-plg" style={{ gridColumn: 3 }}>
          <header>
            <h2>{t('Plugins')}</h2>
            <span className="st-count">{nPlugs}</span>
            <span className="rt-grow" />
            <IconButton ghost tip={t('Collapse')} icon={<ChevronsRightLeft size={15} />} onClick={() => setBand(true)} />
          </header>
          <div className="rt-wrap">
            <div ref={lists[1]} className="rt-list">
              <PlugCards v={v} />
            </div>
            {counters(1)}
          </div>
        </section>
      )}
      {col(2, t('Destinations'), nDst, <DstList v={v} />)}
      <svg className="rt-links" viewBox={`0 0 ${geo.w || 1} ${geo.h || 1}`} preserveAspectRatio="none">
        {geo.links.map((l) => (
          <g key={l.key} className={`rt-lk ${l.c}`} data-to={l.to}>
            <path className="vis" d={l.d} />
            <path
              className="hit"
              d={l.d}
              onClick={(e) => linkMenu(e, l)}
              onMouseMove={(e) => {
                const r = board.current!.getBoundingClientRect();
                setTip({ key: l.key, x: e.clientX - r.left, y: e.clientY - r.top });
              }}
              onMouseLeave={() => setTip(null)}
            />
            {l.ends.map(([x, y], i) => (
              <circle key={i} className="rt-end" cx={x} cy={y} r={2.5} />
            ))}
          </g>
        ))}
        {geo.temp && <path className="rt-temp" d={geo.temp} />}
      </svg>
      {tip && shown && (
        <div className="rt-linktip" style={{ left: tip.x, top: tip.y }}>
          {m.full(shown.from)} → {m.full(shown.to)}
          {tipLink?.cause ? <small>{tipLink.cause}</small> : tipLink && tipLink.state !== 'active' ? <small>{stLabel(tipLink.state)}</small> : null}
        </div>
      )}
    </div>
  );
}

/** Les éléments repérés (ports, groupes repliés) : une fonction stable par nom. */
function useReg(map: React.MutableRefObject<Map<string, HTMLElement>>, changed: () => void) {
  const fns = useRef(new Map<string, (el: HTMLElement | null) => void>());
  return (id: string) => {
    let f = fns.current.get(id);
    if (!f) {
      f = (el) => {
        if (el) map.current.set(id, el);
        else map.current.delete(id);
        changed();
      };
      fns.current.set(id, f);
    }
    return f;
  };
}

// ---------- La grille : Sources en colonnes, Destinations en lignes ----------

function GridView({ v, gclosed, gtoggle }: { v: View; gclosed: Set<string>; gtoggle: (k: string) => void }) {
  const { m } = v;
  const [hc, setHc] = useState(-1);
  type G = { key: string; label: string; plug?: PluginNode; ports: string[] };
  const srcKinds = [...SRC_KINDS, ...new Set(m.sources.map((s) => s.kind).filter((k) => !(SRC_KINDS as readonly string[]).includes(k)))];
  const colGroups: G[] = [
    ...srcKinds.map((k) => ({ key: `S:${k}`, label: KIND_LABEL[k] ?? k, ports: m.sources.filter((s) => s.kind === k && showSrc(v, s)).map((s) => s.id) })),
    ...m.plugins.map((p) => ({ key: `O:${p.plugin}`, label: p.label, plug: p, ports: p.outputs.map((x) => x.port).filter((x) => showPort(v, p, x)) })),
  ].filter((g) => g.ports.length);
  const rowGroups: G[] = [
    ...DST_KINDS.map((k) => ({ key: `D:${k}`, label: KIND_LABEL[k], ports: m.dests.filter((d) => d.kind === k && showDst(v, d)).map((d) => d.id) })),
    ...m.plugins.map((p) => ({ key: `I:${p.plugin}`, label: p.label, plug: p, ports: p.inputs.map((x) => x.port).filter((x) => showPort(v, p, x)) })),
  ].filter((g) => g.ports.length);
  type C = { port?: string; group: G; first: boolean };
  const cols: C[] = colGroups.flatMap((g): C[] => (gclosed.has(`c:${g.key}`) ? [{ group: g, first: true }] : g.ports.map((p, i) => ({ port: p, group: g, first: i === 0 }))));
  const q = v.q.trim().toLowerCase();
  const gLabel = (g: G) => (
    <>
      {g.plug && <PluginIcon icon={g.plug.icon} size={14} />}
      {g.label}
    </>
  );
  const click = (e: React.MouseEvent) => {
    const td = (e.target as HTMLElement).closest('td');
    if (!td || td.classList.contains('x') || !td.dataset.r) return;
    const r = td.dataset.r;
    const col = cols[Number(td.dataset.c)];
    if (!col) return;
    if (!col.port) return gtoggle(`c:${col.group.key}`);
    if (m.routes[r] === col.port) void m.cut(r);
    else void m.link(r, col.port);
  };
  // Le corps ne se refait pas au survol (la colonne éclairée passe par une feuille de style).
  const body = useMemo(
    () =>
      rowGroups.map((g) => {
        const closed = gclosed.has(`r:${g.key}`);
        return [
          <tr key={g.key} className="g">
            <th>
              <button type="button" onClick={() => gtoggle(`r:${g.key}`)}>
                {closed ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
                {gLabel(g)}
                <span className="st-count">{g.ports.length}</span>
              </button>
            </th>
            <td colSpan={cols.length} />
          </tr>,
          ...(closed
            ? []
            : g.ports.map((r) => {
                const R = m.ix.get(r)!;
                const f = m.routes[r];
                const n = m.nodes.get(r);
                return (
                  <tr key={r} className={cls(q && !matches(q, R.full) && 'rt-dim')}>
                    <th data-tip={R.full}>
                      <span>{R.name}</span>
                      {n && n.type !== 'plugin' && <Dot st={n.state} cause={n.cause} />}
                    </th>
                    {cols.map((c, i) => {
                      const x = !!c.port && !fits(m.ix, c.port, r);
                      const on = c.port ? f === c.port : !!f && c.group.ports.includes(f);
                      const tip = x ? undefined : c.port ? `${m.full(c.port)} → ${R.full}` : on ? `${m.full(f)} → ${R.full}` : c.group.label;
                      return (
                        <td key={i} data-r={r} data-c={i} className={cls(c.first && 'first', x && 'x')} data-tip={tip}>
                          {on && <i className={cls(!c.port && 'agg', linkClass(m.linkSt(r)))} />}
                        </td>
                      );
                    })}
                  </tr>
                );
              })),
        ];
      }),
    [m.routes, m.g, gclosed, v.q, v.type, v.state], // eslint-disable-line react-hooks/exhaustive-deps
  );
  return (
    <div className="st-card rt-gridwrap rt-fill" onMouseLeave={() => setHc(-1)}>
      {hc >= 0 && <style>{`.rt-grid td[data-c="${hc}"], .rt-grid th[data-c="${hc}"] { background-color: var(--surface-2); }`}</style>}
      <table className="rt-grid" onClick={click} onMouseOver={(e) => setHc(Number((e.target as HTMLElement).closest('td')?.dataset.c ?? -1))}>
        <thead>
          <tr>
            <th className="corner" rowSpan={3}>
              <span className="rt-ax-s">
                {t('Sources')} <ArrowRight size={12} />
              </span>
              <span className="rt-ax-d">
                {t('Destinations')} <ArrowDown size={12} />
              </span>
            </th>
            <th className="axis" colSpan={Math.max(1, cols.length)}>
              <span>{t('Sources')}</span>
            </th>
          </tr>
          <tr>
            {colGroups.map((g) => {
              const closed = gclosed.has(`c:${g.key}`);
              return (
                <th key={g.key} className="g" colSpan={closed ? 1 : g.ports.length} data-tip={g.label}>
                  {/* Le titre tient dans la largeur de ses colonnes (24 px chacune). */}
                  <div className="gw" style={{ width: (closed ? 1 : g.ports.length) * 24 - 5 }}>
                    {closed || g.ports.length < 3 ? (
                      <button type="button" onClick={() => gtoggle(`c:${g.key}`)}>
                        {g.plug ? <PluginIcon icon={g.plug.icon} size={14} /> : <span className="gl">{closed ? g.label.slice(0, 1) : g.label}</span>}
                      </button>
                    ) : (
                      <button type="button" onClick={() => gtoggle(`c:${g.key}`)}>
                        <ChevronDown size={12} />
                        {g.plug && <PluginIcon icon={g.plug.icon} size={14} />}
                        <span className="gl">{g.label}</span>
                        <span className="st-count">{g.ports.length}</span>
                      </button>
                    )}
                  </div>
                </th>
              );
            })}
          </tr>
          <tr>
            {cols.map((c, i) => (
              <th key={c.port ?? c.group.key} data-c={i} className={cls('v', c.first && 'first', q && c.port && !matches(q, m.full(c.port)) && 'rt-dim')} data-tip={c.port ? m.full(c.port) : undefined}>
                <span>{c.port ? m.full(c.port) : c.group.label}</span>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>{body}</tbody>
      </table>
    </div>
  );
}

// ---------- Téléphone : une colonne à la fois ----------

function PhoneView({ v, col }: { v: View; col: number }) {
  const body = col === 0 ? <SrcList v={v} /> : col === 1 ? <PlugCards v={v} /> : <DstList v={v} />;
  return (
    <div className="rt-phone rt-fill">
      <section className={cls('st-card rt-col', col === 0 ? 'rt-src' : col === 1 ? 'rt-plg' : 'rt-dst')}>
        <div className="rt-wrap">
          <div className="rt-list">{body}</div>
        </div>
      </section>
    </div>
  );
}

// ---------- La page ----------

function useNarrow(px: number) {
  const q = `(max-width: ${px}px)`;
  const [on, setOn] = useState(() => matchMedia(q).matches);
  useEffect(() => {
    const mq = matchMedia(q);
    const f = () => setOn(mq.matches);
    mq.addEventListener('change', f);
    return () => mq.removeEventListener('change', f);
  }, [q]);
  return on;
}

const toggled = (s: Set<string>, g: string) => (s.has(g) ? new Set([...s].filter((x) => x !== g)) : new Set([...s, g]));
const readSet = (k: string) => new Set(recall(k, '').split('|').filter(Boolean));

export function RoutingPage() {
  const m = useModel();
  const phone = useNarrow(600);
  const [mode, setMode] = useRememberedTab<'links' | 'grid'>('routage', 'links', ['links', 'grid']);
  const grid = mode === 'grid' && !phone;
  const [q, setQ] = useState('');
  const [type, setType] = useState('all');
  const [state, setState] = useRememberedTab<StateFilter>('routage.etat', 'all', ['all', 'linked', 'idle', 'fault']);
  const [focus, setFocus] = useState<string | null>(null);
  const [armed, setArmed] = useState<string | null>(null);
  const [closed, setClosed] = useState<Set<string>>(() => readSet('routage.replies'));
  const [gclosed, setGclosed] = useState<Set<string>>(() => readSet('routage.grille'));
  const [band, setBandState] = useState(() => recall('routage.bande', '') === '1');
  const [phoneCol, setPhoneCol] = useState(0);
  const [peek, setPeek] = useState<Record<string, boolean>>({});
  const [drag, setDrag] = useState<{ id: string; x: number; y: number } | null>(null);
  const [hov, setHov] = useState<string | null>(null);
  const dragged = useRef(0);
  const chain = useMemo(() => chainOf(m.ix, m.routes, m.readers, focus), [m.ix, m.routes, m.readers, focus]);
  const setBand = (b: boolean) => {
    remember('routage.bande', b ? '1' : '');
    setBandState(b);
  };
  const toggle = (g: string) =>
    setClosed((s) => {
      const n = toggled(s, g);
      remember('routage.replies', [...n].join('|'));
      return n;
    });
  const gtoggle = (g: string) =>
    setGclosed((s) => {
      const n = toggled(s, g);
      remember('routage.grille', [...n].join('|'));
      return n;
    });
  const disarm = () => setArmed(null);

  // Une adresse ou un lien d'une autre page : le port sélectionné, sa colonne et son groupe ouverts.
  const target = useRoutingTarget((s) => s.port);
  const [want, setWant] = useState<string | null>(() => target ?? portOfHash(location.hash));
  useEffect(() => {
    if (target) setWant(target);
  }, [target]);
  useEffect(() => {
    if (!want || !m.loaded) return;
    const P = m.ix.get(want);
    setWant(null);
    useRoutingTarget.setState({ port: null });
    if (location.hash) history.replaceState(null, '', location.pathname);
    if (!P) return;
    setMode('links');
    setType('all');
    setState('all');
    setClosed((s) => new Set([...s].filter((g) => g !== P.group)));
    setPhoneCol(P.col);
    setArmed(P.id);
    requestAnimationFrame(() => requestAnimationFrame(() => document.querySelector(`[data-row="${CSS.escape(P.id)}"]`)?.scrollIntoView({ block: 'center' })));
  }, [want, m.loaded]); // eslint-disable-line react-hooks/exhaustive-deps

  // Hors d'un port (et hors des onglets du téléphone, pour aller à la cible) : on désélectionne. Échap aussi.
  useEffect(() => {
    const away = (e: PointerEvent) => {
      const el = e.target as HTMLElement;
      if (el.closest('[data-port], .st-ltabs, .rt-bar, .st-menu, .st-modal-back, .st-toasts')) return;
      if (armed) disarm();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || document.querySelector('.st-modal-back, .st-menu')) return;
      if (armed) disarm();
      else setFocus(null);
    };
    document.addEventListener('pointerdown', away, true);
    addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      removeEventListener('keydown', key);
    };
  }, [armed]);

  // La recherche : chaque colonne va à son premier résultat.
  useEffect(() => {
    if (!q.trim()) return;
    requestAnimationFrame(() =>
      document.querySelectorAll<HTMLElement>('.rt-list').forEach((l) => {
        const h = l.querySelector<HTMLElement>('.rt-hit');
        if (!h) return;
        const r = h.getBoundingClientRect();
        const lr = l.getBoundingClientRect();
        if (r.top < lr.top || r.bottom > lr.bottom) l.scrollBy({ top: r.top - lr.top - 40 });
      }),
    );
  }, [q]);
  const firstHit = () => {
    const w = q.trim().toLowerCase();
    if (!w) return null;
    return (
      m.sources.find((x) => matches(w, x.label, x.name))?.id ??
      m.plugins.find((x) => matches(w, x.label, ...x.inputs.map((i) => i.name), ...x.outputs.map((o) => o.name)))?.id ??
      m.dests.find((x) => matches(w, x.label))?.id ??
      null
    );
  };

  const v: View = {
    m,
    q,
    type,
    state,
    focus,
    setFocus,
    chain,
    armed,
    closed,
    toggle,
    hov,
    setHov,
    phone,
    peek,
    doPeek: (id) => {
      setPeek((p) => ({ ...p, [id]: true }));
      setTimeout(() => setPeek((p) => Object.fromEntries(Object.entries(p).filter(([k]) => k !== id))), 20000);
    },
    // Un clic sur un port le sélectionne ; un clic ensuite sur une cible compatible relie.
    onPort: (id) => {
      if (Date.now() - dragged.current < 300) return;
      if (armed && armed !== id && fits(m.ix, armed, id)) {
        disarm();
        m.connect(armed, id);
        return;
      }
      if (armed === id) return disarm();
      setArmed(id);
    },
    // Sur ordinateur, glisser d'un port à l'autre relie aussi.
    onPortDown: (id, e) => {
      if (phone || e.pointerType !== 'mouse' || e.button !== 0) return;
      const x0 = e.clientX;
      const y0 = e.clientY;
      let on = false;
      const move = (ev: PointerEvent) => {
        if (!on && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 5) return;
        if (!on) {
          on = true;
          setArmed(id);
        }
        setDrag({ id, x: ev.clientX, y: ev.clientY });
      };
      const up = (ev: PointerEvent) => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        if (!on) return;
        dragged.current = Date.now();
        setDrag(null);
        setArmed(null);
        const to = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest<HTMLElement>('[data-port]')?.dataset.port;
        if (to && fits(m.ix, id, to)) m.connect(id, to);
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    },
    reg: () => () => undefined,
  };

  const kinds = [...new Set([...m.sources.map((s) => s.kind), ...m.dests.map((d) => d.kind)])].sort((a, b) => order(a) - order(b));
  const count = (f: StateFilter) => {
    const w: View = { ...v, state: f };
    return m.sources.filter((s) => showSrc(w, s)).length + m.dests.filter((d) => showDst(w, d)).length;
  };
  const STATES: { id: StateFilter; label: string }[] = [
    { id: 'all', label: t('All') },
    { id: 'linked', label: t('Linked') },
    { id: 'idle', label: t('In standby') },
    { id: 'fault', label: t('In fault') },
  ];
  const focusName = focus ? m.full(focus) : null;
  return (
    <>
      <PageHero
        title={t('Routing')}
        tabs={phone ? undefined : [{ id: 'links', label: t('Links') }, { id: 'grid', label: t('Grid') }]}
        value={mode}
        onTab={(x) => setMode(x as 'links' | 'grid')}
        actions={<span className="wide">{<AddOutput />}</span>}
        narrow={<AddOutput narrow />}
      />
      <div className="rt-bar">
        <label className="st-search">
          <Search size={14} />
          <input
            value={q}
            placeholder={t('Search')}
            aria-label={t('Search')}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') setFocus(firstHit());
              if (e.key === 'Escape') setQ('');
            }}
          />
          {q && <IconButton ghost tip={t('Clear')} icon={<X size={12} />} onClick={() => setQ('')} />}
        </label>
        <Dropdown value={type} options={[{ value: 'all', label: t('All types') }, ...kinds.map((k) => ({ value: k, label: KIND_LABEL[k] ?? k }))]} onChange={setType} />
        {phone && <Dropdown value={state} options={STATES.map((s) => ({ value: s.id, label: s.id === 'all' ? t('All states') : s.label }))} onChange={(x) => setState(x as StateFilter)} />}
        {armed && !grid && (
          <button type="button" className="st-btn sm rt-chip" onClick={disarm}>
            <Spline size={13} />
            <span>{m.full(armed)}</span>
            <X size={12} />
          </button>
        )}
        {focusName && !grid && (
          <button type="button" className="st-btn sm rt-chip" onClick={() => setFocus(null)}>
            <span>{focusName}</span>
            <X size={12} />
          </button>
        )}
      </div>
      {phone ? <PhoneView v={v} col={phoneCol} /> : grid ? <GridView v={v} gclosed={gclosed} gtoggle={gtoggle} /> : <Board v={v} band={band} setBand={setBand} drag={drag} />}
      {phone ? (
        <Tabs
          pos="bottom"
          bar
          label={t('Column')}
          value={String(phoneCol)}
          onChange={(x) => setPhoneCol(Number(x))}
          items={[
            { id: '0', label: t('Sources'), count: m.sources.filter((s) => showSrc(v, s)).length },
            { id: '1', label: t('Plugins'), count: type === 'all' ? m.plugins.length : 0 },
            { id: '2', label: t('Destinations'), count: m.dests.filter((d) => showDst(v, d)).length },
          ]}
        />
      ) : (
        <Tabs pos="bottom" bar label={t('State')} value={state} onChange={setState} items={STATES.map((s) => ({ id: s.id, label: s.label, count: count(s.id) }))} />
      )}
    </>
  );
}

const order = (k: string) => {
  const i = [...SRC_KINDS].indexOf(k as (typeof SRC_KINDS)[number]);
  return i < 0 ? 99 : i;
};
