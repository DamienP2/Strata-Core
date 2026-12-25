// Réglages › un plugin › Flux › Sorties : chacun de ses canaux (un player, un canal d'habillage…) et
// les sorties qu'il alimente, en lecture : un canal se relie à une sortie dans Flux › Routage, où
// mène le lien de chaque sortie. Un plugin sans canaux déclarés : une seule ligne, ses sorties.
import { Empty, t, Table } from '@strata/ui';
import { plainName } from '../icons';
import { useResource } from '../resource';
import { FlowMark } from './FlowMark';
import { kindOrder } from './hardware/Dest';
import { DestLink } from './flowLinks';
import type { AppInfo } from './Library';

interface Holder {
  plugin?: string;
  name: string;
  icon?: string | null;
  channelName?: string;
  source?: string;
}

interface Output {
  id: string;
  kind: string;
  name: string;
  audioOnly: boolean;
  enabled: boolean;
  plugin: string;
  channel: string;
  fits: boolean;
  used: boolean;
  user: Holder | null;
}

interface Channel {
  id: string;
  name: string;
  many: boolean;
  /** Plus un de ses canaux (ou sans canal) : ses sorties se retirent seulement. */
  gone?: boolean;
}

interface View {
  declared: boolean;
  answers: boolean;
  channels: Channel[];
  outputs: Output[];
}

export function OutputsTab({ app }: { app: AppInfo }) {
  const res = useResource<View>(`/api/apps/${encodeURIComponent(app.id)}/outputs`, ['outputs', 'apps', 'hardware', 'streams'], { ms: 3000 });
  const v = res.data;
  if (!v) return null;
  const outputs = v.outputs.filter((o) => o.fits || o.plugin === app.id).sort((a, b) => kindOrder(a.kind) - kindOrder(b.kind) || a.name.localeCompare(b.name));
  // Les sorties de chaque canal.
  const mineIn = (c: string) => outputs.filter((o) => o.plugin === app.id && o.channel === c);
  const name = (c: Channel) => (c.id ? c.name || c.id : v.declared ? '—' : plainName(app.name));
  const rows = v.channels;
  return (
    <section className="st-card">
      {rows.length ? (
        <Table className="core-ao-table">
          <thead>
            <tr>
              <th>{t('Channel')}</th>
              <th>{t('Output')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((c) => {
              const mine = mineIn(c.id);
              return (
                <tr key={c.id}>
                  <td className="core-ao-ch">{name(c)}</td>
                  <td>
                    <div className="core-ao-many">
                      {mine.map((o) => (
                        <DestLink key={o.id} dest={o.id} text={o.name} extra={<FlowMark kind={o.kind === 'stream' ? 'ip' : o.kind} height={13} />} />
                      ))}
                      {!mine.length && <span className="core-gf-none">—</span>}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      ) : (
        <Empty text={v.answers ? t('No channel') : t('{app} does not answer', { app: plainName(app.name) })} />
      )}
    </section>
  );
}
