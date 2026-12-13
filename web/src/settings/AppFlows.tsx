// Réglages › un plugin › Flux : ses entrées en haut (`[inputs]` : un recorder, une caméra… chacune
// prend une source du Core, `/api/apps/<id>/inputs`), ses sorties dessous (`[outputs]`, voir
// AppOutputs). La source d'une entrée est gardée par le plugin : la même que dans ses pages, relue
// toutes les 2 s. Enregistré aussitôt ; changer celle d'une entrée dont il se sert (`busy`) est
// demandé d'abord ; une entrée `locked` ne change pas.
import { Empty, confirmDialog, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { useResource } from '../resource';
import { OutputsTab } from './AppOutputs';
import { SourceMenu, type Pick } from './Outputs';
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

interface SourceRef {
  key: string;
  label: string;
  kind: string;
  video: boolean;
  audio: boolean;
  relay: boolean;
}

interface View {
  answers: boolean;
  inputs: Input[];
  sources: SourceRef[];
}

/** Les sources par type, dans cet ordre. */
const ORDER = ['sdi', '2110', 'stream', 'ndi', 'audio', 'mxl', 'pattern'];
const GROUP: Record<string, () => string> = { sdi: () => 'SDI', '2110': () => '2110', stream: () => 'IP', ndi: () => 'NDI', audio: () => t('Audio'), mxl: () => t('Plugins'), pattern: () => t('Test patterns') };
const rank = (k: string) => (ORDER.includes(k) ? ORDER.indexOf(k) : ORDER.length);

/** Comme le Core (`inputs::fits`) : ce que l'entrée prend. */
function fits(i: Input, s: SourceRef) {
  const kinds = (i.kinds ?? []).map((k) => k.trim().toLowerCase());
  const kind = !kinds.length || (kinds.includes('video') && s.video) || (kinds.includes('audio') && s.audio);
  return kind && (!i.relay || s.relay);
}

function InputsCard({ app }: { app: AppInfo }) {
  const base = `/api/apps/${encodeURIComponent(app.id)}/inputs`;
  const res = useResource<View>(base, ['apps', 'sources'], { ms: 2000 });
  const v = res.data;
  if (!v) return null;
  const sources = [...v.sources].sort((a, b) => rank(a.kind) - rank(b.kind) || a.label.localeCompare(b.label));
  const label = (key: string) => (key ? (v.sources.find((s) => s.key === key)?.label ?? key) : '—');

  const change = async (i: Input, source: string) => {
    if (i.busy && !(await confirmDialog({ title: t('Change the source of {name}?', { name: i.name }), message: t('Taken now'), confirm: t('Change'), danger: true }))) return;
    try {
      await api('PUT', `${base}/${encodeURIComponent(i.id)}`, { source, force: i.busy });
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await res.reload().catch(() => undefined);
  };
  const picks = (i: Input): Pick[] => [
    { key: '', label: '—', group: '', on: !i.source, run: () => void change(i, '') },
    ...(i.source && !v.sources.some((s) => s.key === i.source) ? [{ key: i.source, label: i.source, group: '', on: true, run: () => undefined }] : []),
    ...sources.filter((s) => fits(i, s)).map((s) => ({ key: s.key, label: s.label, group: GROUP[s.kind]?.() ?? s.kind, on: s.key === i.source, run: () => void change(i, s.key) })),
  ];

  return (
    <section className="st-card">
      {v.inputs.length ? (
        <table className="core-ao-table">
          <thead>
            <tr>
              <th>{t('Input')}</th>
              <th>{t('Source')}</th>
            </tr>
          </thead>
          <tbody>
            {v.inputs.map((i) => (
              <tr key={i.id}>
                <td className="core-ao-ch">{i.name || i.id}</td>
                <td>
                  <div className="core-so-route">
                    <SourceMenu label={label(i.source)} free={!i.source} picks={picks(i)} disabled={i.locked} />
                    {(i.busy || i.locked) && <span className="core-ao-kind">{t('Taken now')}</span>}
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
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
