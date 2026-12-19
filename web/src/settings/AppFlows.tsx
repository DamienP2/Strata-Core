// Réglages › un plugin › Flux : ses entrées en haut (`[inputs]` : un recorder, une caméra… chacune
// prend une source du Core, `/api/apps/<id>/inputs`), ses sorties dessous (`[outputs]`, voir
// AppOutputs). En lecture : la source de chaque entrée se choisit dans Flux › Gestion des flux ›
// Sorties (onglet Plugins), où mène son lien.
import { Empty, t, Table } from '@strata/ui';
import { plainName } from '../icons';
import { useResource } from '../resource';
import { OutputsTab } from './AppOutputs';
import { RouteLink, useRouteOf } from './Routing';
import { inputId, sourceValue } from './routes';
import type { AppInfo } from './Library';

interface Input {
  id: string;
  name: string;
  source: string;
  kinds: string[];
  relay: boolean;
  busy: boolean;
  locked: boolean;
}

interface View {
  answers: boolean;
  inputs: Input[];
}

/** Une entrée : sa source en lecture (en attente comprise), un lien vers sa ligne dans Gestion des flux. */
function InputRow({ app, i }: { app: AppInfo; i: Input }) {
  const id = inputId(app.id, i.id);
  const v = useRouteOf(id, sourceValue(i.source));
  return (
    <tr>
      <td className="core-ao-ch">{i.name || i.id}</td>
      <td>
        <div className="core-so-route">
          <RouteLink dest={id} v={v} />
          {(i.busy || i.locked) && <span className="core-ao-kind">{t('Taken now')}</span>}
        </div>
      </td>
    </tr>
  );
}

function InputsCard({ app }: { app: AppInfo }) {
  const res = useResource<View>(`/api/apps/${encodeURIComponent(app.id)}/inputs`, ['apps', 'sources'], { ms: 2000 });
  const v = res.data;
  if (!v) return null;
  return (
    <section className="st-card">
      {v.inputs.length ? (
        <Table className="core-ao-table">
          <thead>
            <tr>
              <th>{t('Input')}</th>
              <th>{t('Source')}</th>
            </tr>
          </thead>
          <tbody>
            {v.inputs.map((i) => (
              <InputRow key={i.id} app={app} i={i} />
            ))}
          </tbody>
        </Table>
      ) : (
        <Empty text={v.answers ? t('No input') : t('{app} does not answer', { app: plainName(app.name) })} />
      )}
    </section>
  );
}

/** L'onglet Flux : ses entrées, puis ses sorties (chacune s'il en déclare). */
export function FlowsTab({ app, inputs, outputs }: { app: AppInfo; inputs: boolean; outputs: boolean }) {
  return (
    <>
      {inputs && (
        <>
          <h3 className="ctl-h">{t('Inputs')}</h3>
          <InputsCard app={app} />
        </>
      )}
      {outputs && (
        <>
          <h3 className="ctl-h">{t('Outputs')}</h3>
          <OutputsTab app={app} />
        </>
      )}
    </>
  );
}
