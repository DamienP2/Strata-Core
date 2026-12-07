// Réglages › Surveillance › SNMP : l'agent (lecture seule, v2c) que la supervision interroge, les
// machines autorisées, les destinations des traps, la MIB, et ce que l'agent répond maintenant.
import { useEffect, useState } from 'react';
import { BellRing, Download, ListTree, Network, Send, ShieldCheck } from 'lucide-react';
import { Dot, Field, NumberField, SaveBar, Switch, t, tn, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';

interface Settings {
  enabled: boolean;
  port: number;
  community: string;
  allowed: string[];
  traps: string[];
  contact: string;
  location: string;
}

interface State {
  settings: Settings;
  listening?: string | null;
  error?: string | null;
  root: string;
  walk: { oid: string; name: string; value: string }[];
}

const lines = (v: string[]) => v.join('\n');
const split = (v: string) => v.split('\n');

export function SnmpPage() {
  const [st, setSt] = useState<State | null>(null);
  const [draft, setDraft] = useState<Settings | null>(null);
  const [saving, setSaving] = useState(false);
  const read = async (first = false) => {
    try {
      const r = await api<State>('GET', '/api/health/snmp');
      setSt(r);
      if (first) setDraft(r.settings);
    } catch (e) {
      if (first) toast(friendly(e), 'error');
    }
  };
  useEffect(() => {
    void read(true);
  }, []);
  const icon = <BellRing size={26} />;
  const mib = (
    <a className="st-btn primary" href="/api/health/snmp/mib" download>
      <Download size={14} /> STRATA-CORE-MIB
    </a>
  );
  if (!st || !draft) return <PageHero icon={icon} title={t('Alerts')} actions={mib} />;
  const dirty = JSON.stringify(draft) !== JSON.stringify(st.settings);
  const edit = (p: Partial<Settings>) => setDraft({ ...draft, ...p });
  const save = async () => {
    setSaving(true);
    try {
      const r = await api<{ settings: Settings; listening?: string | null; error?: string | null }>('PUT', '/api/health/snmp', draft);
      setSt({ ...st, ...r });
      setDraft(r.settings);
      if (r.error) toast(friendly(r.error), 'error');
      else toast(t('Settings saved'));
      void read();
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  const status = st.error ? (
    <span className="mon-state">
      <Dot tone="bad" />
      {t('Not listening')}
    </span>
  ) : st.listening ? (
    <span className="mon-state">
      <Dot tone="ok" />
      UDP {st.listening.split(':').pop() ?? ''}
    </span>
  ) : (
    <span className="mon-state">
      <Dot />
      {t('Off')}
    </span>
  );
  return (
    <>
      <PageHero icon={icon} title={t('Alerts')} actions={mib} />
      <Bento>
        <Tile
          icon={<Network size={15} />}
          title={t('Agent')}
          span={2}
          right={
            <>
              {status}
              <Switch checked={draft.enabled} onChange={(v) => edit({ enabled: v })} title={t('Answer the supervision')} />
            </>
          }
        >
          {st.error && <p className="core-warn">{friendly(st.error)}</p>}
          <div className="mon-two">
            <Field label={t('Community')}>
              <input type="password" value={draft.community} autoComplete="new-password" onChange={(e) => edit({ community: e.target.value })} />
            </Field>
            <Field label={t('UDP port')} group>
              <NumberField value={draft.port} min={1} max={65535} onChange={(v) => edit({ port: Math.round(v) })} />
            </Field>
            <Field label={t('Contact')}>
              <input value={draft.contact} placeholder="technique@exemple.fr" onChange={(e) => edit({ contact: e.target.value })} />
            </Field>
            <Field label={t('Location')}>
              <input value={draft.location} placeholder={t('Control room A, rack 3')} onChange={(e) => edit({ location: e.target.value })} />
            </Field>
          </div>
        </Tile>
        <Tile icon={<ShieldCheck size={15} />} title={t('Allowed machines')}>
          <textarea className="st-mono mon-area" aria-label={t('Allowed machines')} placeholder={'10.0.0.5\n10.0.0.0/24'} value={lines(draft.allowed)} onChange={(e) => edit({ allowed: split(e.target.value) })} />
        </Tile>
        <Tile icon={<Send size={15} />} title={t('Trap destinations')}>
          <textarea className="st-mono mon-area" aria-label={t('Trap destinations')} placeholder="10.0.0.9:162" value={lines(draft.traps)} onChange={(e) => edit({ traps: split(e.target.value) })} />
        </Tile>
        <Tile
          icon={<ListTree size={15} />}
          title={t('What the agent answers')}
          span={4}
          right={
            <span className="mon-w">
              {tn(st.walk.length, '{n} value', '{n} values')} · <span className="st-mono">{st.root}</span>
            </span>
          }
        >
          <table className="mon-walk">
            <tbody>
              {st.walk.map((w) => (
                <tr key={w.oid}>
                  <td className="st-mono st-muted">{w.oid}</td>
                  <td>{w.name}</td>
                  <td className="st-mono">{w.value}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Tile>
      </Bento>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setDraft(st.settings)} />
    </>
  );
}
