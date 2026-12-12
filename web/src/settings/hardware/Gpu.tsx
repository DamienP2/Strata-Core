// Réglages › Matériel › GPU : chaque GPU (NVIDIA, Intel, AMD), sa charge sur 60 s, qui y travaille
// (les tâches du Core, les plugins), ce qu'il encode et décode ; son rôle et la répartition du travail
// du Core entre les GPU. Rôle et répartition s'appliquent aussitôt (un état, pas un formulaire).
// Les plugins lisent les mêmes informations (`/api/hardware/shared`) pour choisir leur GPU.
import { useState } from 'react';
import { Cast, Cpu, Gpu as GpuIcon, RefreshCw } from 'lucide-react';
import { Empty, Segmented, formatBytes, t, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { appIcon, plainName } from '../../icons';
import { useResource } from '../../resource';
import { PageHero } from '../PageHero';

export interface GpuUsage {
  gpu: number;
  encoder: number;
  decoder: number;
  memoryUsedMb: number;
  temperature?: number | null;
  power?: number | null;
  sessions?: number | null;
}

interface Point {
  t: number;
  gpu: number;
  encoder: number;
  decoder: number;
  memoryUsedMb: number;
  temperature?: number | null;
}

interface ProcUse {
  gpu: number;
  encoder: number;
  decoder: number;
  memory: number;
}

type Work = 'encode' | 'decode';
type Role = 'all' | 'encode' | 'decode' | 'off';
type Mode = 'balance' | 'first';

interface Consumer {
  app: string;
  appName?: string | null;
  appIcon?: string | null;
  kind?: 'output' | 'input' | 'relay' | null;
  name: string;
  work: Work[];
  codec?: string | null;
  format?: string | null;
  kbps?: number | null;
  use?: ProcUse | null;
}

export interface Gpu {
  pci: string;
  vendor: 'nvidia' | 'intel' | 'amd' | 'other';
  name: string;
  driver?: string | null;
  driverVersion?: string | null;
  renderNode?: string | null;
  memoryMb?: number | null;
  api?: 'nvenc' | 'vaapi' | null;
  encode: string[];
  decode: string[];
  nvencLimit?: number | null;
  ready: boolean;
  note?: string | null;
  usage?: GpuUsage | null;
}

/** Un GPU sur sa page : son rôle, ses 60 dernières secondes, qui y travaille. */
interface GpuView extends Gpu {
  role: Role;
  history: Point[];
  consumers: Consumer[];
  fallbacks: number;
}

interface GpusData {
  gpus: GpuView[];
  mode: Mode;
}

const VENDOR: Record<Gpu['vendor'], string> = { nvidia: 'NVIDIA', intel: 'Intel', amd: 'AMD', other: '—' };
const API: Record<string, string> = { nvenc: 'NVENC / NVDEC', vaapi: 'VA-API' };
const CODEC: Record<string, string> = { h264: 'H.264', hevc: 'HEVC', av1: 'AV1', vp9: 'VP9', jpeg: 'JPEG', mpeg2video: 'MPEG-2' };
const codec = (c: string) => CODEC[c] ?? c.toUpperCase();
const KIND: Record<string, string> = { output: 'IP stream', input: 'Source', relay: 'Relay' };
const pct = (v?: number | null) => (v == null ? '—' : `${Math.round(v)} %`);

/** La courbe des 60 dernières secondes (0 → `max`). */
function Spark({ values, max }: { values: number[]; max: number }) {
  const W = 200;
  const H = 34;
  if (values.length < 2) return <svg viewBox={`0 0 ${W} ${H}`} aria-hidden="true" />;
  const s = W / (values.length - 1);
  const pts = values.map((v, i) => `${(i * s).toFixed(1)},${(H - 2 - (Math.min(v, max) / (max || 1)) * (H - 4)).toFixed(1)}`).join(' ');
  return (
    <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
      <polyline points={`0,${H} ${pts} ${W},${H}`} fill="var(--accent)" fillOpacity={0.12} stroke="none" />
      <polyline points={pts} fill="none" stroke="var(--accent)" strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

function Meter({ label, value, unit, values, max }: { label: string; value: string; unit?: string; values?: number[]; max?: number }) {
  return (
    <div className="core-gpu-m">
      <div className="k">{label}</div>
      <div className="v">
        {value}
        {unit && <small>{unit}</small>}
      </div>
      <Spark values={values ?? []} max={max ?? 100} />
    </div>
  );
}

function Who({ c }: { c: Consumer }) {
  const Icon = c.app === 'core' ? Cast : c.app === 'system' ? Cpu : appIcon(c.appIcon ?? '');
  const name = c.kind ? t('{kind} “{name}”', { kind: t(KIND[c.kind] ?? c.kind), name: c.name }) : c.name;
  const app = c.app === 'core' ? 'Core' : c.app === 'system' ? t('System') : plainName(c.appName ?? c.app);
  return (
    <div className="core-gpu-who">
      <span className="ic">
        <Icon size={14} />
      </span>
      <div>
        {name}
        <small>{app}</small>
      </div>
    </div>
  );
}

function GpuCard({ g, role, busy, onRole }: { g: GpuView; role: Role; busy: boolean; onRole: (r: Role) => void }) {
  const u = g.usage;
  const h = g.history;
  const off = role === 'off';
  const used = g.consumers;
  const mem = u ? (u.memoryUsedMb / 1024).toFixed(1) : '—';
  const sub = [VENDOR[g.vendor], g.driverVersion || g.driver, `PCI ${g.pci}`].filter(Boolean).join(' · ');
  const count = (w: Work) => used.filter((c) => c.work.includes(w)).length;
  const temp = u?.temperature;
  const chips = (list: string[]) => (
    <span className="core-gpu-chips">
      {list.length ? list.map((c) => <span key={c} className="core-gpu-tag">{codec(c)}</span>) : '—'}
    </span>
  );
  return (
    <section className="core-gpu">
      <div className="core-gpu-head">
        <span className="ic">
          <GpuIcon size={18} />
        </span>
        <div>
          <h3>{g.name}</h3>
          <small>{sub}</small>
        </div>
        <span className="st-spacer" />
        <select className="st-input core-gpu-role" value={role} disabled={busy} aria-label={g.name} onChange={(e) => onRole(e.target.value as Role)}>
          <option value="all">{t('All work')}</option>
          <option value="encode">{t('Encoding')}</option>
          <option value="decode">{t('Decoding')}</option>
          <option value="off">{t('Turned off')}</option>
        </select>
      </div>
      {g.note && <p className="core-warn core-gpu-note">{friendly(g.note)}</p>}
      <div className="core-gpu-meters">
        <Meter label="GPU" value={u ? String(Math.round(u.gpu)) : '—'} unit={u ? '%' : undefined} values={h.map((p) => p.gpu)} />
        <Meter label={t('Encoder')} value={u ? String(Math.round(u.encoder)) : '—'} unit={u ? '%' : undefined} values={h.map((p) => p.encoder)} />
        <Meter label={t('Decoder')} value={u ? String(Math.round(u.decoder)) : '—'} unit={u ? '%' : undefined} values={h.map((p) => p.decoder)} />
        <Meter
          label={t('Memory')}
          value={mem}
          unit={u ? (g.memoryMb ? `/ ${formatBytes(g.memoryMb * 1048576)}` : t('GB')) : undefined}
          values={h.map((p) => p.memoryUsedMb)}
          max={g.memoryMb ?? Math.max(1, ...h.map((p) => p.memoryUsedMb)) * 2}
        />
        <Meter
          label={t('Temperature')}
          value={temp == null ? '—' : String(Math.round(temp))}
          unit={temp == null ? undefined : ['°C', u?.power != null ? `${Math.round(u.power)} W` : null].filter(Boolean).join(' · ')}
          values={temp == null ? [] : h.map((p) => p.temperature ?? 0)}
        />
      </div>
      <div className="core-gpu-body">
        <div className="core-gpu-use">
          {used.length ? (
            <table className="core-gpu-t">
              <thead>
                <tr>
                  <th>{t('In use by')}</th>
                  <th>{t('Task')}</th>
                  <th className="n">GPU</th>
                  <th className="n">{t('Enc.')}</th>
                  <th className="n">{t('Dec.')}</th>
                  <th className="n">{t('Memory')}</th>
                </tr>
              </thead>
              <tbody>
                {used.map((c, i) => (
                  <tr key={`${c.app}/${c.kind ?? ''}/${c.name}/${i}`}>
                    <td>
                      <Who c={c} />
                    </td>
                    <td>
                      <span className="core-gpu-task">
                        {c.work.map((w) => (
                          <span key={w} className="core-gpu-tag">
                            {t(w === 'encode' ? 'Encoding' : 'Decoding')}
                          </span>
                        ))}
                        {[c.codec ? codec(c.codec) : null, c.format, c.kbps ? `${(c.kbps / 1000).toLocaleString()} Mb/s` : null].filter(Boolean).join(' · ')}
                      </span>
                    </td>
                    <td className="n">
                      {pct(c.use?.gpu)}
                      {c.use && (
                        <span className="core-gpu-bar">
                          <i style={{ width: `${Math.min(100, c.use.gpu)}%` }} />
                        </span>
                      )}
                    </td>
                    <td className="n">{pct(c.use?.encoder)}</td>
                    <td className="n">{pct(c.use?.decoder)}</td>
                    <td className="n">{c.use ? formatBytes(c.use.memory) : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <div className="core-gpu-empty">{off ? t('Turned off') : t('Unused')}</div>
          )}
        </div>
        <aside className="core-gpu-side">
          <div className="core-gpu-kv">
            <span>{t('Interface')}</span>
            <span>{g.api ? API[g.api] : '—'}</span>
          </div>
          <div className="core-gpu-kv">
            <span>{t('Encodes')}</span>
            {chips(g.encode)}
          </div>
          <div className="core-gpu-kv">
            <span>{t('Decodes')}</span>
            {chips(g.decode)}
          </div>
          <div className="core-gpu-sep" />
          <div className="core-gpu-kv">
            <span>{t('Node')}</span>
            <span className="st-mono">{g.renderNode ?? '—'}</span>
          </div>
          {g.memoryMb ? (
            <div className="core-gpu-kv">
              <span>{t('Memory')}</span>
              <span>{formatBytes(g.memoryMb * 1048576)}</span>
            </div>
          ) : null}
        </aside>
      </div>
      <div className="core-gpu-foot">
        <span>
          {t('Encodings')} <b>{count('encode')}</b>
        </span>
        <span>
          {t('Decodings')} <b>{count('decode')}</b>
        </span>
        {g.api === 'nvenc' && u?.sessions != null && (
          <span>
            {t('NVENC sessions')} <b>{u.sessions}</b>
            {g.nvencLimit != null && ` / ${g.nvencLimit === 0 ? t('unlimited') : g.nvencLimit}`}
          </span>
        )}
        <span className="st-spacer" />
        <span>
          {t('CPU fallback')} <b>{g.fallbacks}</b>
        </span>
      </div>
    </section>
  );
}

export function GpuPage() {
  // Relue toutes les 3 s (la charge), et dès qu'un réglage du matériel change ailleurs.
  const res = useResource<GpusData>('/api/hardware/gpus', 'hardware', { ms: 3000 });
  // Un rôle ou la répartition en cours d'envoi : montré aussitôt, remis si le serveur refuse.
  const [sent, setSent] = useState<{ mode?: Mode; roles: Record<string, Role> }>({ roles: {} });
  const data = res.data;
  const gpus = data?.gpus ?? null;
  const mode = sent.mode ?? data?.mode ?? 'balance';
  const put = async (body: { mode?: Mode; roles?: Record<string, Role> }) => {
    setSent((s) => ({ mode: body.mode ?? s.mode, roles: { ...s.roles, ...body.roles } }));
    try {
      await api('PUT', '/api/hardware/gpus/settings', body);
      await res.reload();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSent((s) => {
        const roles = { ...s.roles };
        for (const k of Object.keys(body.roles ?? {})) delete roles[k];
        return { mode: body.mode ? undefined : s.mode, roles };
      });
    }
  };
  return (
    <>
      <PageHero
        icon={<GpuIcon size={26} />}
        title="GPU"
        actions={
          <div className="core-gpu-hero">
            {gpus && gpus.length > 1 && (
              <>
                <span className="lbl">{t('Distribution')}</span>
                <Segmented<Mode>
                  value={mode}
                  options={[
                    { value: 'balance', label: t('Balanced'), disabled: sent.mode !== undefined },
                    { value: 'first', label: t('First card'), disabled: sent.mode !== undefined },
                  ]}
                  onChange={(m) => m !== mode && void put({ mode: m })}
                />
              </>
            )}
            <button type="button" className="st-btn" onClick={() => void res.reload().catch(() => {})}>
              <RefreshCw size={14} /> {t('Look again')}
            </button>
          </div>
        }
      />
      {gpus && gpus.length === 0 && (
        <div className="core-empty">
          <Empty icon={GpuIcon} text={t('No GPU: the apps encode and render with the processors.')} />
        </div>
      )}
      {gpus?.map((g) => (
        <GpuCard key={g.pci} g={g} role={sent.roles[g.pci] ?? g.role} busy={g.pci in sent.roles} onRole={(r) => void put({ roles: { [g.pci]: r } })} />
      ))}
    </>
  );
}
