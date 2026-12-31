// Le plateau en trois dimensions dans une page : on le tourne au doigt ou à la molette, on y choisit ce qu'on touche,
// et on déplace ce que la page laisse déplacer. three.js n'est chargé qu'ici.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { Hit, Model, Plateau, State, View } from './plateau';
import type { Mood } from './set';
import './stage.css';

export interface Tag {
  key: string;
  at: [number, number, number];
  node: ReactNode;
}
export interface Shown {
  /** Ce que montre un écran (null : éteint), et sa lueur. */
  image: HTMLCanvasElement | null;
  glow?: string;
}
interface Props {
  model: Model;
  mood: Mood;
  state?: State;
  view?: Partial<View>;
  tags?: Tag[];
  /** À chaque image : ce que montrent les écrans. */
  screens?: () => Record<string, Shown>;
  onPick?: (h: Hit | null) => void;
  /** Ce qui se déplace, et où il va ; `end` : on l'a lâché. */
  moves?: Hit['kind'][];
  onMove?: (h: Hit, x: number, z: number, end: boolean) => void;
  onDecor?: (size: { w: number; d: number } | null) => void;
  /** Faux : on ne le tourne pas. */
  free?: boolean;
  fps?: number;
  className?: string;
}
interface Drag {
  x: number;
  y: number;
  turn: number;
  tilt: number;
  moved: boolean;
  what: Hit | null;
  /** Ce qu'on déplace : sa hauteur, son écart avec le doigt, où il en est. */
  held?: { h: Hit; y: number; dx: number; dz: number; to: { x: number; z: number } };
}

const spotOf = (m: Model, h: Hit): { x: number; y: number; z: number } | null => {
  if (h.kind === 'cam') {
    const c = m.cams.find((x) => x.id === h.id);
    return c ? { x: c.x, y: c.h, z: c.z } : null;
  }
  if (h.kind === 'seat') return { x: 0, y: 0.75, z: 0 };
  if (h.kind === 'turn') return { x: 0, y: 0.08, z: 0 };
  return (h.kind === 'lamp' ? m.lamps : m.screens).find((x) => x.id === h.id) ?? null;
};

export function Stage3D(props: Props) {
  const { view, tags = [], free = true, className = '' } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const over = useRef<HTMLDivElement>(null);
  const [p, setP] = useState<Plateau | null>(null);
  const cur = useRef(props);
  cur.current = props;
  const fps = props.fps ?? 60;
  useEffect(() => {
    let made: Plateau | null = null;
    let gone = false;
    void import('./plateau').then((m) => {
      if (gone || !canvas.current) return;
      try {
        made = new m.Plateau(canvas.current);
      } catch {
        return; // Pas de carte graphique : la page reste utilisable sans l'image.
      }
      made.look(cur.current.view ?? {}, true);
      made.onDecor = (s) => cur.current.onDecor?.(s);
      const me = made;
      me.onFrame = () => {
        const all = cur.current.screens?.();
        for (const s of cur.current.model.screens) if (all) me.media(s.id, all[s.id]?.image ?? null, all[s.id]?.glow);
        cur.current.tags?.forEach((g, i) => {
          const e = over.current?.children[i] as HTMLElement | undefined;
          if (!e) return;
          const [x, y] = me.px(...g.at);
          e.style.transform = `translate(${x}px, ${y}px) translate(-50%, -100%)`;
          e.style.visibility = 'visible';
        });
      };
      me.run(fps);
      setP(me);
    });
    return () => {
      gone = true;
      made?.stop();
    };
  }, [fps]);
  const key = JSON.stringify(props.model);
  useEffect(() => p?.set(cur.current.model), [p, key]);
  const light = JSON.stringify(props.mood);
  useEffect(() => p?.light(cur.current.mood), [p, light]);
  useEffect(() => p?.show(props.state ?? {}));
  const from = JSON.stringify(view ?? {});
  useEffect(() => p?.look(cur.current.view ?? {}), [p, from]);

  const drag = useRef<Drag | null>(null);
  const spot = (e: React.PointerEvent) => {
    const r = e.currentTarget.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top] as const;
  };
  const down = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!p || e.button) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const [x, y] = spot(e);
    const what = p.hit(x, y);
    drag.current = { x: e.clientX, y: e.clientY, turn: p.view.turn, tilt: p.view.tilt, moved: false, what };
    const at = what && props.moves?.includes(what.kind) ? spotOf(props.model, what) : null;
    // Une place et une orientation suivent le doigt autour de leur centre.
    const pointed = what?.kind === 'seat' || what?.kind === 'turn';
    const here = at && p.at(x, y, at.y);
    if (what && at && here) drag.current.held = { h: { kind: what.kind, id: what.id }, y: at.y, dx: pointed ? 0 : at.x - here.x, dz: pointed ? 0 : at.z - here.z, to: at };
  };
  const move = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const d = drag.current;
    if (!d || !p) return;
    const [dx, dy] = [e.clientX - d.x, e.clientY - d.y];
    if (Math.hypot(dx, dy) > 5) d.moved = true;
    if (!d.moved) return;
    if (d.held) {
      const at = p.at(...spot(e), d.held.y);
      if (at) props.onMove?.(d.held.h, (d.held.to = { x: at.x + d.held.dx, z: at.z + d.held.dz }).x, d.held.to.z, false);
    } else if (free) p.look({ turn: Math.max(3, Math.min(87, d.turn + dx * 0.22)), tilt: Math.max(14, Math.min(82, d.tilt + dy * 0.16)) });
  };
  const up = () => {
    const d = drag.current;
    drag.current = null;
    if (!d) return;
    if (d.held && d.moved) props.onMove?.(d.held.h, d.held.to.x, d.held.to.z, true);
    if (!d.moved || d.held) props.onPick?.(d.what && { kind: d.what.kind, id: d.what.id });
  };
  return (
    <div className={`s3d ${className}`}>
      <canvas
        ref={canvas}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
        onWheel={(e) => free && p && p.look({ size: Math.max(2.2, Math.min(10, p.view.size * (1 + e.deltaY * 0.001))) })}
      />
      <div className="s3d-tags" ref={over}>
        {tags.map((g) => (
          <div key={g.key} style={{ visibility: 'hidden' }}>
            {g.node}
          </div>
        ))}
      </div>
    </div>
  );
}
