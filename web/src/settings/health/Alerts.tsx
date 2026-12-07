// Réglages › Surveillance › Alertes : les problèmes en cours, où les envoyer (webhook, e-mail,
// traps SNMP), quoi envoyer, et les derniers messages ; en bento, sous l'en-tête de la page.
import { useEffect, useRef, useState } from 'react';
import { BellRing, CircleAlert, ListChecks, Mail, Network, Send, Settings2, Webhook } from 'lucide-react';
import { Badge, Dot, Field, NumberField, SaveBar, Segmented, Switch, t, timeAgo, toast } from '@strata/ui';
import { api } from '../../api';
import { navigate } from '../../router';
import { friendly } from '../../errors';
import { useJsonState, useRepeat } from '../../poll';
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
  const [st, setSt] = useJsonState<State | null>(null);
  const [draft, setDraft] = useState<Settings | null>(null);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  // Les destinations des traps : réglées dans l'onglet SNMP, rappelées ici.
  const [traps, setTraps] = useState<string[] | null>(null);
  useEffect(() => {
    api<{ settings: { traps: string[] } }>('GET', '/api/health/snmp')
      .then((r) => setTraps(r.settings.traps.filter((x) => x.trim())))
      .catch(() => setTraps([]));
  }, []);
  // La première lecture réussie donne la copie à éditer ; les erreurs de la première seules sont dites.
  const first = useRef(true);
  // `alive` : faux une fois la page quittée ; rien ne change alors.
  const read = async (alive: () => boolean) => {
    const isFirst = first.current;
    try {
      const r = await api<State>('GET', '/api/health/alerts');
      if (!alive()) return;
      first.current = false;
      setSt(r);
      onCount?.(r.active.length);
      setDraft((d) => d ?? r.settings);
    } catch (e) {
      if (!alive()) return;
      first.current = false;
      if (isFirst) toast(friendly(e), 'error');
    }
  };
  useRepeat('alerts', 5000, read);
  const icon = <BellRing size={26} />;
  if (!st || !draft) return <PageHero icon={icon} title={t('Alerts')} />;
  const dirty = JSON.stringify(draft) !== JSON.stringify(st.settings);
  const edit = (p: Partial<Settings>) => setDraft({ ...draft, ...p });
  const save = async () => {
    setSaving(true);
    try {
      const r = await api<{ settings: Settings }>('PUT', '/api/health/alerts', draft);
      setSt((cur) => cur && { ...cur, settings: r.settings });
      setDraft(r.settings);
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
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
        title={t('Alerts')}
        actions={
          <button type="button" className="st-btn primary" disabled={testing || !(draft.webhookEnabled || draft.emailEnabled || draft.snmpTraps)} onClick={() => void test()}>
            <Send size={14} /> {t('Send a test')}
          </button>
        }
      />
      <Bento>
        <Tile icon={<CircleAlert size={15} />} title={t('Now')} span={3} right={<Badge>{st.active.length}</Badge>}>
          {st.active.length === 0 ? (
            <div className="mon-none">{t('Nothing to report')}</div>
          ) : (
            <div className="mon-lines">
              {st.active.map((p) => (
                <div key={p.key} className="mon-ln">
                  <Dot tone="warn" />
                  <span className="mon-t">{p.text}</span>
                  <span className="mon-w">
                    {t('since {when}', { when: timeAgo(p.since) })}
                    {p.told ? ` · ${t('sent')}` : ''}
                  </span>
                </div>
              ))}
            </div>
          )}
        </Tile>
        <Tile icon={<Settings2 size={15} />} title={t('Sending')} right={<Switch checked={draft.enabled} onChange={(v) => edit({ enabled: v })} title={t('Send the alerts')} />}>
          <Field label={t('Delay before an alert (s)')} group>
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
          <Field label={t('Address')}>
            <input className="st-mono" value={draft.webhook} placeholder="https://hooks.slack.com/services/…" onChange={(e) => edit({ webhook: e.target.value })} />
          </Field>
        </Tile>
        <Tile icon={<Mail size={15} />} title={t('E-mail')} span={2} className={off} right={<Switch checked={draft.emailEnabled} onChange={(v) => edit({ emailEnabled: v })} title={t('E-mail')} />}>
          <div className="mon-mail">
            <Field label={t('Recipients')} className="mon-all">
              <input value={draft.emailTo} placeholder="regie@exemple.fr, technique@exemple.fr" onChange={(e) => edit({ emailTo: e.target.value })} />
            </Field>
            <Field label={t('Mail server')}>
              <input value={draft.smtpHost} placeholder="smtp.exemple.fr" onChange={(e) => edit({ smtpHost: e.target.value })} />
            </Field>
            <Field label={t('Port')} group>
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
            <Field label={t('User')}>
              <input value={draft.smtpUser} autoComplete="off" onChange={(e) => edit({ smtpUser: e.target.value })} />
            </Field>
            <Field label={t('Password')}>
              <input type="password" value={draft.smtpPassword} autoComplete="new-password" onChange={(e) => edit({ smtpPassword: e.target.value })} />
            </Field>
            <Field label={t('Sender')}>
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
        <RecentCard recent={st.recent} span={3} />
        <Tile icon={<ListChecks size={15} />} title={t('What is sent')} className={off}>
          <div className="mon-kinds">
            {KINDS.map((k) => (
              <Switch key={k.key} checked={draft[k.key]} onChange={(v) => edit({ [k.key]: v })} label={t(k.label)} />
            ))}
          </div>
        </Tile>
      </Bento>

      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setDraft(st.settings)} />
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
