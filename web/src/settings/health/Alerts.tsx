// Réglages › Surveillance › Envoi des alertes : où les envoyer (webhook, e-mail, traps SNMP), quoi
// envoyer, et les derniers messages ; en bento, sous l'en-tête de la page. Les alertes elles-mêmes
// (en cours et finies) sont dans Journal › Alertes.
import { useEffect, useState } from 'react';
import { BellRing, CircleStop, HardDrive, ListChecks, Mail, Network, Send, Settings2, Webhook } from 'lucide-react';
import { Dot, Field, NumberField, Segmented, Switch, t, timeAgo, toast } from '@strata/ui';
import { api } from '../../api';
import { navigate } from '../../router';
import { friendly } from '../../errors';
import { usePending } from '../../changes/store';
import { hidden } from '../../changes/Marks';
import { useResource } from '../../resource';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';

interface Settings {
  enabled: boolean;
  language: 'fr' | 'en';
  webhookEnabled: boolean;
  emailEnabled: boolean;
  snmpTraps: boolean;
  webhook: string;
  emailTo: string;
  smtpHost: string;
  smtpPort: number;
  smtpSecurity: 'starttls' | 'tls' | 'none';
  smtpUser: string;
  smtpPassword: string;
  smtpFrom: string;
  delaySecs: number;
  system: boolean;
  apps: boolean;
  hardware: boolean;
  clock: boolean;
  restart: boolean;
  /** Le remplissage des disques, serveurs de stockage et espaces (de leur limite), en %. */
  diskWarn: number;
  diskCritical: number;
  /** Les enregistrements des plugins arrêtés à `diskStop` %, ou sous `diskStopGb` Go libres. */
  stopRecordings: boolean;
  diskStop: number;
  diskStopGb: number;
}

interface Problem {
  key: string;
  event: string;
  since: number;
  text: string;
  told: boolean;
}

interface Sent {
  at: number;
  level: 'problem' | 'ok' | 'info';
  text: string;
  results: [string, string | null][];
}

interface State {
  settings: Settings;
  active: Problem[];
  recent: Sent[];
}

const KINDS: { key: 'system' | 'apps' | 'hardware' | 'clock' | 'restart'; label: string }[] = [
  { key: 'system', label: 'Disks, memory, processors' },
  { key: 'apps', label: 'A plugin that no longer runs' },
  { key: 'hardware', label: 'DeckLink cards, REF, SDI inputs' },
  { key: 'clock', label: 'PTP, server time' },
  { key: 'restart', label: 'Restart after an unexpected stop' },
];

