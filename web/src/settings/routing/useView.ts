// L'état du tableau du Routage (le flux suivi, le port sélectionné, ce qu'on glisse) : le même pour
// Flux › Routage et pour l'onglet Flux d'un plugin.
import { useEffect, useMemo, useRef, useState } from 'react';
import { recall, remember } from '../../remember';
import type { Drag } from './Board';
import type { View } from './columns';
import { chainOf, fits, type Scope } from './model';
import type { Model } from './useModel';

/** Ce qui n'est pas « à côté » : un contrôle, un port, un lien, une vignette. */
const AWAY_SKIP = 'button, a, input, label, select, textarea, [role="tab"], [data-port], .rt-lk, .core-input-pic';

const toggled = (s: Set<string>, g: string) => (s.has(g) ? new Set([...s].filter((x) => x !== g)) : new Set([...s, g]));
const readSet = (k: string) => new Set(recall(k, '').split('|').filter(Boolean));

/** `b` : ce que montre le tableau ; `types` : le type choisi de chaque côté de la Matrice. */
export function useView(m: Model, b: Scope, phone: boolean, types: Pick<View, 'srcType' | 'dstType' | 'setType' | 'side'>) {
  const [focus, setFocus] = useState<string | null>(null);
  const [armed, setArmed] = useState<string | null>(null);
  const [closed, setClosed] = useState<Set<string>>(() => (b.plugin ? new Set() : readSet('routage.replies')));
  const [peek, setPeek] = useState<Record<string, boolean>>({});
  const [drag, setDrag] = useState<Drag | null>(null);
  const [hov, setHov] = useState<string | null>(null);
  const dragged = useRef(0);
  const chain = useMemo(() => chainOf(m.ix, b.routes, b.readers, focus), [m.ix, b, focus]);
  const toggle = (g: string) =>
    setClosed((s) => {
      const n = toggled(s, g);
      if (!b.plugin) remember('routage.replies', [...n].join('|'));
      return n;
    });
  const disarm = () => setArmed(null);

  // Hors d'un port (et hors des onglets du téléphone, pour aller à la cible) : le port sélectionné
  // l'est plus. Un clic à côté (hors d'un bouton, d'un lien, d'un menu) quitte aussi le flux suivi.
  // Échap aussi.
  useEffect(() => {
    const away = (e: PointerEvent) => {
      const el = e.target as Element;
      if (el.closest('.st-menu, .st-modal-back, .st-toasts')) return;
      if (!el.closest(AWAY_SKIP)) setFocus(null);
      if (el.closest('[data-port], .st-ltabs')) return;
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

  const v: View = {
    m,
    b,
    ...types,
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
      if (armed && armed !== id && fits(m.ix, armed, id, m.routes)) {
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
      const el = e.currentTarget as HTMLElement;
      let on = false;
      const move = (ev: PointerEvent) => {
        if (!on && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 5) return;
        if (!on) {
          on = true;
          setArmed(id);
        }
        setDrag({ id, el, x: ev.clientX, y: ev.clientY });
      };
      const up = (ev: PointerEvent) => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        if (!on) return;
        dragged.current = Date.now();
        setDrag(null);
        setArmed(null);
        const to = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest<HTMLElement>('[data-port]')?.dataset.port;
        if (to && fits(m.ix, id, to, m.routes)) m.connect(id, to);
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    },
    reg: () => () => undefined,
  };

  return { v, drag, setArmed, setClosed };
}
