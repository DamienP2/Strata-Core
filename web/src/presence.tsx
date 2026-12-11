// Qui est là : chaque onglet dit au Core sa page et s'il sert (actif : touché depuis moins de 2 min,
// onglet visible) ; la barre du haut montre les autres personnes sur la même page, et où sont les
// autres (voir presence.rs). Relu dès que la présence change sur le serveur (révision `presence`).
import { useEffect, useRef, useState } from 'react';
import { t } from '@strata/ui';
import { api } from './api';
import { useResource } from './resource';
import { pageLabel } from './pages';

/** L'identifiant de cet onglet (gardé s'il se recharge). */
export const TAB: string = (() => {
  const make = () => Math.random().toString(36).slice(2, 12);
  try {
    let id = sessionStorage.getItem('strata.tab');
    if (!id) {
      id = make();
      sessionStorage.setItem('strata.tab', id);
    }
    return id;
  } catch {
    return make();
  }
})();

/** Sans action depuis ce temps : inactif. */
const IDLE_MS = 2 * 60_000;

/** Dit au Core la page de cet onglet et s'il sert : à chaque changement, et toutes les 15 s. */
export function usePresenceBeat(signedIn: boolean, path: string) {
  const last = useRef(Date.now());
  const sent = useRef('');
  const send = useRef<(force?: boolean) => void>(() => {});
  send.current = (force = false) => {
    if (!signedIn) return;
    const idle = Date.now() - last.current;
    const active = !document.hidden && idle < IDLE_MS;
    const key = `${path}|${active}`;
    if (!force && key === sent.current) return;
    sent.current = key;
    void api('POST', '/api/presence', { tab: TAB, page: path, active, idleMs: idle }).catch(() => {
      sent.current = '';
    });
  };
  useEffect(() => send.current(true), [signedIn, path]);
  useEffect(() => {
    if (!signedIn) return;
    let moved = 0;
    const touch = (e: Event) => {
      // Un mouvement de souris compte, une fois par seconde au plus.
      if (e.type === 'pointermove') {
        const now = Date.now();
        if (now - moved < 1000) return;
        moved = now;
      }
      last.current = Date.now();
      send.current();
    };
    const events = ['pointerdown', 'pointermove', 'keydown', 'wheel', 'touchstart'];
    for (const e of events) addEventListener(e, touch, { passive: true, capture: true });
    const vis = () => send.current();
    document.addEventListener('visibilitychange', vis);
    // L'onglet se ferme : parti tout de suite.
    const gone = () => {
      try {
        navigator.sendBeacon('/api/presence', new Blob([JSON.stringify({ tab: TAB, gone: true })], { type: 'application/json' }));
      } catch {
        /* le serveur l'oubliera dans 30 s */
      }
    };
    addEventListener('pagehide', gone);
    // Le battement : toutes les 15 s, et l'inactivité vue à temps.
    const id = setInterval(() => send.current(true), 15_000);
    const idle = setInterval(() => send.current(), 5_000);
    return () => {
      for (const e of events) removeEventListener(e, touch, { capture: true });
      document.removeEventListener('visibilitychange', vis);
      removeEventListener('pagehide', gone);
      clearInterval(id);
      clearInterval(idle);
    };
  }, [signedIn]);
}

interface Spot {
  page: string;
  active: boolean;
  since: number;
}
interface Person {
  id: string;
  name: string;
  pages: Spot[];
}

const COLORS = ['#6d74f5', '#d9822b', '#2f9e7a', '#c04f8a', '#3b8fd9', '#9a6ad6', '#c9a227', '#d8574a'];

/** La couleur d'une personne (toujours la même). */
export function personColor(id: string): string {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return COLORS[h % COLORS.length];
}

/** Le rond d'une personne : son initiale sur sa couleur. */
export function Avatar({ id, name, size, children }: { id: string; name: string; size?: number; children?: React.ReactNode }) {
  return (
    <span className="core-av" style={{ background: id ? personColor(id) : 'var(--panel-3)', width: size, height: size }}>
      {(name.trim()[0] ?? '?').toUpperCase()}
      {children}
    </span>
  );
}

/** « 4 min », « 1 h 05 ». */
function since(ms: number): string {
  const m = Math.floor(Math.max(0, Date.now() - ms) / 60_000);
  if (m < 60) return t('{n} min', { n: Math.max(1, m) });
  return t('{h} h {m}', { h: Math.floor(m / 60), m: String(m % 60).padStart(2, '0') });
}

/** Les autres personnes sur cette page (en pile), et où sont les autres (au clic). Rien si personne. */
export function Presence({ path, apps }: { path: string; apps: Record<string, string> }) {
  const res = useResource<{ me: string; people: Person[] }>('/api/presence', 'presence', { quiet: true });
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  // Les durées avancent.
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 30_000);
    return () => clearInterval(id);
  }, []);
  useEffect(() => {
    if (!open) return;
    const out = (e: PointerEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    addEventListener('pointerdown', out);
    addEventListener('keydown', esc);
    return () => {
      removeEventListener('pointerdown', out);
      removeEventListener('keydown', esc);
    };
  }, [open]);
  const others = (res.data?.people ?? []).filter((p) => p.id !== res.data?.me);
  const here = others.map((p) => ({ p, spot: p.pages.find((s) => s.page === path) })).filter((x) => x.spot) as { p: Person; spot: Spot }[];
  const away = others.filter((p) => !p.pages.some((s) => s.page === path) && p.pages.length);
  useEffect(() => {
    if (!here.length) setOpen(false);
  }, [here.length]);
  if (!here.length) return null;
  const state = (s: Spot) => (s.active ? t('presence|Active') : t('Idle for {d}', { d: since(s.since) }));
  return (
    <div className="core-pr" ref={box}>
      <button type="button" className="core-pr-stack" aria-expanded={open} title={here.map((x) => x.p.name).join(', ')} onClick={() => setOpen((o) => !o)}>
        {here.slice(0, 4).map(({ p, spot }) => (
          <Avatar key={p.id} id={p.id} name={p.name}>
            <i className={spot.active ? 'on' : ''} />
          </Avatar>
        ))}
        {here.length > 4 && <span className="core-av core-av-more">+{here.length - 4}</span>}
      </button>
      {open && (
        <div className="core-pr-pop" role="dialog">
          <div className="core-pr-sep">{t('On this page')}</div>
          {here.map(({ p, spot }) => (
            <div key={p.id} className="core-pr-row">
              <Avatar id={p.id} name={p.name} />
              <span>
                {p.name}
                <small>{state(spot)}</small>
              </span>
            </div>
          ))}
          {away.length > 0 && <div className="core-pr-sep">{t('Elsewhere')}</div>}
          {away.map((p) => (
            <div key={p.id} className="core-pr-row">
              <Avatar id={p.id} name={p.name} />
              <span>
                {p.name}
                <small>{pageLabel(p.pages[0].page, apps)}</small>
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