export function AlertsPage({ onCount }: { onCount?: (n: number) => void }) {
  // Les derniers messages changent sans écriture : relus toutes les 5 s.
  const res = useResource<State>('/api/health/alerts', 'alerts', { ms: 5000 });
  const st = res.data;
  const d = usePending<Settings>('alerts', '', st?.settings ?? null);
  const draft = d.view;
  const mark = (k: string, fmt?: (v: unknown) => string) => d.mark(k, fmt).changed;
  const [testing, setTesting] = useState(false);
  // Les destinations des traps : réglées dans l'onglet SNMP, rappelées ici.
  const snmp = useResource<{ settings: { traps: string[] } }>('/api/health/snmp', 'snmp', { quiet: true });
  const traps = snmp.data ? snmp.data.settings.traps.filter((x) => x.trim()) : null;
  const count = st?.active.length;
  useEffect(() => {
    if (count !== undefined) onCount?.(count);
  }, [count]); // eslint-disable-line react-hooks/exhaustive-deps
  const icon = <BellRing size={26} />;
  if (!st || !draft) return <PageHero icon={icon} title={t('Alert sending')} />;
  const edit = d.set;
  const test = async () => {
    setTesting(true);
    try {
      const r = await api<{ results: [string, string | null][] }>('POST', '/api/health/alerts/test', draft);
      for (const [channel, err] of r.results) {
        const name = channel === 'webhook' ? 'Webhook' : channel === 'snmp' ? t('SNMP traps') : t('E-mail');
        toast(err ? t('{channel}: {error}', { channel: name, error: friendly(err) }) : t('{channel}: test message sent', { channel: name }), err ? 'error' : 'info');
      }
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setTesting(false);
  };
  // Les canaux restent réglables, grisés tant que rien n'est envoyé.
  const off = draft.enabled ? undefined : 'mon-off';

  return (
    <>
      <PageHero
        icon={icon}
        title={t('Alert sending')}
        actions={
          <button type="button" className="st-btn primary" disabled={testing || !(draft.webhookEnabled || draft.emailEnabled || draft.snmpTraps)} onClick={() => void test()}>
            <Send size={14} /> {t('Send a test')}
          </button>
        }
      />
      <Bento>
        <Tile icon={<Settings2 size={15} />} title={t('Sending')} right={<Switch checked={draft.enabled} onChange={(v) => edit({ enabled: v })} title={t('Send the alerts')} />}>
          <Field label={t('Delay before an alert (s)')} group changed={mark('delaySecs')}>
            <NumberField value={draft.delaySecs} min={5} max={3600} onChange={(v) => edit({ delaySecs: Math.round(v) })} />
          </Field>
          <Field label={t('Language of the messages')} group>
            <Segmented<'fr' | 'en'>
              value={draft.language}
              options={[
                { value: 'fr', label: 'Français' },
                { value: 'en', label: 'English' },
              ]}
              onChange={(v) => edit({ language: v })}
            />
          </Field>
        </Tile>
        <Tile icon={<Webhook size={15} />} title="Webhook" className={off} right={<Switch checked={draft.webhookEnabled} onChange={(v) => edit({ webhookEnabled: v })} title="Webhook" />}>
          <Field label={t('Address')} changed={mark('webhook')}>
            <input className="st-mono" value={draft.webhook} placeholder="https://hooks.slack.com/services/…" onChange={(e) => edit({ webhook: e.target.value })} />
          </Field>
        </Tile>
        <Tile icon={<Mail size={15} />} title={t('E-mail')} span={2} className={off} right={<Switch checked={draft.emailEnabled} onChange={(v) => edit({ emailEnabled: v })} title={t('E-mail')} />}>
          <div className="mon-mail">
            <Field label={t('Recipients')} className="mon-all" changed={mark('emailTo')}>
              <input value={draft.emailTo} placeholder="regie@exemple.fr, technique@exemple.fr" onChange={(e) => edit({ emailTo: e.target.value })} />
            </Field>
            <Field label={t('Mail server')} changed={mark('smtpHost')}>
              <input value={draft.smtpHost} placeholder="smtp.exemple.fr" onChange={(e) => edit({ smtpHost: e.target.value })} />
            </Field>
            <Field label={t('Port')} group changed={mark('smtpPort')}>
              <NumberField value={draft.smtpPort} min={1} max={65535} onChange={(v) => edit({ smtpPort: Math.round(v) })} />
            </Field>
            <Field label={t('Security')} group>
              <Segmented<Settings['smtpSecurity']>
                value={draft.smtpSecurity}
                options={[
                  { value: 'starttls', label: 'STARTTLS' },
                  { value: 'tls', label: 'TLS' },
                  { value: 'none', label: t('None') },
                ]}
                onChange={(v) => edit({ smtpSecurity: v })}
              />
            </Field>
            <Field label={t('User')} changed={mark('smtpUser')}>
              <input value={draft.smtpUser} autoComplete="off" onChange={(e) => edit({ smtpUser: e.target.value })} />
            </Field>
            <Field label={t('Password')} changed={mark('smtpPassword', hidden)}>
              <input type="password" value={draft.smtpPassword} autoComplete="new-password" onChange={(e) => edit({ smtpPassword: e.target.value })} />
            </Field>
            <Field label={t('Sender')} changed={mark('smtpFrom')}>
              <input value={draft.smtpFrom} placeholder="strata@exemple.fr" onChange={(e) => edit({ smtpFrom: e.target.value })} />
            </Field>
          </div>
        </Tile>
        <Tile icon={<Network size={15} />} title={t('SNMP traps')} className={off} right={<Switch checked={draft.snmpTraps} onChange={(v) => edit({ snmpTraps: v })} title={t('SNMP traps')} />}>
          <div>
            <div className="st-field-label mon-lbl">{t('Destinations')}</div>
            <button type="button" className="mon-traps st-mono" onClick={() => navigate('/reglages/snmp')}>
              {traps === null ? null : traps.length ? traps.map((x) => <span key={x}>{x}</span>) : <span className="st-muted">{t('None')}</span>}
            </button>
          </div>
        </Tile>
        <Tile icon={<HardDrive size={15} />} title={t('Fill thresholds')}>
          <Field label={t('Warning (%)')} group changed={mark('diskWarn')}>
            <NumberField value={draft.diskWarn} min={1} max={98} onChange={(v) => edit({ diskWarn: Math.round(v) })} />
          </Field>
          <Field label={t('Critical (%)')} group changed={mark('diskCritical')}>
            <NumberField value={draft.diskCritical} min={2} max={99} onChange={(v) => edit({ diskCritical: Math.round(v) })} />
          </Field>
        </Tile>
        <Tile icon={<CircleStop size={15} />} title={t('Stop the recordings')} className={draft.stopRecordings ? undefined : 'mon-off'} right={<Switch checked={draft.stopRecordings} onChange={(v) => edit({ stopRecordings: v })} title={t('Stop the recordings')} />}>
          <Field label={t('At (%)')} group changed={mark('diskStop')}>
            <NumberField value={draft.diskStop} min={3} max={99} onChange={(v) => edit({ diskStop: Math.round(v) })} />
          </Field>
          <Field label={t('Or under (GB free)')} group changed={mark('diskStopGb')}>
            <NumberField value={draft.diskStopGb} min={0} max={100000} onChange={(v) => edit({ diskStopGb: Math.round(v) })} />
          </Field>
        </Tile>
        <RecentCard recent={st.recent} span={2} />
        <Tile icon={<ListChecks size={15} />} title={t('What is sent')} className={off}>
          <div className="mon-kinds">
            {KINDS.map((k) => (
              <Switch key={k.key} checked={draft[k.key]} onChange={(v) => edit({ [k.key]: v })} label={t(k.label)} />
            ))}
          </div>
        </Tile>
      </Bento>

    </>
  );
}

/** Les derniers messages envoyés (et ce qui a échoué). */
function RecentCard({ recent, span }: { recent: State['recent']; span?: number }) {
  return (
    <Tile icon={<BellRing size={15} />} title={t('Last messages')} span={span}>
      {recent.length === 0 ? (
        <div className="mon-none">{t('No message sent yet')}</div>
      ) : (
        <div className="mon-lines">
          {recent.map((m, i) => {
            const failed = m.results.filter(([, e]) => e);
            return (
              <div key={i} className="mon-ln">
                <Dot tone={m.level === 'problem' ? 'warn' : m.level === 'ok' ? 'ok' : undefined} />
                <span className="mon-t">
                  {m.text}
                  {failed.map(([c, e]) => (
                    <span key={c} className="mon-fail">
                      {' '}
                      · {c} : {friendly(e ?? '')}
                    </span>
                  ))}
                </span>
                <span className="mon-w">{timeAgo(m.at)}</span>
              </div>
            );
          })}
        </div>
      )}
    </Tile>
  );
}
