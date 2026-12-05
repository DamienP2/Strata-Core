// Réglages › Applis › MOS : le serveur face à la rédaction (NRCS) ; son état, ses réglages (dans
// une fenêtre), les conducteurs reçus et les applis qui ont des objets MOS.
import { useRef, useState } from 'react';
import { Copy, ListOrdered, Puzzle, Settings2 } from 'lucide-react';
import { Badge, Card, Empty, Field, Modal, NumberField, PageHead, Switch, t, timeAgo, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { useJsonState, useRepeat } from '../poll';

interface Settings {
  enabled: boolean;
  mosId: string;
  ncsId: string;
  lowerPort: number;
  upperPort: number;
  ncsHost: string;
  ncsPort: number;
}

interface State {
  settings: Settings;
  status: {
    state: 'off' | 'listening' | 'connected';
    connections: number;
    lastMessage: string | null;
    error: string | null;
    report: { host: string | null; connected: boolean; error: string | null; lastStatus: string | null };
  };
  runningOrders: { id: string; slug: string; stories: number; items: number; updated: number }[];
  apps: { id: string; name: string; objects: number | null; plugin: string | null; url: string | null }[];
}

export function MosPage() {
  const [st, setSt] = useJsonState<State | null>(null);
  const [editing, setEditing] = useState(false);
  const first = useRef(true);
  useRepeat('mos', 3000, async (alive) => {
    const isFirst = first.current;
    try {
      const r = await api<State>('GET', '/api/mos');
      first.current = false;
      if (alive()) setSt(r);
    } catch (e) {
      first.current = false;
      if (isFirst && alive()) toast(friendly(e), 'error');
    }
  });
  if (!st) return <PageHead title="MOS" />;
  const s = st.status;
  const pill =
    s.error && s.state === 'off' ? (
      <Badge tone="bad" title={friendly(s.error)}>
        {t('Error')}
      </Badge>
    ) : s.state === 'connected' ? (
      <Badge tone="ok">
        {t('Connected')} · {s.connections}
      </Badge>
    ) : s.state === 'listening' ? (
      <Badge tone={s.error ? 'warn' : 'accent'} title={s.error ? friendly(s.error) : undefined}>
        {t('Listening')}
      </Badge>
    ) : (
      <Badge>{t('Off')}</Badge>
    );
  return (
    <>
      <PageHead title="MOS" sub={st.settings.mosId}>
        {pill}
        <button type="button" className="st-btn" onClick={() => setEditing(true)}>
          <Settings2 size={14} /> {t('Settings')}
        </button>
      </PageHead>

      <Card icon={<ListOrdered size={16} />} title={t('Running orders')}>
        {st.runningOrders.length === 0 ? (
          <Empty text={t('None')} />
        ) : (
          <table className="core-table">
            <thead>
              <tr>
                <th>{t('Name')}</th>
                <th className="num">{t('Stories')}</th>
                <th className="num">{t('Items')}</th>
                <th className="num">{t('Updated')}</th>
              </tr>
            </thead>
            <tbody>
              {st.runningOrders.map((r) => (
                <tr key={r.id}>
                  <td title={r.id}>{r.slug || r.id}</td>
                  <td className="num">{r.stories}</td>
                  <td className="num">{r.items}</td>
                  <td className="num st-muted">{r.updated ? timeAgo(r.updated) : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <Card icon={<Puzzle size={16} />} title={t('Plugins')}>
        {st.apps.length === 0 ? (
          <Empty text={t('None')} />
        ) : (
          <table className="core-table">
            <thead>
              <tr>
                <th>{t('App')}</th>
                <th className="num">{t('Objects')}</th>
                <th>{t('Plugin')}</th>
              </tr>
            </thead>
            <tbody>
              {st.apps.map((a) => (
                <tr key={a.id}>
                  <td>{a.name}</td>
                  <td className="num">{a.objects ?? '—'}</td>
                  <td>
                    {a.url ? (
                      <div className="core-sto-dir">
                        <span className="st-mono" title={a.url}>
                          {a.url}
                        </span>
                        <button type="button" className="st-btn small ghost" data-tip={t('Copy')} onClick={() => void navigator.clipboard?.writeText(a.url!).then(() => toast(t('Copied')))}>
                          <Copy size={13} />
                        </button>
                      </div>
                    ) : (
                      <span className="st-muted">—</span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      {editing && <SettingsDialog value={st.settings} onClose={() => setEditing(false)} onSaved={(r) => { setSt(r); setEditing(false); }} />}
    </>
  );
}

function SettingsDialog({ value, onClose, onSaved }: { value: Settings; onClose: () => void; onSaved: (s: State) => void }) {
  const [d, setD] = useState(value);
  const [saving, setSaving] = useState(false);
  const edit = (p: Partial<Settings>) => setD({ ...d, ...p });
  const save = async () => {
    setSaving(true);
    try {
      const r = await api<State>('PUT', '/api/mos', d);
      if (r.status.error) toast(friendly(r.status.error), 'error');
      else toast(t('Settings saved'));
      onSaved(r);
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  const port = (v: number) => Math.min(65535, Math.max(1, Math.round(v)));
  return (
    <Modal
      wide
      title="MOS"
      icon={<Settings2 size={16} />}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={saving || JSON.stringify(d) === JSON.stringify(value)}>
            {t('Save')}
          </button>
        </>
      }
    >
      <Switch checked={d.enabled} onChange={(v) => edit({ enabled: v })} label={t('Enabled')} />
      <Field label="MOS ID" className="core-line">
        <input value={d.mosId} onChange={(e) => edit({ mosId: e.target.value })} />
      </Field>
      <Field label="NCS ID" className="core-line">
        <input value={d.ncsId} placeholder={t('Automatic')} onChange={(e) => edit({ ncsId: e.target.value })} />
      </Field>
      <Field label={t('Lower port')} className="core-line" group>
        <NumberField value={d.lowerPort} min={1} max={65535} onChange={(v) => edit({ lowerPort: port(v) })} />
      </Field>
      <Field label={t('Upper port')} className="core-line" group>
        <NumberField value={d.upperPort} min={1} max={65535} onChange={(v) => edit({ upperPort: port(v) })} />
      </Field>
      <Field label={t('NCS address')} className="core-line">
        <input value={d.ncsHost} placeholder="10.0.0.20" onChange={(e) => edit({ ncsHost: e.target.value })} />
      </Field>
      <Field label={t('NCS port')} className="core-line" group>
        <NumberField value={d.ncsPort} min={1} max={65535} onChange={(v) => edit({ ncsPort: port(v) })} />
      </Field>
    </Modal>
  );
}
