// Flux › Routage, en liens : les blocs (liens directs en haut, plugins en dessous, libres en bas) et
// les liens dessinés entre leurs ports. La page défile d'un bloc : tout lien reste entier.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { t, tc } from '@strata/ui';
import { blocksOf, cardOf, curve, linkClass, loopPath, type DestNode, type SourceNode } from './model';
import { cls, DstRow, PlugCard, shownPlugins, SrcRow, stLabel, whyNot, type View } from './columns';

/** Un port qu'on glisse : d'où il part, où est la souris. */
export interface Drag {
  id: string;
  el: HTMLElement;
  x: number;
  y: number;
}

interface DrawnLink {
  key: string;
  to: string;
  from: string;
  d: string;
  c: string;
  reader: boolean;
}

interface Geo {
  w: number;
  h: number;
  links: DrawnLink[];
  temp?: string;
}

/** Ce que veut dire un trait. */
export function Legend() {
  const items: [string, string][] = [
    ['ok', tc('plugin', 'Active')],
    ['pre', tc('link', 'Starting')],
    ['bad', t('In fault')],
    ['off', tc('link', 'Cut')],
    ['off reader', t('Read only')],
  ];
  return (
    <div className="rt-legend">
      {items.map(([c, label]) => (
        <span key={c}>
          <svg width="26" height="8" aria-hidden="true">
            <g className={`rt-lk ${c}`}>
              <path className="vis" d="M1,4 L25,4" />
            </g>
          </svg>
          {label}
        </span>
      ))}
    </div>
  );
}

const at = (row: number, span = 1): CSSProperties => ({ gridRow: `${row + 1} / span ${span}` });

