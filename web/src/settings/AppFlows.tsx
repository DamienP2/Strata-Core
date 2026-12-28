// Réglages › un plugin › Flux : le Routage réduit à ce plugin, en liens ou en matrice (les mêmes
// composants et les mêmes gestes que Flux › Routage). À gauche ce qui l'alimente et ce qu'il peut
// prendre, à droite ce qu'il alimente et ce qu'il peut alimenter, les autres plugins compris.
import { useMemo, useState } from 'react';
import { Empty, t, Tabs } from '@strata/ui';
import { plainName } from '../icons';
import { useRememberedTab } from '../remember';
import { Board, Legend } from './routing/Board';
import { GridView } from './routing/Grid';
import { allView, LinkAllBar, LinkAllButton, useLinkAll } from './routing/LinkAll';
import { scopeTo } from './routing/model';
import { PhoneView, useNarrow } from './routing/Routing';
import { useModel } from './routing/useModel';
import { useView } from './routing/useView';
import type { AppInfo } from './Library';

/** `block` : un seul de ses blocs (un studio). */
export function FlowsTab({ app, block }: { app: Pick<AppInfo, 'id' | 'name'>; block?: string }) {
  const real = useModel();
  const mine = block === undefined ? app.id : `p:${app.id}/${block}`;
  const linkAll = useLinkAll(real, mine);
  const m = linkAll?.m ?? real;
  const phone = useNarrow(600);
  const [mode, setMode] = useRememberedTab<'links' | 'grid'>('plugin.flux', 'links', ['links', 'grid']);
  const [pick, setSide] = useState<'in' | 'out'>('in');
  const [col, setCol] = useState(1);
  const b = useMemo(() => scopeTo(m, app.id, block), [m.ix, m.sources, m.plugins, m.dests, m.routes, m.readers, app.id, block]); // eslint-disable-line react-hooks/exhaustive-deps
  const me = b.plugins[0];
  const ins = b.plugins.reduce((n, p) => n + p.inputs.length, 0);
  const outs = b.plugins.reduce((n, p) => n + p.outputs.length, 0);
  const side = !ins ? 'out' : !outs ? 'in' : pick;
  const { v: view, drag } = useView(m, b, phone, { srcType: 'all', dstType: 'all', setType: () => undefined, side: linkAll ? 'in' : side });
  const v = allView(view, linkAll);
  if (!m.loaded) return null;
  if (!me) return <Empty text={t('{app} does not answer', { app: plainName(app.name) })} />;
  const grid = mode === 'grid';
  const action = ins > 0 && <LinkAllButton plugin={mine} />;
  return (
    <>
      {grid ? <GridView v={v} action={action} /> : phone ? <PhoneView v={v} col={col} setCol={setCol} action={action} /> : <Board v={v} drag={drag} action={action} />}
      {linkAll ? (
        <LinkAllBar all={linkAll} />
      ) : (
        <div className="rt-foot">
          <div className="rt-fg">
            <Tabs pos="bottom" label={t('Routing')} value={mode} onChange={setMode} items={[{ id: 'links', label: t('Links') }, { id: 'grid', label: t('Matrix') }]} />
          </div>
          {grid && ins > 0 && outs > 0 && (
            <div className="rt-fg">
              <Tabs pos="bottom" label={t('Side')} value={side} onChange={setSide} items={[{ id: 'in', label: t('Inputs') }, { id: 'out', label: t('Outputs') }]} />
            </div>
          )}
          {!grid && !phone && (
            <div className="rt-fg">
              <Legend />
            </div>
          )}
        </div>
      )}
    </>
  );
}
