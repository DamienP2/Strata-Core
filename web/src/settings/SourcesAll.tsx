// Sources › Toutes : chaque source reçue, active ou non, ce qu'elle prend (mesuré quand elle tourne,
// estimé sinon), ses plafonds et les applis qui la lisent. Une source active est écrite en MXL en
// permanence et offerte aux applis ; une source coupée n'existe pas pour elles.
import { useState } from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { Badge, Empty, t } from '@strata/ui';
import { usePoll } from '../poll';
import { SourceLogo, SourceModal, SourceSwitch, switchable, useSource, type Limits } from './SourceIdentity';

interface Cost {
  cores: number;
  memoryMb: number;
  mxlMbps: number;
  format: string;
}

interface Row {
  key: string;
  label: string;
  kind: string;
  enabled: boolean;
  onDemand: boolean;
  format?: string | null;
  cores?: number | null;
  estimate: Cost;
  limits: Limits;
  apps: string[];
}

interface Usage {
  sources: Row[];
  machine: { cores: number; cpu?: number | null; memTotal?: number | null; memAvailable?: number | null };
  guard: { enabled: boolean; maxCpu: number; maxMemory: number };
}

const KINDS: Record<string, string> = { sdi: 'SDI', '2110': 'ST 2110', ndi: 'NDI', stream: 'Flux', pattern: 'Mire', audio: 'Audio', mxl: 'MXL' };

function kindOf(r: Row): string {
  if (r.key.startsWith('aes67/')) return 'AES67';
  if (r.kind === 'stream') return t('Network stream');
  if (r.kind === 'pattern') return t('Test pattern');
  return KINDS[r.kind] ?? r.kind;
}

function capped(l: Limits): string[] {
  const out: string[] = [];
  if (l.decode) out.push(l.decode.toUpperCase());
  if (l.threads) out.push(t('{n} threads', { n: l.threads }));
  if (l.maxHeight) out.push(`≤ ${l.maxHeight} p`);
  if (l.maxFps) out.push(`≤ ${l.maxFps} i/s`);
  if (l.bandwidth === 'low') out.push(t('reduced NDI'));
  return out;
}

const cores = (n: number) => (n >= 10 ? n.toFixed(0) : n.toFixed(2).replace(/0$/, '')).replace('.', ',');

function SourceRow({ r, max, reload }: { r: Row; max: number; reload: () => void }) {
  const s = useSource(r.key);
  const [editing, setEditing] = useState(false);
  const measured = r.enabled && r.cores != null;
  const used = measured ? (r.cores as number) : r.estimate.cores;
  const limits = capped(r.limits);
  return (
    <tr className={r.enabled ? '' : 'off'}>
      <td className="core-all-sw">{s && switchable(r.key) ? <SourceSwitch s={s} onChanged={reload} /> : <Badge tone="ok">{t('On')}</Badge>}</td>
      <td>
        <span className="core-all-name">
          <SourceLogo s={s ?? { label: r.label }} size={26} />
          <span>
            <b>{r.label}</b>
            <small className="st-muted">{kindOf(r)}</small>
          </span>
        </span>
      </td>
      <td className="st-mono">{r.enabled ? r.format || '—' : <span className="st-muted">{r.estimate.format || '—'}</span>}</td>
      <td>
        <span className="core-all-cpu" title={measured ? t('Measured') : t('Estimated')}>
          <span className="core-all-bar">
            <i style={{ width: `${Math.min(100, (used / Math.max(max, 0.01)) * 100)}%` }} className={measured ? '' : 'est'} />
          </span>
          <span className="st-mono">
            {measured ? '' : '≈ '}
            {cores(used)}
          </span>
        </span>
      </td>
      <td className="st-mono">{r.estimate.mxlMbps ? `${Math.round(r.estimate.mxlMbps)} Mb/s` : '—'}</td>
      <td>{limits.length ? <span className="core-all-tags">{limits.map((x) => <Badge key={x}>{x}</Badge>)}</span> : <span className="st-muted">—</span>}</td>
      <td>{r.apps.length ? r.apps.join(', ') : <span className="st-muted">—</span>}</td>
      <td className="core-all-act">
        {s && (
          <button type="button" className="st-btn small ghost" title={t('Settings of the source')} aria-label={t('Settings of the source')} onClick={() => setEditing(true)}>
            <SlidersHorizontal size={14} />
          </button>
        )}
        {editing && s && <SourceModal s={s} onClose={() => setEditing(false)} onSaved={reload} />}
      </td>
    </tr>
  );
}

export function SourcesAll() {
  const [tick, setTick] = useState(0);
  const u = usePoll<Usage>(`/api/sources/usage?r=${tick}`, 3000);
  if (!u) return null;
  // Rangées par nom seulement : une ligne ne bouge pas quand on l'active ou la coupe.
  const rows = [...u.sources].sort((a, b) => a.label.localeCompare(b.label));
  const on = rows.filter((r) => r.enabled);
  const total = on.reduce((n, r) => n + (r.cores ?? r.estimate.cores), 0);
  const max = Math.max(1, ...rows.map((r) => (r.enabled && r.cores != null ? r.cores : r.estimate.cores)));
  const reload = () => setTick((n) => n + 1);
  return (
    <div className="core-all">
      <div className="core-all-sum">
        <div>
          <small>{t('Active sources')}</small>
          <b>
            {on.length} <span className="st-muted">/ {rows.length}</span>
          </b>
        </div>
        <div>
          <small>{t('Cores taken by the sources')}</small>
          <b>
            {cores(total)} <span className="st-muted">/ {u.machine.cores}</span>
          </b>
        </div>
        <div>
          <small>{t('Processors of the server')}</small>
          <b>
            {u.machine.cpu ?? '—'} % <span className="st-muted">/ {u.guard.enabled ? `${u.guard.maxCpu} %` : '—'}</span>
          </b>
        </div>
      </div>
      {rows.length === 0 ? (
        <Empty text={t('No source yet')} />
      ) : (
        <table className="st-table core-all-table">
          <thead>
            <tr>
              <th>{t('Active')}</th>
              <th>{t('Source')}</th>
              <th>{t('Format')}</th>
              <th>{t('Cores')}</th>
              <th>MXL</th>
              <th>{t('Limits')}</th>
              <th>{t('Read by')}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <SourceRow key={r.key} r={r} max={max} reload={reload} />
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