/** `action` : à droite dans l'en-tête des Sources, face aux plugins (« Tout relier »). */
export function Board({ v, drag, action }: { v: View; drag: Drag | null; action?: ReactNode }) {
  const board = useRef<HTMLDivElement>(null);
  const [geo, setGeo] = useState<Geo>({ w: 0, h: 0, links: [] });
  const [tip, setTip] = useState<{ x: number; y: number; key: string } | null>(null);
  // Le port estompé survolé pendant qu'un autre est sélectionné : pourquoi il ne se relie pas.
  const [no, setNo] = useState<{ x: number; y: number; port: string } | null>(null);
  const anchors = useRef(new Map<string, HTMLElement>());
  const key = useRef('');
  const frame = useRef(0);
  const { m, b: S } = v;
  const plugins = shownPlugins(v);
  const B = blocksOf({ sources: S.sources, plugins, dests: S.dests, routes: S.routes, readers: S.readers });

  const all = [
    ...Object.entries(S.routes).map(([to, from]) => ({ key: to, to, from, reader: false })),
    ...S.readers.map((r) => ({ key: `${r.from}>${r.to}`, to: r.to, from: r.from, reader: true })),
  ];

  const draw = () => {
    if (!board.current) return;
    const b = board.current.getBoundingClientRect();
    const els = anchors.current;
    const box = (el: HTMLElement) => {
      const r = el.getBoundingClientRect();
      return { left: r.left - b.left, right: r.right - b.left, top: r.top - b.top, mid: r.top + r.height / 2 - b.top, x: r.left + r.width / 2 - b.left };
    };
    // Un port (`p:<plugin>` : celui de ce qu'il lit) ; d'un bloc replié : le bord de son en-tête.
    const pt = (p: string) => {
      const own = els.get(p);
      if (own) return box(own);
      const read = p.startsWith('p:') && els.get(`r:${p.slice(2)}`);
      if (read) return box(read);
      const plug = p.startsWith('p:') ? p.slice(2) : m.ix.get(p)?.plugin && m.ix.get(p)!.node.slice(2);
      const head = plug ? els.get(`h:${plug}`) : undefined;
      if (!head) return null;
      const r = box(head);
      return { ...r, x: m.ix.get(p)?.emits ? r.right : r.left };
    };
    const links: DrawnLink[] = [];
    // Dans le routage d'un plugin, les ports des autres sont dans les colonnes : pas de détour.
    const loops = S.plugin ? [] : all.filter((l) => m.ix.get(l.from)?.col === 1 && !l.to.startsWith('d:') && pt(l.from) && pt(l.to));
    const gap = Math.min(5, 36 / Math.max(1, loops.length));
    const gapY = Math.min(5, 14 / Math.max(1, loops.length));
    for (const l of all) {
      const Z = pt(l.to);
      if (!Z) continue;
      const lost = l.from.startsWith('?:');
      const A = lost ? { ...Z, x: Z.x - 48 } : l.from.startsWith('s:') && l.to.startsWith('d:') ? els.has(`a:${l.to}`) ? box(els.get(`a:${l.to}`)!) : null : pt(l.from);
      if (!A) continue;
      const n = loops.indexOf(l);
      let d = curve(A.x, A.mid, Z.x, Z.mid);
      if (n >= 0) {
        // Entre la carte visée et celle du dessus, puis chaque lien à côté de l'autre.
        const plug = l.to.startsWith('p:') ? l.to.slice(2) : m.ix.get(l.to)!.node.slice(2);
        const card = box(els.get(`h:${plug}`)!);
        d = loopPath(A.x, A.mid, Z.x, Z.mid, card.top - 3 - gapY * (n + 1), card.left - 22 - gap * n, card.right + 28 + gap * n);
      }
      const hi = v.chain ? v.chain.links.has(l.key) : v.armed ? l.to === v.armed || l.from === v.armed : false;
      const dim = (v.chain && !v.chain.links.has(l.key)) || (v.armed && !hi);
      const st = l.reader ? (m.readers.find((r) => r.from === l.from && r.to === l.to)?.state ?? 'active') : m.linkSt(l.to);
      links.push({ key: l.key, to: l.to, from: l.from, d, reader: l.reader, c: cls(linkClass(st), l.reader && 'reader', hi && 'hi', dim && 'dim') });
    }
    let temp: string | undefined;
    if (drag) {
      const A = box(drag.el);
      const x = drag.x - b.left;
      const y = drag.y - b.top;
      temp = m.ix.get(drag.id)?.emits ? curve(A.x, A.mid, x, y) : curve(x, y, A.x, A.mid);
    }
    const g: Geo = { w: b.width, h: b.height, links, temp };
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
    // La molette pendant qu'on glisse un port.
    addEventListener('scroll', schedule, true);
    return () => {
      ro.disconnect();
      removeEventListener('scroll', schedule, true);
      cancelAnimationFrame(frame.current);
    };
  }, [schedule]);

  const head = (side: 'src' | 'dst', more?: ReactNode) => (
    <header>
      <h2 className="rt-ax">{side === 'src' ? t('Sources') : t('Destinations')}</h2>
      {more && <span className="rt-act">{more}</span>}
    </header>
  );
  const free = (rows: (SourceNode | DestNode)[], row: (n: never) => ReactNode, title = S.plugin ? tc('flows', 'Available') : t('Unlinked')) =>
    rows.length > 0 && (
      <>
        <div className="rt-free">
          {title} <span className="st-count">{rows.length}</span>
        </div>
        {rows.map((n) => row(n as never))}
      </>
    );
  const src = (s: SourceNode) => <SrcRow key={s.id} v={v} s={s} />;
  const dst = (d: DestNode) => <DstRow key={d.id} v={v} d={d} />;

  let line = 0;
  const pairs = B.pairs.map((p) => {
    const row = line;
    const n = p.dsts.length;
    line += n;
    return { ...p, row, n };
  });
  const lost = B.lostS.length + B.lostD.length > 0;
  const rows = B.lanes.length + (lost ? 1 : 0) + 2;
  const shown = tip ? geo.links.find((l) => l.key === tip.key) : undefined;
  const tipLink = shown && !shown.reader ? m.g.links.find((l) => l.to === shown.to) : shown ? m.readers.find((r) => `${r.from}>${r.to}` === shown.key) : undefined;
  const why = no && v.armed ? whyNot(v, no.port) : '';
  const overPort = (e: React.MouseEvent) => {
    const port = v.armed ? (e.target as Element).closest<HTMLElement>('[data-row]')?.dataset.row : undefined;
    if (!port) return setNo(null);
    const r = board.current!.getBoundingClientRect();
    setNo({ port, x: e.clientX - r.left, y: e.clientY - r.top });
  };
  return (
    <div ref={board} className="rt-board" onMouseMove={overPort} onMouseLeave={() => setNo(null)}>
      {B.direct && (
        <div className="rt-top">
          <section className="st-card rt-col rt-src">
            {head('src')}
            <div className="rt-lines">
              {pairs.map((p) => (
                <div key={p.id} style={at(p.row, p.n)}>
                  <SrcRow v={v} s={p.src} tos={p.dsts.map((d) => d.id)} />
                </div>
              ))}
            </div>
          </section>
          <section className="st-card rt-col rt-dst">
            {head('dst')}
            <div className="rt-lines">
              {pairs.flatMap((p) =>
                p.dsts.map((d, i) => (
                  <div key={d.id} style={at(p.row + i)}>
                    {dst(d)}
                  </div>
                )),
              )}
            </div>
          </section>
        </div>
      )}
      <div className="rt-lanes" style={{ gridTemplateRows: `42px ${'auto '.repeat(rows - 2)}1fr` }}>
        <section className="st-card rt-col rt-src" style={{ gridRow: `1 / ${rows + 1}` }}>
          {head('src', action)}
        </section>
        <section className="st-card rt-col rt-dst" style={{ gridRow: `1 / ${rows + 1}` }}>
          {head('dst')}
        </section>
        {B.lanes.map(({ plugin: p, srcs, dsts }, i) => {
          // En face des ports ; d'une carte repliée ou sans port, en face de son en-tête.
          const flat = v.closed.has(`P:${cardOf(p.id)}`) || (p.inputs.length + p.outputs.length === 0 && !m.readers.some((r) => r.to === p.id));
          const cell = cls('rt-lines', !flat && 'ports', i === 0 && 'first');
          const row = (n: number, k: number) => at(flat ? k : n);
          return [
            <div key={`s${p.id}`} className={cls(cell, 'rt-src')} style={{ gridRow: i + 2 }}>
              {srcs.map((x, k) => (
                <div key={x.node.id} style={row(x.row, k)}>
                  {src(x.node)}
                </div>
              ))}
            </div>,
            <div key={p.id} className="rt-plg" style={{ gridRow: i + 2 }}>
              <PlugCard v={v} p={p} first={i === 0} />
            </div>,
            <div key={`d${p.id}`} className={cls(cell, 'rt-dst')} style={{ gridRow: i + 2 }}>
              {dsts.map((x, k) => (
                <div key={x.node.id} style={row(x.row, k)}>
                  {dst(x.node)}
                </div>
              ))}
            </div>,
          ];
        })}
        {lost && (
          <>
            <div className="rt-src" style={{ gridRow: rows - 1 }}>
              {B.lostS.map(src)}
            </div>
            <div className="rt-dst" style={{ gridRow: rows - 1 }}>
              {B.lostD.map(dst)}
            </div>
          </>
        )}
        <div className="rt-src" style={{ gridRow: rows }}>
          {free(B.freeS, src)}
        </div>
        <div className="rt-dst" style={{ gridRow: rows }}>
          {free(B.freeD.filter((d) => !m.routes[d.id]), dst)}
          {free(B.freeD.filter((d) => m.routes[d.id]), dst, t('Used elsewhere'))}
        </div>
      </div>
      <svg className="rt-links" viewBox={`0 0 ${geo.w || 1} ${geo.h || 1}`} preserveAspectRatio="none">
        {geo.links.map((l) => (
          <g key={l.key} className={`rt-lk ${l.c}`} data-to={l.to}>
            <path className="vis" d={l.d} />
            <path
              className="hit"
              d={l.d}
              onClick={(e) => !l.reader && m.linkMenu(e, l.to)}
              onMouseMove={(e) => {
                const r = board.current!.getBoundingClientRect();
                setTip({ key: l.key, x: e.clientX - r.left, y: e.clientY - r.top });
              }}
              onMouseLeave={() => setTip(null)}
            />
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
      {no && why && (
        <div className="rt-linktip why" role="tooltip" style={{ left: no.x, top: no.y }}>
          {why}
        </div>
      )}
    </div>
  );
}

/** Les éléments repérés (ports, en-têtes des cartes) : une fonction stable par nom. */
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
