// Réglages › un plugin › Sorties : chacun de ses canaux (un player, un canal d'habillage…) prend
// ses sorties parmi toutes celles du serveur (`/api/apps/<id>/outputs`). Prendre une sortie la lui
// réserve, la retirer la libère ; une sortie prise ailleurs (un autre plugin, un autre canal) ou
// routée (Flux › Gestion des flux › Sorties) est grisée, avec qui s'en sert. Enregistré aussitôt ; retirer une sortie
// à l'antenne le demande d'abord. Un plugin sans canaux déclarés : une seule ligne, ses sorties.
import { X } from 'lucide-react';
import { Dropdown, Empty, confirmDialog, t, toast, type DropOption } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { useResource } from '../resource';
import { KIND_LABEL, kindOrder } from './hardware/Dest';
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

/** Qui se sert d'une sortie : « Air · Player 2 », ou la source routée. */
const holder = (u: Holder | null) => (!u ? '' : u.plugin ? [plainName(u.name), u.channelName].filter(Boolean).join(' · ') : `${t('Routed')} · ${u.name}`);

export function OutputsTab({ app }: { app: AppInfo }) {
  const res = useResource<View>(`/api/apps/${encodeURIComponent(app.id)}/outputs`, ['outputs', 'apps', 'hardware', 'streams'], { ms: 3000 });
  const v = res.data;
  if (!v) return null;
  const outputs = v.outputs.filter((o) => o.fits || o.plugin === app.id).sort((a, b) => kindOrder(a.kind) - kindOrder(b.kind) || a.name.localeCompare(b.name));
  const mineIn = (c: string) => outputs.filter((o) => o.plugin === app.id && o.channel === c);

  const save = async (c: Channel, ids: string[], force = false) => {
    try {
      await api('PUT', `/api/apps/${encodeURIComponent(app.id)}/outputs`, { channel: c.id, outputs: ids, force });
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await res.reload().catch(() => undefined);
  };
  /** Les sorties du canal deviennent `ids` ; en retirer une à l'antenne le demande d'abord. */
  const change = async (c: Channel, ids: string[]) => {
    const gone = mineIn(c.id).filter((o) => !ids.includes(o.id) && o.used);
    if (gone.length && !(await confirmDialog({ title: t('Remove {name}?', { name: gone.map((o) => o.name).join(', ') }), message: t('On air'), confirm: t('Remove'), danger: true }))) return;
    await save(c, ids, gone.length > 0);
  };

  const options = (c: Channel): DropOption[] =>
    outputs.map((o) => {
      const mine = o.plugin === app.id && o.channel === c.id;
      // Au plugin sans canal (une réservation d'avant) : un canal peut la reprendre.
      const free = (!o.plugin && !o.user?.source) || (o.plugin === app.id && !o.channel);
      return { value: o.id, label: o.name, group: KIND_LABEL[o.kind] ?? o.kind, disabled: !mine && !free, sub: !mine && !free ? holder(o.user) : undefined };
    });

  const name = (c: Channel) => (c.id ? c.name || c.id : v.declared ? '—' : plainName(app.name));
  const rows = v.channels;
  return (
    <section className="st-card">
      {rows.length ? (
        <table className="core-ao-table">
          <thead>
            <tr>
              <th>{t('Channel')}</th>
              <th>{t('Output')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((c) => {
              const mine = mineIn(c.id);
              const opts = options(c);
              return (
                <tr key={c.id}>
                  <td className="core-ao-ch">{name(c)}</td>
                  <td>
                    {c.many ? (
                      <div className="core-ao-many">
                        {mine.map((o) => (
                          <span key={o.id} className="core-ao-chip">
                            {o.name}
                            <span className="core-ao-kind">{KIND_LABEL[o.kind]}</span>
                            <button type="button" className="st-icon-btn ghost small" title={t('Remove')} aria-label={t('Remove')} onClick={() => void change(c, mine.filter((x) => x !== o).map((x) => x.id))}>
                              <X size={12} />
                            </button>
                          </span>
                        ))}
                        {!c.gone && (
                          <Dropdown
                            value=""
                            placeholder={t('Add')}
                            className="core-ao-add"
                            options={opts.filter((x) => !mine.some((o) => o.id === x.value))}
                            onChange={(id) => void change(c, [...mine.map((o) => o.id), id])}
                          />
                        )}
                      </div>
                    ) : (
                      <Dropdown value={mine[0]?.id ?? ''} className="core-ao-one" options={[{ value: '', label: '—' }, ...opts]} onChange={(id) => void change(c, id ? [id] : [])} />
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      ) : (
        <Empty text={v.answers ? t('No channel') : t('{app} does not answer', { app: plainName(app.name) })} />
      )}
    </section>
  );
}
