// Flux › Routage (remplace Gestion des flux) : trois colonnes, les Sources (entrées du serveur), les
// Plugins (une carte chacun, ses entrées à gauche, ses sorties à droite) et les Destinations (sorties
// du serveur), et les liens entre eux, colorés selon leur état (`GET /api/flows/graph`, relu toutes
// les 2 s et à chaque changement). Un lien direct passe entre les cartes des plugins, jamais dessus.
// Relier : un clic sur un port le sélectionne, un clic sur la cible relie (ou glisser) ; remplacer
// une source le demande d'abord. Tout est immédiat (`POST /api/flows/link`), « Annuler » 5 s après.
// Relier ne touche pas à l'interrupteur d'une destination : coupée, son lien reste gris (un clic sur
// le lien, ou son interrupteur : `PUT /api/flows/enable`). Aussi : couper (clic sur un
// lien), suivre la chaîne d'un flux (clic sur un nom ; un clic à côté ou Échap la quitte), filtrer
// (les types en bas de page), la matrice
// Sources × Destinations, et sur téléphone une colonne à la fois. Seuls les plugins qui tournent
// sont montrés. Un plugin à entrées multiples (Probe) a toujours un port « + » : y relier une source
// lui crée une entrée, couper une entrée la retire. Une ancienne adresse ou un lien d'une autre page ouvre la page, le port
// sélectionné (`#<port>`).
import { useEffect, useMemo, useRef, useState } from 'react';
import { t, Tabs } from '@strata/ui';
import { recall, remember, useRememberedTab } from '../../remember';
import { PageHero } from '../PageHero';
import { useRoutingTarget } from '../flowLinks';
import { chainOf, DST_KINDS, fits, kindOr, kindsOf, portOfHash, SRC_KINDS } from './model';
import { cls, DstList, PlugCards, showDst, showSrc, SrcList, TypeTabs, type View } from './columns';
import { useModel } from './useModel';
import { GridView } from './Grid';
import { Board } from './Board';
import './routing.css';

function PhoneView({ v, col, setCol }: { v: View; col: number; setCol: (c: number) => void }) {
  const body = col === 0 ? <SrcList v={v} /> : col === 1 ? <PlugCards v={v} /> : <DstList v={v} />;
  return (
    <div className="rt-phone rt-fill">
      <section className={cls('st-card rt-col', col === 0 ? 'rt-src' : col === 1 ? 'rt-plg' : 'rt-dst')}>
        <header className="rt-colh">
          <Tabs
            className="rt-cols"
            label={t('Column')}
            value={String(col)}
            onChange={(x) => setCol(Number(x))}
            items={[
              { id: '0', label: t('Sources'), count: v.m.sources.filter((s) => showSrc(v, s)).length },
              { id: '1', label: t('Plugins'), count: v.m.plugins.length },
              { id: '2', label: t('Destinations'), count: v.m.dests.filter((d) => showDst(v, d)).length },
            ]}
          />
        </header>
        {col !== 1 && (
          <header className="rt-colh">
            <TypeTabs v={v} side={col === 0 ? 'src' : 'dst'} />
          </header>
        )}
        <div className="rt-wrap">
          <div className="rt-list">{body}</div>
        </div>
      </section>
    </div>
  );
}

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

/** Ce qui n'est pas « à côté » : un contrôle, un port, un lien, une vignette. */
const AWAY_SKIP = 'button, a, input, label, select, textarea, [role="tab"], [data-port], .rt-lk, .core-input-pic';

const toggled = (s: Set<string>, g: string) => (s.has(g) ? new Set([...s].filter((x) => x !== g)) : new Set([...s, g]));
const readSet = (k: string) => new Set(recall(k, '').split('|').filter(Boolean));

export function RoutingPage() {
  const m = useModel();
  const phone = useNarrow(600);
  const [mode, setMode] = useRememberedTab<'links' | 'grid'>('routage', 'links', ['links', 'grid']);
  const grid = mode === 'grid';
  const [srcPick, setSrcPick] = useRememberedTab<string>('routage.sources', 'all');
  const [dstPick, setDstPick] = useRememberedTab<string>('routage.destinations', 'all');
  const srcType = kindOr(srcPick, kindsOf(m.sources, SRC_KINDS));
  const dstType = kindOr(dstPick, kindsOf(m.dests, DST_KINDS));
  const [focus, setFocus] = useState<string | null>(null);
  const [armed, setArmed] = useState<string | null>(null);
  const [closed, setClosed] = useState<Set<string>>(() => readSet('routage.replies'));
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
    setSrcPick('all');
    setDstPick('all');
    setClosed((s) => new Set([...s].filter((g) => g !== P.group)));
    setPhoneCol(P.col);
    setArmed(P.id);
    requestAnimationFrame(() => requestAnimationFrame(() => document.querySelector(`[data-row="${CSS.escape(P.id)}"]`)?.scrollIntoView({ block: 'center' })));
  }, [want, m.loaded]); // eslint-disable-line react-hooks/exhaustive-deps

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
    setType: (side, k) => (side === 'src' ? setSrcPick(k) : setDstPick(k)),
    srcType,
    dstType,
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
        if (to && fits(m.ix, id, to, m.routes)) m.connect(id, to);
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    },
    reg: () => () => undefined,
  };

  return (
    <>
      <PageHero
        title={t('Routing')}
        tabs={[
          { id: 'links', label: t('Links') },
          { id: 'grid', label: t('Matrix') },
        ]}
        value={mode}
        onTab={(x) => setMode(x as 'links' | 'grid')}
      />
      {grid ? <GridView v={v} /> : phone ? <PhoneView v={v} col={phoneCol} setCol={setPhoneCol} /> : <Board v={v} band={band} setBand={setBand} drag={drag} />}
      {grid && (
        <div className="rt-foot">
          {(['src', 'dst'] as const).map((side) => (
            <div key={side} className="rt-fg">
              <span className="rt-ax">{side === 'src' ? t('Sources') : t('Destinations')}</span>
              <TypeTabs v={v} side={side} pos="bottom" />
            </div>
          ))}
        </div>
      )}
    </>
  );
}
