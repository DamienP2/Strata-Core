// Flux › Routage, en liens : les trois colonnes et les liens dessinés entre elles.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowDown, ArrowUp, ChevronsLeftRight, ChevronsRightLeft } from 'lucide-react';
import { IconButton, t } from '@strata/ui';
import { PluginIcon } from '../hardware/Dest';
import { curve, directPath, lanesOf, linkClass, loopPath, placeInLanes, type PluginNode } from './model';
import { cls, dimmed, DstList, livePlug, PlugCards, showDst, showSrc, SrcList, stLabel, TypeTabs, type View } from './columns';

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

export function Board({ v, band, setBand, drag }: { v: View; band: boolean; setBand: (b: boolean) => void; drag: { id: string; x: number; y: number } | null }) {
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
    if (n?.type === 'plugin') return livePlug(v, n.plugin);
    const P = m.ix.get(p);
    const plug = P?.plugin && livePlug(v, P.plugin) ? (m.nodes.get(`p:${P.plugin}`) as PluginNode | undefined) : undefined;
    return !!plug;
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
      if (v.closed.has(P.group)) return [`h:${P.plugin}`, P.emits ? 'R' : 'L'];
      return [p, 'C'];
    }
    if (v.closed.has(P.group)) return [`g:${P.group}`, 'C'];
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
    if (!l.reader) m.linkMenu(e, l.to);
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
  const col = (i: 0 | 2, body: ReactNode) => (
    <section className={cls('st-card rt-col', i === 0 ? 'rt-src' : 'rt-dst')} style={{ gridColumn: i * 2 + 1 }}>
      <header className="rt-colh">
        <h2 className="rt-ax">{i === 0 ? t('Sources') : t('Destinations')}</h2>
        <TypeTabs v={v} side={i === 0 ? 'src' : 'dst'} />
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
      {col(0, <SrcList v={v} />)}
      {band ? (
        <section ref={mid} className="st-card rt-col rt-plg band" style={{ gridColumn: 3 }}>
          <header>
            <IconButton ghost tip={t('Plugins')} icon={<ChevronsLeftRight size={15} />} onClick={() => setBand(false)} />
          </header>
          <div className="rt-wrap">
            <div ref={lists[1]} className="rt-list">
              {m.plugins.map((p) => (
                <button key={p.id} type="button" ref={v.reg(`b:${p.plugin}`)} data-card className={cls('rt-bandico', dimmed(v, null, p.id) && 'rt-dim')} data-tip={p.label} onClick={() => setBand(false)}>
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
            <h2 className="rt-ax">{t('Plugins')}</h2>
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
      {col(2, <DstList v={v} />)}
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
