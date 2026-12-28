// Réglages › un plugin › Flux : le Routage réduit à ce plugin, en liens (les mêmes composants et les
// mêmes gestes que Flux › Routage). À gauche ce qui l'alimente et ce qu'il peut prendre, à droite ce
// qu'il alimente et ce qu'il peut alimenter, les autres plugins compris.
import { useMemo, useState } from 'react';
import { Empty, t } from '@strata/ui';
import { plainName } from '../icons';
import { Board, Legend } from './routing/Board';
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
  const [col, setCol] = useState(1);
  const b = useMemo(() => scopeTo(m, app.id, block), [m.ix, m.sources, m.plugins, m.dests, m.routes, m.readers, app.id, block]); // eslint-disable-line react-hooks/exhaustive-deps
  const { v: view, drag } = useView(m, b, phone, { srcType: 'all', dstType: 'all', setType: () => undefined });
  const v = allView(view, linkAll);
  if (!m.loaded) return null;
  if (!b.plugins.length) return <Empty text={t('{app} does not answer', { app: plainName(app.name) })} />;
  const action = b.plugins.some((p) => p.inputs.length) && <LinkAllButton plugin={mine} />;
  return (
    <>
      {phone ? <PhoneView v={v} col={col} setCol={setCol} action={action} /> : <Board v={v} drag={drag} action={action} />}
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
