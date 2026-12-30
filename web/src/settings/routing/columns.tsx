// Flux › Routage : ce que montre la page (`View`) et les colonnes (sources, plugins,
// destinations), en liens (Board.tsx les place) et sur téléphone.
import type { ReactNode } from 'react';
import { ArrowRight, ChevronDown, ChevronRight, Ellipsis, Lock, Plus, Spline, Unlink } from 'lucide-react';
import { IconButton, openContextMenu, t, Tabs, tc, type MenuEntry } from '@strata/ui';
import { PluginIcon } from '../hardware/Dest';
import { Preview } from '../hardware/Inputs';
import { FlowPill } from '../flowState';
import { FlowMark } from '../FlowMark';
import { APP_KIND, cardOf, nodeOf, portRows, chainOf, DST_KINDS, cutsOf, fits, refusal, KIND_LABEL, kindsOf, linkClass, onlyOf, SRC_KINDS, type DestNode, type PluginNode, type Scope, type SourceNode, type St } from './model';
import type { Model } from './useModel';

export const cls = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');
const DOT: Record<St, string> = { active: 'st-dot ok', standby: 'st-dot rt-idle', warming: 'st-dot rt-warm', fault: 'st-dot bad', off: 'st-dot' };

/** Le mot d'un état ; un plugin, au masculin (« Actif », « Désactivé »). */
export const stLabel = (s: St, plugin?: boolean) => (plugin ? { active: tc('plugin', 'Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: t('Disabled') } : { active: t('Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: t('Cut') })[s];

export const Dot = ({ st, cause, plugin }: { st: St; cause?: string; plugin?: boolean }) => <span className={DOT[st]} data-tip={cause || stLabel(st, plugin)} />;

export interface View {
  m: Model;
  /** Ce que montre le tableau : tout, ou un seul plugin. */
  b: Scope;
  setType: (side: 'src' | 'dst', k: string) => void;
  /** Le type montré de chaque côté dans la Matrice (`all` : tous). */
  srcType: string;
  dstType: string;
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
  /** Repère un port (ou l'en-tête d'une carte) pour y dessiner les liens. */
  reg: (id: string) => (el: HTMLElement | null) => void;
}

export const showSrc = (v: View, s: SourceNode, type = v.srcType) => type === 'all' || s.kind === type;
export const showDst = (v: View, d: DestNode, type = v.dstType) => type === 'all' || d.kind === type;

/** Un plugin montré (il tourne). */
export const livePlug = (v: View, plugin?: string) => !!plugin && v.m.plugins.some((p) => p.plugin === plugin);

const portsOf = (p: PluginNode) => [...p.inputs.map((x) => x.port), ...p.outputs.map((x) => x.port)];

/** Estompé : hors de la chaîne suivie, ou pas reliable au port sélectionné. */
export function dimmed(v: View, port: string | null, node: string) {
  if (v.chain && !(v.chain.nodes.has(nodeOf(v.m.ix, node)) && (!port || port.startsWith('s:') || port.startsWith('d:') || v.chain.ports.has(port) || v.focus === node))) return true;
  if (v.armed && port && v.armed !== port && !fits(v.m.ix, v.armed, port, v.m.routes)) return true;
  return false;
}

/** Pourquoi ce port estompé ne se relie pas au port sélectionné, en une phrase ('' : rien à dire). */
export function whyNot(v: View, port: string): string {
  const { ix, routes } = v.m;
  const why = v.armed && v.armed !== port ? refusal(ix, v.armed, port, routes) : null;
  const [A, B] = [ix.get(v.armed ?? ''), ix.get(port)];
  if (!why || !A || !B) return '';
  const [s, d] = A.emits ? [A, B] : [B, A];
  const from = s.plugin ? (v.m.plugins.find((p) => p.id === s.node)?.label ?? s.full) : s.name;
  const to = d.plugin ? (v.m.plugins.find((p) => p.id === d.node)?.label ?? d.full) : d.name;
  switch (why) {
    case 'side':
      return A.emits ? t('Two sources cannot be linked') : t('Two destinations cannot be linked');
    case 'self':
      return t('{name} cannot feed itself', { name: from });
    case 'locked':
      return t('Locked');
    case 'kind':
      return t('{name} does not feed {kind} outputs', { name: from, kind: KIND_LABEL[d.kind ?? ''] ?? d.kind ?? '' });
    case 'sound':
      return t('{name} only sends sound, this output has a video', { name: from });
    case 'picture':
      return t('{name} only sends sound, this input needs a picture', { name: from });
    case 'only':
      return t('{name} only takes {kind}', { name: d.name, kind: onlyOf(d).map((k) => KIND_LABEL[k] ?? k).join(', ') });
    case 'empty':
      return t('{name} sends nothing yet', { name: from });
    case 'unfed':
      return t('Link {name} to a destination first', { name: s.full });
    case 'loop':
      return t('Loop: {to} already feeds {from}', { to, from });
  }
}

/** La couleur d'un port : celle de ses liens (un lien actif d'abord) ; aucun : vide. `to` : le port
 * d'un seul lien direct. */
function portClass(v: View, id: string, to?: string): string | false {
  const { m } = v;
  const P = m.ix.get(id);
  // Dans le routage d'un plugin, un port n'a que la couleur des liens qu'on y voit.
  const here = (u: string) => !v.b.plugin || u in v.b.routes || v.b.readers.some((r) => r.from === id && r.to === u);
  const users = P?.emits ? m.usersOf(id).filter(here) : m.routes[id] ? [id] : [];
  // Une source reliée aussi à une sortie a sa ligne en haut : ici, ses autres liens.
  const rest = v.phone || !id.startsWith('s:') ? users : users.filter((u) => !u.startsWith('d:'));
  const tos = to ? [to] : rest.length ? rest : users;
  const all = tos.map((u) => {
    const read = m.readers.find((r) => r.from === id && r.to === u);
    if (!read) return linkClass(m.linkSt(u));
    return read.state === 'fault' ? 'bad' : 'off';
  });
  const c = (['ok', 'pre', 'bad', 'off'] as const).find((k) => all.includes(k));
  return !!c && `on l-${c}`;
}

/** Le port d'une ligne ; `to` : celui d'un lien direct (une source en a un par destination). */
function PortBtn({ v, id, to: only }: { v: View; id: string; to?: string }) {
  const { m } = v;
  const P = m.ix.get(id);
  if (!P) return null;
  const ok = !!v.armed && v.armed !== id && fits(m.ix, v.armed, id, m.routes);
  const to = only ? [only] : P.emits ? m.usersOf(id) : m.routes[id] ? [m.routes[id]] : [];
  const cause = !P.emits && m.routes[id] ? m.g.links.find((l) => l.to === id)?.cause : undefined;
  const tip = to.length ? `${P.emits ? '→' : '←'} ${to.map((x) => m.full(x)).join(', ')}${cause ? ` · ${cause}` : ''}` : P.locked ? t('Locked') : undefined;
  return (
    <button
      type="button"
      ref={v.reg(only === undefined ? id : `a:${only || id}`)}
      data-port={id}
      data-tip={v.armed && v.armed !== id && !ok ? undefined : tip}
      aria-label={t('Link it')}
      disabled={P.locked}
      className={cls('rt-port', portClass(v, id, only), v.armed === id && 'arm', ok && 'ok')}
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
  items.push({ label: t('Follow the flow'), icon: <Spline size={14} />, onClick: () => v.setFocus(v.focus === node ? null : node) });
  if (cutsOf(v.b.routes, ports).length) items.push({ label: t('Cut it'), icon: <Unlink size={14} />, onClick: () => void v.m.cutAll(ports, name, v.b.routes) });
  openContextMenu(e, items);
}

/** Sur téléphone, un groupe repliable (un type de flux). */
function Group({ v, gkey, label, kind, n, children }: { v: View; gkey: string; label: string; kind: string; n: number; children: ReactNode }) {
  const closed = v.closed.has(gkey);
  return (
    <>
      <div className="rt-group">
        <button type="button" className="rt-chev" onClick={() => v.toggle(gkey)} aria-expanded={!closed} aria-label={label}>
          {closed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
        </button>
        <button type="button" className="rt-glabel" onClick={() => v.toggle(gkey)}>
          {kind === APP_KIND ? label : <FlowMark kind={kind} height={11} />}
        </button>
        <span className="st-count">{n}</span>
      </div>
      {!closed && children}
    </>
  );
}

/** Le logo du type de flux, à côté du port ; sur téléphone, l'en-tête du groupe le montre. */
const Kind = ({ v, kind, owner }: { v: View; kind: string; owner?: PluginNode }) =>
  v.phone ? null : <span className="rt-kind">{owner ? <PluginIcon icon={owner.icon} size={14} /> : <FlowMark kind={kind} height={10} />}</span>;

/** Une source ; `tos` : ses destinations directes, un port chacune, face à elles. */
export function SrcRow({ v, s, tos }: { v: View; s: SourceNode; tos?: string[] }) {
  const port = s.id;
  return (
    <div className={cls('rt-row', s.state === 'standby' && 'idle', dimmed(v, port, port) && 'rt-dim', v.armed === port && 'rt-hit')} data-row={port}>
      <Thumb v={v} src={s.preview} peekId={port} live={s.state === 'active' || s.state === 'warming'} />
      <div className="rt-txt">
        <button type="button" className={cls('rt-name', v.focus === port && 'on')} data-tip={s.name !== s.label ? s.name : undefined} onClick={() => v.setFocus(v.focus === port ? null : port)}>
          {s.label}
        </button>
        {v.phone && <Peers v={v} port={port} />}
      </div>
      {s.nmos && <span className="rt-note">NMOS</span>}
      <More onClick={(e) => nodeMenu(v, e, port, [port], s.label)} />
      <FlowPill s={s.state} cause={s.cause} />
      <Kind v={v} kind={s.kind} owner={s.owner} />
      {tos?.length ? (
        <span className="rt-ports">
          {tos.map((to) => (
            <PortBtn key={to} v={v} id={port} to={to} />
          ))}
        </span>
      ) : (
        <PortBtn v={v} id={port} to={tos && ''} />
      )}
    </div>
  );
}

export function DstRow({ v, d }: { v: View; d: DestNode }) {
  const port = d.id;
  return (
    <div className={cls('rt-row', dimmed(v, port, port) && 'rt-dim', v.armed === port && 'rt-hit')} data-row={port}>
      <PortBtn v={v} id={port} />
      <Kind v={v} kind={d.kind} owner={d.owner} />
      <Thumb v={v} src={d.preview} live={!!d.preview} />
      <div className="rt-txt">
        <button type="button" className={cls('rt-name', v.focus === port && 'on')} onClick={() => v.setFocus(v.focus === port ? null : port)}>
          {d.label}
        </button>
        {v.phone && <Peers v={v} port={port} />}
      </div>
      {d.nmos && <span className="rt-note">NMOS</span>}
      <More onClick={(e) => nodeMenu(v, e, port, [port], d.label)} />
      <FlowPill s={d.state} cause={d.cause} />
    </div>
  );
}

/** Sur téléphone : les sources, puis les destinations, par type. */
export function SrcList({ v }: { v: View }) {
  const kinds = kindsOf(v.b.sources, SRC_KINDS);
  return (
    <>
      {kinds.map((k) => {
        const rows = v.b.sources.filter((s) => s.kind === k);
        if (!rows.length) return null;
        return (
          <Group key={k} v={v} gkey={`S:${k}`} label={k === APP_KIND ? t('Plugins') : (KIND_LABEL[k] ?? k)} kind={k} n={rows.length}>
            {rows.map((s) => (
              <SrcRow key={s.id} v={v} s={s} />
            ))}
          </Group>
        );
      })}
    </>
  );
}

export function DstList({ v }: { v: View }) {
  return (
    <>
      {kindsOf(v.b.dests, DST_KINDS).map((k) => {
        const rows = v.b.dests.filter((d) => d.kind === k);
        if (!rows.length) return null;
        return (
          <Group key={k} v={v} gkey={`D:${k}`} label={k === APP_KIND ? t('Plugins') : (KIND_LABEL[k] ?? k)} kind={k} n={rows.length}>
            {rows.map((d) => (
              <DstRow key={d.id} v={v} d={d} />
            ))}
          </Group>
        );
      })}
    </>
  );
}

/** Un plugin est un bloc, comme Sources et Destinations : ses entrées à gauche, ses sorties à droite,
 * un trait entre ses groupes. `first` : en haut, en face des en-têtes des deux autres. */
export function PlugCard({ v, p, first }: { v: View; p: PluginNode; first?: boolean }) {
  const node = p.id;
  const ins = p.inputs;
  const outs = p.outputs;
  const closed = v.closed.has(`P:${cardOf(p.id)}`);
  const at = portRows(p);
  // Ce qu'il lit sans rien en envoyer : un port à part, après ses entrées.
  const readers = v.b.readers.filter((r) => r.to === node);
  return (
    <div data-plug={node} className={cls('rt-pcard', first && 'first', dimmed(v, null, node) && 'rt-dim')}>
      <div
        className={cls('rt-plug-h', (v.focus === node || v.hov === node) && 'lit')}
        ref={v.reg(`h:${cardOf(p.id)}`)}
        onMouseEnter={() => v.setHov(node)}
        onMouseLeave={() => v.setHov(null)}
      >
        <PluginIcon icon={p.icon} size={16} />
        <div className="rt-txt">
          <button type="button" className={cls('rt-name', v.focus === node && 'on')} onClick={() => v.setFocus(v.focus === node ? null : node)}>
            {p.label}
          </button>
        </div>
        <More onClick={(e) => nodeMenu(v, e, node, portsOf(p), p.label)} />
        {(ins.length > 0 || outs.length > 0 || readers.length > 0) && (
          <button type="button" className={cls('rt-chev', closed && 'shut')} onClick={() => v.toggle(`P:${cardOf(p.id)}`)} aria-expanded={!closed} aria-label={p.label}>
            {closed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
          </button>
        )}
        <Dot st={p.state} cause={p.cause} plugin />
      </div>
      {!closed && (ins.length > 0 || outs.length > 0 || readers.length > 0) && (
        <div className="rt-plug-b">
          {at.starts.slice(1).map((r) => (
            <i key={r} className="rt-sep" style={{ gridRow: r + 1 }} />
          ))}
          {!v.phone &&
            at.heads.map((h) => (
              <div key={h.row} className="rt-ttl" style={{ gridRow: h.row + 1 }}>
                <span>{h.ins}</span>
                <span>{h.outs}</span>
              </div>
            ))}
          {ins.map((x) => (
            <div key={x.port} style={{ gridRow: at.rows.get(x.port)! + 1 }} className={cls('rt-row pi', dimmed(v, x.port, node) && 'rt-dim', v.armed === x.port && 'rt-hit')} data-row={x.port}>
              <PortBtn v={v} id={x.port} />
              <div className="rt-txt">
                {x.add ? <Plus size={12} className="rt-pname rt-add" aria-label="+" /> : <span className="rt-pname">{x.name}</span>}
                {v.phone && <Peers v={v} port={x.port} />}
              </div>
              {x.locked && <Lock size={11} className="rt-ico" />}
            </div>
          ))}
          {readers.length > 0 && (
            <div style={{ gridRow: at.read + 1 }} className={cls('rt-row pi', v.armed && 'rt-dim')}>
              <span ref={v.reg(`r:${cardOf(p.id)}`)} className={cls('rt-port rt-read on', readers.some((r) => r.state === 'fault') && 'l-bad')} data-tip={`← ${readers.map((r) => v.m.full(r.from)).join(', ')}`} />
              <div className="rt-txt">
                <span className="rt-pname">{t('Probe')}</span>
              </div>
            </div>
          )}
          {outs.map((x) => (
            <div key={x.port} style={{ gridRow: at.rows.get(x.port)! + 1 }} className={cls('rt-row po', dimmed(v, x.port, node) && 'rt-dim', v.armed === x.port && 'rt-hit')} data-row={x.port}>
              <div className="rt-txt">
                <span className="rt-pname">{x.name}</span>
                {v.phone && <Peers v={v} port={x.port} />}
              </div>
              <PortBtn v={v} id={x.port} />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Une carte vide (ni entrée, ni sortie, ni lecture) n'est pas montrée. */
export const shownPlugins = (v: View) => v.b.plugins.filter((p) => !!v.b.plugin || p.inputs.length > 0 || p.outputs.length > 0 || v.m.readers.some((r) => r.to === p.id));

export function PlugCards({ v }: { v: View }) {
  return (
    <>
      {shownPlugins(v).map((p) => (
        <PlugCard key={p.id} v={v} p={p} />
      ))}
    </>
  );
}

const sideKinds = (v: View, side: 'src' | 'dst') => (side === 'src' ? kindsOf(v.m.sources, SRC_KINDS) : kindsOf(v.m.dests, DST_KINDS));

/** Les types d'un côté (seulement ceux qui sont là), en onglets à liseré, « Tous » d'abord : en bas de
 * la Matrice. */
export function TypeTabs({ v, side }: { v: View; side: 'src' | 'dst' }) {
  return (
    <Tabs
      className="rt-types"
      pos="bottom"
      label={side === 'src' ? t('Sources') : t('Destinations')}
      value={side === 'src' ? v.srcType : v.dstType}
      onChange={(k) => v.setType(side, k)}
      items={[{ id: 'all', label: t('All') }, ...sideKinds(v, side).map((k) => ({ id: k, label: KIND_LABEL[k] ?? k }))]}
    />
  );
}
