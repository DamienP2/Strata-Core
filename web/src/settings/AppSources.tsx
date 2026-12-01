// Les sources d'une appli (Réglages › son appli › Sources) : son quota — les sources qu'elle peut lire,
// combien à la fois, les cœurs qu'elle peut prendre — et ce qu'elle lit et prend en ce moment.
import { useEffect, useState } from 'react';
import { Card, Field, FieldGrid, NumberField, Segmented, Switch, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { usePoll } from '../poll';
import { SourceLogo, type SourceInfo } from './SourceIdentity';

interface Quota {
  allowed: string[];
  maxSources: number;
  maxCores: number;
}

interface Quotas {
  quotas: Record<string, Quota>;
  reading: Record<string, string[]>;
  cores: Record<string, number>;
}

const NONE: Quota = { allowed: [], maxSources: 0, maxCores: 0 };

export function AppSourcesPage({ id, appName }: { id: string; appName: string }) {
  const live = usePoll<Quotas>('/api/sources/quotas', 3000);
  const [q, setQ] = useState<Quota | null>(null);
  const [sources, setSources] = useState<SourceInfo[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    api<{ sources: SourceInfo[] }>('GET', '/api/sources?all=1')
      .then((r) => setSources(r.sources.filter((s) => s.enabled && s.way !== 'out').sort((a, b) => a.label.localeCompare(b.label))))
      .catch(() => setSources([]));
  }, []);
  useEffect(() => {
    if (live && !q) setQ({ ...NONE, ...(live.quotas[id] ?? {}) });
  }, [live, q, id]);
  if (!q || !live) return null;
  const reading = live.reading[id] ?? [];
  const cores = live.cores[id];
  const some = q.allowed.length > 0;
  const label = (k: string) => sources.find((s) => s.key === k)?.label ?? k;
  const save = async () => {
    setBusy(true);
    try {
      await api('PUT', '/api/sources/quotas', { app: id, ...q });
      toast(t('Saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  return (
    <div className="core-appsrc">
      <Card
        title={t('Now')}
        actions={null}
      >
        <div className="core-all-sum">
          <div>
            <small>{t('Sources read')}</small>
            <b>
              {reading.length}
              {q.maxSources ? <span className="st-muted"> / {q.maxSources}</span> : null}
            </b>
          </div>
          <div>
            <small>{t('Cores taken by {app}', { app: appName })}</small>
            <b>
              {cores != null ? String(cores).replace('.', ',') : '—'}
              {q.maxCores ? <span className="st-muted"> / {String(q.maxCores).replace('.', ',')}</span> : null}
            </b>
          </div>
        </div>
        {reading.length > 0 && <p className="st-muted core-appsrc-now">{reading.map(label).join(' · ')}</p>}
      </Card>
      <Card title={t('Quota')}>
        <FieldGrid>
          <Field label={t('Sources read at once, at most')} hint={t('0: no limit.')}>
            <NumberField value={q.maxSources} min={0} max={1000} onChange={(v) => setQ({ ...q, maxSources: Math.round(v) })} />
          </Field>
          <Field label={t('Cores, at most')} hint={t('0: no limit. Beyond it, what is started by hand is refused.')}>
            <NumberField value={q.maxCores} min={0} max={1024} step={0.5} precision={1} onChange={(v) => setQ({ ...q, maxCores: v })} />
          </Field>
        </FieldGrid>
        <Field label={t('Sources it may read')}>
          <Segmented<'all' | 'some'>
            value={some ? 'some' : 'all'}
            options={[
              { value: 'all', label: t('All active sources') },
              { value: 'some', label: t('Only these') },
            ]}
            onChange={(v) => setQ({ ...q, allowed: v === 'all' ? [] : sources.map((s) => s.key) })}
          />
        </Field>
        {some && (
          <div className="core-appsrc-list">
            {sources.map((s) => (
              <label key={s.key} className="core-appsrc-item">
                <Switch
                  checked={q.allowed.includes(s.key)}
                  onChange={(on) => setQ({ ...q, allowed: on ? [...q.allowed, s.key] : q.allowed.filter((k) => k !== s.key) })}
                />
                <SourceLogo s={s} size={22} />
                <span>{s.label}</span>
              </label>
            ))}
          </div>
        )}
        <div className="st-row core-appsrc-save">
          <button type="button" className="st-btn primary" disabled={busy} onClick={() => void save()}>
            {t('Save')}
          </button>
        </div>
      </Card>
    </div>
  );
}
