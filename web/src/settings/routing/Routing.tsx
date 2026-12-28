// Flux › Routage (remplace Gestion des flux) : en haut les liens directs (Sources, Destinations, une
// ligne par lien) ; en dessous les Plugins (une carte chacun, ses entrées à gauche, ses sorties à
// droite), leurs sources et leurs destinations en face ; en bas, ce qui n'est relié à rien. Les liens
// sont colorés selon leur état (`GET /api/flows/graph`, relu toutes les 2 s et à chaque changement),
// la légende est dans l'en-tête.
// Relier : un clic sur un port le sélectionne, un clic sur la cible relie (ou glisser) ; remplacer
// une source le demande d'abord. Tout est immédiat (`POST /api/flows/link`), « Annuler » 5 s après.
// Aussi : couper, activer ou désactiver (clic sur un lien : `PUT /api/flows/enable`), suivre la chaîne
// d'un flux (clic sur un nom ; un clic à côté ou Échap la quitte), filtrer (les types en tête des
// blocs), la matrice Sources × Destinations, et sur téléphone une colonne à la fois. Seuls les plugins
// qui tournent sont montrés. Un plugin à entrées multiples a toujours un port « + » : y relier une
// source lui crée une entrée, couper une entrée la retire. Une ancienne adresse ou un lien d'une autre
// page ouvre la page, le port sélectionné (`#<port>`).
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { t, Tabs } from '@strata/ui';
import { useRememberedTab } from '../../remember';
import { PageHero } from '../PageHero';
import { useRoutingTarget } from '../flowLinks';
import { DST_KINDS, kindOr, kindsOf, portOfHash, SRC_KINDS, type Scope } from './model';
import { cls, DstList, PlugCards, SrcList, TypeTabs, type View } from './columns';
import { useModel } from './useModel';
import { GridView } from './Grid';
import { Board, Legend } from './Board';
import { allView, LinkAllBar, LinkAllButton, useLinkAll } from './LinkAll';
import { useView } from './useView';
import './routing.css';

export function PhoneView({ v, col, setCol, action }: { v: View; col: number; setCol: (c: number) => void; action?: ReactNode }) {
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
              { id: '0', label: t('Sources'), count: v.b.sources.length },
              { id: '1', label: t('Plugins'), count: v.b.plugins.length },
              { id: '2', label: t('Destinations'), count: v.b.dests.length },
            ]}
          />
        </header>
        {col === 0 && action && <div className="rt-act">{action}</div>}
        <div className="rt-wrap">
          <div className="rt-list">{body}</div>
        </div>
      </section>
    </div>
  );
}

export function useNarrow(px: number) {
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

export function RoutingPage() {
  const real = useModel();
  const linkAll = useLinkAll(real);
  const m = linkAll?.m ?? real;
  const phone = useNarrow(600);
  const [mode, setMode] = useRememberedTab<'links' | 'grid'>('routage', 'links', ['links', 'grid']);
  const grid = mode === 'grid';
  const [srcPick, setSrcPick] = useRememberedTab<string>('routage.sources', 'all');
  const [dstPick, setDstPick] = useRememberedTab<string>('routage.destinations', 'all');
  const srcType = kindOr(srcPick, kindsOf(m.sources, SRC_KINDS));
  const dstType = kindOr(dstPick, kindsOf(m.dests, DST_KINDS));
  const [phoneCol, setPhoneCol] = useState(0);
  const all = useMemo<Scope>(() => ({ sources: m.sources, plugins: m.plugins, dests: m.dests, routes: m.routes, readers: m.readers }), [m.sources, m.plugins, m.dests, m.routes, m.readers]);
  const { v: view, drag, setArmed, setClosed } = useView(m, all, phone, { srcType, dstType, setType: (side, k) => (side === 'src' ? setSrcPick(k) : setDstPick(k)) });

  const v = allView(view, linkAll);
  // « Tout relier » : le plugin visé, à l'écran.
  const aim = linkAll?.plugin.id;
  useEffect(() => {
    if (aim) requestAnimationFrame(() => document.querySelector(`[data-plug="${CSS.escape(aim)}"]`)?.scrollIntoView({ block: 'center' }));
  }, [aim]);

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

  const linkBtn = <LinkAllButton targets={real.plugins} />;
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
      {grid ? <GridView v={v} action={linkBtn} /> : phone ? <PhoneView v={v} col={phoneCol} setCol={setPhoneCol} action={linkBtn} /> : <Board v={v} drag={drag} action={linkBtn} />}
      {linkAll && <LinkAllBar all={linkAll} />}
      {!linkAll && !grid && !phone && (
        <div className="rt-foot">
          <Legend />
        </div>
      )}
      {!linkAll && grid && (
        <div className="rt-foot">
          {(['src', 'dst'] as const).map((side) => (
            <div key={side} className="rt-fg">
              <span className="rt-ax">{side === 'src' ? t('Sources') : t('Destinations')}</span>
              <TypeTabs v={v} side={side} />
            </div>
          ))}
        </div>
      )}
    </>
  );
}
