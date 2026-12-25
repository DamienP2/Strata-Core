// Flux › Routage : ce que montre la page (`View`) et les colonnes (sources, plugins,
// destinations), en liens et sur téléphone.
import type { ReactNode } from 'react';
import { ArrowRight, ChevronDown, ChevronRight, Ellipsis, Lock, Plus, Spline, Unlink } from 'lucide-react';
import { IconButton, openContextMenu, Switch, t, Tabs, tc, type MenuEntry } from '@strata/ui';
import { PluginIcon } from '../hardware/Dest';
import { Preview } from '../hardware/Inputs';
import { chainOf, DST_KINDS, fits, KIND_LABEL, kindsOf, SRC_KINDS, type DestNode, type PluginNode, type SourceNode, type St } from './model';
import type { Model } from './useModel';

export const cls = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');
const DOT: Record<St, string> = { active: 'st-dot ok', standby: 'st-dot rt-idle', warming: 'st-dot rt-warm', fault: 'st-dot bad', off: 'st-dot' };

/** Le mot d'un état ; un plugin, au masculin (« Actif », « Désactivé »). */
export const stLabel = (s: St, plugin?: boolean) => (plugin ? { active: tc('plugin', 'Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: t('Disabled') } : { active: t('Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: t('Cut') })[s];

export const Dot = ({ st, cause, plugin }: { st: St; cause?: string; plugin?: boolean }) => <span className={DOT[st]} data-tip={cause || stLabel(st, plugin)} />;

export interface View {
  m: Model;
  setType: (side: 'src' | 'dst', k: string) => void;
  /** Le type montré de chaque côté (`all` : tous). */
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
  reg: (id: string) => (el: HTMLElement | null) => void;
}

export const showSrc = (v: View, s: SourceNode, type = v.srcType) => type === 'all' || s.kind === type;
export const showDst = (v: View, d: DestNode, type = v.dstType) => type === 'all' || d.kind === type;

/** Un plugin montré (il tourne). */
export const livePlug = (v: View, plugin?: string) => !!plugin && v.m.plugins.some((p) => p.plugin === plugin);

const portsOf = (p: PluginNode) => [...p.inputs.map((x) => x.port), ...p.outputs.map((x) => x.port)];

/** Estompé : hors de la chaîne suivie, ou pas reliable au port sélectionné. */
export function dimmed(v: View, port: string | null, node: string) {
  if (v.chain && !(v.chain.nodes.has(node) && (!port || port.startsWith('s:') || port.startsWith('d:') || v.chain.ports.has(port) || v.focus === node))) return true;
  if (v.armed && port && v.armed !== port && !fits(v.m.ix, v.armed, port, v.m.routes)) return true;
  return false;
}

function PortBtn({ v, id }: { v: View; id: string }) {
  const { m } = v;
  const P = m.ix.get(id);
  if (!P) return null;
  const on = m.linked(id);
  const ok = !!v.armed && v.armed !== id && fits(m.ix, v.armed, id, m.routes);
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
  items.push({ label: t('Follow the flow'), icon: <Spline size={14} />, onClick: () => v.setFocus(v.focus === node ? null : node) });
  if (ports.some((p) => v.m.routes[p] || v.m.usersOf(p).some((u) => !u.startsWith('p:')))) items.push({ label: t('Cut it'), icon: <Unlink size={14} />, onClick: () => void v.m.cutAll(ports, name) });
  openContextMenu(e, items);
}

/** Un groupe repliable (un type de flux) ; replié, ses liens arrivent sur son en-tête. */
function Group({ v, gkey, label, n, side, children }: { v: View; gkey: string; label: string; n: number; side: 'src' | 'dst'; children: ReactNode }) {
  const closed = v.closed.has(gkey);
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
    <div className={cls('rt-row', s.state === 'standby' && 'idle', dimmed(v, port, port) && 'rt-dim', v.armed === port && 'rt-hit')} data-row={port}>
      <Thumb v={v} src={s.preview} peekId={port} live={s.state === 'active' || s.state === 'warming'} />
      <div className="rt-txt">
        <button type="button" className={cls('rt-name', v.focus === port && 'on')} data-tip={s.name !== s.label ? s.name : undefined} onClick={() => v.setFocus(v.focus === port ? null : port)}>
          {s.label}
        </button>
        {v.phone && <Peers v={v} port={port} />}
      </div>
      {s.nmos && <span className="rt-note">NMOS</span>}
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
    <div className={cls('rt-row', dimmed(v, port, port) && 'rt-dim', v.armed === port && 'rt-hit')} data-row={port}>
      <PortBtn v={v} id={port} />
      <Thumb v={v} src={from?.type === 'source' ? from.preview : undefined} live={d.state === 'active' && from?.type === 'source' && from.state === 'active'} />
      <div className="rt-txt">
        <button type="button" className={cls('rt-name', v.focus === port && 'on')} onClick={() => v.setFocus(v.focus === port ? null : port)}>
          {d.label}
        </button>
        {v.phone && <Peers v={v} port={port} />}
      </div>
      {d.nmos && <span className="rt-note">NMOS</span>}
      {d.cause === 'noir' && <span className="rt-note">{t('Black')}</span>}
      <Dot st={d.state} cause={d.cause} />
      {v.m.switchable(port) && (
        <span className="rt-sw">
          <Switch checked={d.enabled} title={d.enabled ? t('Turn off') : t('Turn on')} onChange={(on) => void v.m.enable(port, on)} />
        </span>
      )}
      <More onClick={(e) => nodeMenu(v, e, port, [port], d.label)} />
    </div>
  );
}

