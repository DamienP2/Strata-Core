// Réglages › un plugin › Flux : le Routage réduit à ce plugin, en liens (les mêmes composants et les
// mêmes gestes que Flux › Routage). À gauche ce qui l'alimente et ce qu'il peut prendre, à droite ce
// qu'il alimente et ce qu'il peut alimenter, les autres plugins compris.
import { useMemo, useState, type ReactNode } from 'react';
import { Empty, t } from '@strata/ui';
import { plainName } from '../icons';
import { Board, Legend } from './routing/Board';
import { allView, LinkAllBar, LinkAllButton, useLinkAll } from './routing/LinkAll';
import { scopeTo, type Scope } from './routing/model';
import { PhoneView, useNarrow } from './routing/Routing';
import { useModel, type Model } from './routing/useModel';
import { useView } from './routing/useView';
import type { AppInfo } from './Library';

/** Un studio range les ports de sa carte (`shape`), en montre certains à part (`trim`, `below`). */
export interface Shape {
  shape: (m: Model) => Model;
  trim: (b: Scope) => Scope;
  below: (m: Model) => ReactNode;
}

/** `block` : un seul de ses blocs (un studio). */
export function FlowsTab({ app, block, as }: { app: Pick<AppInfo, 'id' | 'name'>; block?: string; as?: Shape }) {
  const model = useModel();
  const real = useMemo(() => as?.shape(model) ?? model, [model, as]);
  const mine = block === undefined ? app.id : `p:${app.id}/${block}`;
  const linkAll = useLinkAll(real, mine);
  const m = linkAll?.m ?? real;
  const phone = useNarrow(600);
  const [col, setCol] = useState(1);
  const b = useMemo(() => (as?.trim ?? ((x: Scope) => x))(scopeTo(m, app.id, block)), [m.ix, m.sources, m.plugins, m.dests, m.routes, m.readers, app.id, block, as]); // eslint-disable-line react-hooks/exhaustive-deps
  const { v: view, drag } = useView(m, b, phone, { srcType: 'all', dstType: 'all', setType: () => undefined });
  const v = allView(view, linkAll);
  if (!m.loaded) return null;
  if (!b.plugins.length) return <Empty text={t('{app} does not answer', { app: plainName(app.name) })} />;
  const action = b.plugins.some((p) => p.inputs.length) && <LinkAllButton plugin={mine} />;
  return (
    <>
      {phone ? <PhoneView v={v} col={col} setCol={setCol} action={action} /> : <Board v={v} drag={drag} action={action} />}
      {!linkAll && as?.below(model)}
      {linkAll ? (
        <LinkAllBar all={linkAll} />
      ) : (
        !phone && (
          <div className="rt-foot">
            <Legend />
          </div>
        )
      )}
    </>
  );
}