export function SrcList({ v }: { v: View }) {
  const kinds = kindsOf(v.m.sources, SRC_KINDS);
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

export function DstList({ v }: { v: View }) {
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
export function PlugCards({ v }: { v: View }) {
  return (
    <>
      {v.m.plugins.map((p) => {
        const node = p.id;
        const ins = p.inputs;
        const outs = p.outputs;
        const reads = v.m.readers.some((r) => r.to === node);
        if (!ins.length && !outs.length && !reads) return null;
        const closed = v.closed.has(`P:${p.plugin}`);
        return (
          <div key={p.id} className={cls('rt-pcard', dimmed(v, null, node) && 'rt-dim')} data-card>
            <div
              className={cls('rt-plug-h', (v.focus === node || v.hov === node) && 'lit')}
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
              <Dot st={p.state} cause={p.cause} plugin />
              <More onClick={(e) => nodeMenu(v, e, node, portsOf(p), p.label)} />
            </div>
            {!closed && (ins.length > 0 || outs.length > 0) && (
              <div className="rt-plug-b">
                <div>
                  {ins.map((x) => (
                    <div key={x.port} className={cls('rt-row pi', dimmed(v, x.port, node) && 'rt-dim', v.armed === x.port && 'rt-hit')} data-row={x.port}>
                      <PortBtn v={v} id={x.port} />
                      <div className="rt-txt">
                        {x.add ? <Plus size={12} className="rt-pname rt-add" aria-label="+" /> : <span className="rt-pname">{x.name}</span>}
                        {v.phone && <Peers v={v} port={x.port} />}
                      </div>
                      {x.locked && <Lock size={11} className="rt-ico" />}
                    </div>
                  ))}
                </div>
                <div>
                  {outs.map((x) => (
                    <div key={x.port} className={cls('rt-row po', dimmed(v, x.port, node) && 'rt-dim', v.armed === x.port && 'rt-hit')} data-row={x.port}>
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

const sideKinds = (v: View, side: 'src' | 'dst') => (side === 'src' ? kindsOf(v.m.sources, SRC_KINDS) : kindsOf(v.m.dests, DST_KINDS));

/** Les types d'un côté (seulement ceux qui sont là), en onglets à liseré, « Tous » d'abord : dans
 * l'en-tête de sa colonne (Liens), ou en bas de page (Matrice, qui n'a pas de colonnes). */
export function TypeTabs({ v, side, pos = 'top' }: { v: View; side: 'src' | 'dst'; pos?: 'top' | 'bottom' }) {
  return (
    <Tabs
      className="rt-types"
      pos={pos}
      label={side === 'src' ? t('Sources') : t('Destinations')}
      value={side === 'src' ? v.srcType : v.dstType}
      onChange={(k) => v.setType(side, k)}
      items={[{ id: 'all', label: t('All') }, ...sideKinds(v, side).map((k) => ({ id: k, label: KIND_LABEL[k] ?? k }))]}
    />
  );
}
