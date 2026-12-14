// Maquette de Réglages › Matériel › GPU : la vraie page (web/src/settings/hardware/Gpu.tsx), recopiée
// avec ses vraies classes et des données fausses (une RTX 2080 de 8 Go), sans serveur. Ajouts : les
// modèles d'IA chargés dans « Utilisé par », le rôle « IA », et les moteurs (ONNX Runtime, TensorRT)
// dans l'accélération GPU. Montrée par ia.tsx (docs/maquettes/ia.html).
import { useEffect, useRef, useState } from 'react';
import { ArrowUp, Cast, Cpu, Download, Gpu as GpuIcon, GripVertical, Pause, Play, RefreshCw, Trash2, X, Zap } from 'lucide-react';
import { formatBytes, confirmDialog, locale, t } from '@strata/ui';
import { appIcon, plainName } from '../src/icons';
import { PageHero } from '../src/settings/PageHero';
import { Row, State } from '../src/settings/Rows';

const MB = 1048576;
export const GPU_MB = 8192;
export const GPU_NAME = 'NVIDIA GeForce RTX 2080';

type Work = 'encode' | 'decode' | 'render' | 'ai';
type Role = 'all' | 'encode' | 'decode' | 'ai' | 'off';

interface ProcUse {
  gpu: number;
  encoder: number;
  decoder: number;
  memory: number;
}

export interface Consumer {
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

interface Point {
  t: number;
  gpu: number;
  encoder: number;
  decoder: number;
  memoryUsedMb: number;
  temperature?: number | null;
}

interface Job {
  id: string;
  app: string;
  appName: string;
  appIcon?: string | null;
  name: string;
  task?: string | null;
  work: Work;
  codec?: string | null;
  format?: string | null;
  state: 'queued' | 'running' | 'paused';
  held: boolean;
  card?: string | null;
  progress?: number | null;
  speed?: number | null;
  eta?: number | null;
}

/** Un moteur d'inférence installé par le Core (les plugins s'en servent). */
export interface Runtime {
  id: 'onnx' | 'trt';
  name: string;
  version: string;
  bytes: number;
  installed: boolean;
  /** En cours d'installation (0 à 100). */
  progress?: number;
}

/** Ce qui tourne sur la carte, hors modèles d'IA (mémoire en Mo). */
export const BASE: Consumer[] = [
  { app: 'core', kind: 'output', name: 'YouTube', work: ['encode'], codec: 'h264', format: '1080p50', kbps: 6000, use: { gpu: 6, encoder: 22, decoder: 0, memory: 340 } },
  { app: 'core', kind: 'input', name: 'Duplex Lyon', work: ['decode'], codec: 'h264', format: '1080p25', use: { gpu: 2, encoder: 0, decoder: 11, memory: 180 } },
  { app: 'graphics', appName: 'Strata Graphics', appIcon: 'layers', name: 'Habillage JT', work: ['render'], format: '1080i50', use: { gpu: 18, encoder: 0, decoder: 0, memory: 1450 } },
  { app: 'livecut', appName: 'Strata LiveCut', appIcon: 'scissors', name: 'Découpe direct', work: ['render', 'decode'], codec: 'hevc', format: '1080p50', use: { gpu: 7, encoder: 0, decoder: 9, memory: 640 } },
];

export const usedMb = (list: Consumer[]) => list.reduce((s, c) => s + (c.use?.memory ?? 0), 0);

const JOBS: Job[] = [
  { id: 'j1', app: 'livecut', appName: 'Strata LiveCut', appIcon: 'scissors', name: 'Interview maire', work: 'encode', codec: 'hevc', format: '1080p50', state: 'running', held: false, card: 'RTX 2080', progress: 42, speed: 3.1, eta: 74 },
  { id: 'j2', app: 'livecut', appName: 'Strata LiveCut', appIcon: 'scissors', name: 'JT 13h', task: 'Transcription · Whisper small', work: 'ai', state: 'queued', held: false },
  { id: 'j3', app: 'media', appName: 'Strata Media', appIcon: 'film', name: 'Archives 1998', work: 'encode', codec: 'h264', format: '1080p25', state: 'queued', held: false },
];

const VENDOR = 'NVIDIA';
const API: Record<string, string> = { nvenc: 'NVENC / NVDEC', vaapi: 'VA-API' };
const CODEC: Record<string, string> = { h264: 'H.264', hevc: 'HEVC', av1: 'AV1', vp9: 'VP9', jpeg: 'JPEG', mpeg2video: 'MPEG-2' };
const codec = (c: string) => CODEC[c] ?? c.toUpperCase();
const KIND: Record<string, string> = { output: 'IP stream', input: 'Source', relay: 'Relay' };
const WORK: Record<Work, string> = { encode: 'Encoding', decode: 'Decoding', render: 'Rendering', ai: 'IA' };
const pct = (v?: number | null) => (v == null ? '—' : `${Math.round(v)} %`);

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

/** 60 points qui bougent autour des valeurs de la carte. */
function useHistory(used: Consumer[]) {
  const cur = useRef(used);
  cur.current = used;
  const sample = (k: number): Point => {
    const c = cur.current;
    const sum = (f: (u: ProcUse) => number) => c.reduce((s, x) => s + (x.use ? f(x.use) : 0), 0);
    const n = () => (Math.random() - 0.5) * 6;
    return {
      t: k,
      gpu: Math.max(0, sum((u) => u.gpu) + n()),
      encoder: Math.max(0, sum((u) => u.encoder) + n()),
      decoder: Math.max(0, sum((u) => u.decoder) + n()),
      memoryUsedMb: usedMb(c) + (Math.random() - 0.5) * 40,
      temperature: 61 + Math.random() * 3,
    };
  };
  const [h, setH] = useState<Point[]>(() => Array.from({ length: 60 }, (_, i) => sample(i)));
  useEffect(() => {
    const id = setInterval(() => setH((l) => [...l.slice(1), sample(l[l.length - 1].t + 1)]), 1000);
    return () => clearInterval(id);
  }, []);
  return h;
}

function GpuCard({ used, role, jobs, onRole }: { used: Consumer[]; role: Role; jobs: number; onRole: (r: Role) => void }) {
  const h = useHistory(used);
  const u = h[h.length - 1];
  const off = role === 'off';
  const mem = (u.memoryUsedMb / 1024).toFixed(1);
  const sub = [VENDOR, '565.57.01', 'PCI 0000:65:00.0'].join(' · ');
  const count = (w: Work) => used.filter((c) => c.work.includes(w)).length;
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
          <h3>{GPU_NAME}</h3>
          <small>{sub}</small>
        </div>
        <span className="st-spacer" />
        <select className="st-input core-gpu-role" value={role} aria-label={GPU_NAME} onChange={(e) => onRole(e.target.value as Role)}>
          <option value="all">{t('All work')}</option>
          <option value="encode">{t('Encoding')}</option>
          <option value="decode">{t('Decoding')}</option>
          <option value="ai">IA</option>
          <option value="off">{t('Turned off')}</option>
        </select>
      </div>
      <div className="core-gpu-meters">
        <Meter label="GPU" value={String(Math.round(u.gpu))} unit="%" values={h.map((p) => p.gpu)} />
        <Meter label={t('Encoder')} value={String(Math.round(u.encoder))} unit="%" values={h.map((p) => p.encoder)} />
        <Meter label={t('Decoder')} value={String(Math.round(u.decoder))} unit="%" values={h.map((p) => p.decoder)} />
        <Meter label={t('Memory')} value={mem} unit={`/ ${formatBytes(GPU_MB * MB)}`} values={h.map((p) => p.memoryUsedMb)} max={GPU_MB} />
        <Meter label={t('Temperature')} value={String(Math.round(u.temperature ?? 0))} unit="°C · 142 W" values={h.map((p) => p.temperature ?? 0)} />
      </div>
      <div className="core-gpu-body">
        <div className="core-gpu-use">
          {used.length && !off ? (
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
                            {t(WORK[w])}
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
                    <td className="n">{c.use ? formatBytes(c.use.memory * MB) : '—'}</td>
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
            <span>{API.nvenc}</span>
          </div>
          <div className="core-gpu-kv">
            <span>{t('Encodes')}</span>
            {chips(['h264', 'hevc'])}
          </div>
          <div className="core-gpu-kv">
            <span>{t('Decodes')}</span>
            {chips(['h264', 'hevc', 'vp9', 'mpeg2video', 'jpeg'])}
          </div>
          <div className="core-gpu-sep" />
          <div className="core-gpu-kv">
            <span>{t('Node')}</span>
            <span className="st-mono">/dev/dri/renderD128</span>
          </div>
          <div className="core-gpu-kv">
            <span>{t('Memory')}</span>
            <span>{formatBytes(GPU_MB * MB)}</span>
          </div>
        </aside>
      </div>
      <div className="core-gpu-foot">
        <span>
          {t('Encodings')} <b>{count('encode')}</b>
        </span>
        <span>
          {t('Decodings')} <b>{count('decode')}</b>
        </span>
        <span>
          IA <b>{count('ai')}</b>
        </span>
        <span>
          {t('NVENC sessions')} <b>1</b> / {t('unlimited')}
        </span>
        <span>
          {t('queue|Queue')} <b>{jobs}</b> {t('queue|running')}
        </span>
        <span className="st-spacer" />
        <span>
          {t('CPU fallback')} <b>0</b>
        </span>
      </div>
    </section>
  );
}

/** L'accélération GPU des plugins : un moteur par ligne (ONNX Runtime, TensorRT), installés par le Core. */
function AccelCard({ runtimes, onRuntime }: { runtimes: Runtime[]; onRuntime: (id: Runtime['id'], action: 'install' | 'cancel' | 'remove') => void }) {
  return (
    <section className="core-gpu core-gpu-acc">
      <div className="core-gpu-head">
        <span className="ic">
          <Zap size={18} />
        </span>
        <div>
          <h3>{t('GPU acceleration')}</h3>
          <small>CUDA 12.4 · cuDNN 9.5</small>
        </div>
      </div>
      <div className="core-sys-rows mq-rts">
        {runtimes.map((r) => (
          <Row
            key={r.id}
            label={
              <span className="mq-rt">
                <b>{r.name}</b>
                <small>{r.version}</small>
              </span>
            }
          >
            {r.progress != null ? (
              <span className="mq-dl">
                <span className="core-progress">
                  <span style={{ width: `${r.progress}%` }} />
                </span>
                <small>{Math.floor(r.progress)} %</small>
              </span>
            ) : (
              <State tone={r.installed ? 'ok' : undefined}>{r.installed ? `Installé · ${formatBytes(r.bytes * MB)}` : 'Non installé'}</State>
            )}
            {r.progress != null ? (
              <button type="button" className="st-btn small" onClick={() => onRuntime(r.id, 'cancel')}>
                <X size={14} /> {t('Cancel')}
              </button>
            ) : r.installed ? (
              <button
                type="button"
                className="st-btn small"
                onClick={() => void confirmDialog({ title: `Supprimer ${r.name} ?`, confirm: t('Delete'), danger: true }).then((ok) => ok && onRuntime(r.id, 'remove'))}
              >
                <Trash2 size={14} /> {t('Delete')}
              </button>
            ) : (
              <button type="button" className="st-btn small primary" onClick={() => onRuntime(r.id, 'install')}>
                <Download size={14} /> {t('Install')} <small>{formatBytes(r.bytes * MB)}</small>
              </button>
            )}
          </Row>
        ))}
      </div>
    </section>
  );
}

function clock(s: number) {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(Math.floor(s % 60)).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

const STATE: Record<Job['state'], [string, string]> = { running: ['run', 'job|Running'], paused: ['pause', 'Paused'], queued: ['', 'Waiting'] };

/** La file d'attente, comme la vraie, sur des travaux faux. */
function Queue({ jobs, setJobs }: { jobs: Job[]; setJobs: (f: (j: Job[]) => Job[]) => void }) {
  const [reserve, setReserve] = useState(30);
  const [perCard, setPerCard] = useState(2);
  const act = jobs.filter((j) => j.state !== 'queued');
  const wait = jobs.filter((j) => j.state === 'queued');
  const order = (id: string, action: string) =>
    setJobs((l) => {
      if (action === 'cancel') return l.filter((j) => j.id !== id);
      if (action === 'pause' || action === 'resume') return l.map((j) => (j.id === id ? { ...j, held: action === 'pause', state: action === 'pause' ? 'paused' : 'running' } : j));
      const i = l.findIndex((j) => j.id === id);
      const p = l.slice(0, i).map((j) => j.state).lastIndexOf('queued');
      if (p < 0) return l;
      const n = [...l];
      [n[p], n[i]] = [n[i], n[p]];
      return n;
    });
  const num = (v: number) => v.toLocaleString(locale(), { maximumFractionDigits: 1 });
  const row = (j: Job, i?: number) => {
    const Icon = appIcon(j.appIcon ?? '');
    const [cls, label] = STATE[j.state];
    const what = j.task || [t(WORK[j.work]), j.codec ? codec(j.codec) : null, j.format].filter(Boolean).join(' · ');
    const card = j.card ?? (j.state === 'queued' ? t('Auto') : t('Processor'));
    const waiting = j.state === 'queued';
    return (
      <tr key={j.id}>
        <td className="h">{waiting && <GripVertical size={14} />}</td>
        <td>
          <div className="core-gpu-who">
            <span className="ic">
              <Icon size={14} />
            </span>
            <div>
              {j.name}
              <small>{plainName(j.appName)}</small>
            </div>
          </div>
        </td>
        <td>
          <span className="core-gpu-task">{what}</span>
        </td>
        <td>{card}</td>
        <td>
          {waiting ? (
            <span className="st-muted">#{i}</span>
          ) : (
            <div className="core-gpq-prog">
              <span className="core-gpu-bar">
                <i style={{ width: `${Math.max(0, Math.min(100, j.progress ?? 0))}%` }} />
              </span>
              <small>
                {[j.progress != null ? `${Math.round(j.progress)} %` : '—', j.state === 'running' && j.speed != null ? `×${num(j.speed)}` : '—', j.state === 'running' && j.eta != null ? clock(j.eta) : '—'].join(' · ')}
              </small>
            </div>
          )}
        </td>
        <td>
          <span className={`core-gpq-st ${cls}`}>
            <i />
            {t(label)}
          </span>
        </td>
        <td>
          <div className="core-gpq-acts">
            {waiting ? (
              <button type="button" className="st-icon-btn ghost" title={t('Move up')} aria-label={t('Move up')} disabled={i === 1} onClick={() => order(j.id, 'up')}>
                <ArrowUp size={14} />
              </button>
            ) : (
              <button type="button" className="st-icon-btn ghost" title={t(j.held ? 'Resume' : 'Pause')} aria-label={t(j.held ? 'Resume' : 'Pause')} onClick={() => order(j.id, j.held ? 'resume' : 'pause')}>
                {j.held ? <Play size={14} /> : <Pause size={14} />}
              </button>
            )}
            <button type="button" className="st-icon-btn ghost" title={t('Cancel')} aria-label={t('Cancel')} onClick={() => order(j.id, 'cancel')}>
              <X size={14} />
            </button>
          </div>
        </td>
      </tr>
    );
  };
  return (
    <>
      <div className="core-gpq-bar">
        <label>
          {t('Real-time reserve')}
          <input type="range" min={0} max={80} step={5} value={reserve} onChange={(e) => setReserve(Number(e.target.value))} />
          <b>{reserve} %</b>
        </label>
        <label>
          {t('At once per card')}
          <input className="st-input" type="number" min={1} max={8} value={perCard} onChange={(e) => setPerCard(Math.max(1, Math.min(8, Math.round(Number(e.target.value)) || 1)))} />
        </label>
      </div>
      <div className="core-gpq">
        <table className="core-gpu-t core-gpq-t">
          <thead>
            <tr>
              <th />
              <th>{t('Job')}</th>
              <th>{t('Task')}</th>
              <th>{t('Card')}</th>
              <th>{t('Progress')}</th>
              <th>{t('State')}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {act.length > 0 && (
              <tr className="core-gpq-grp">
                <td colSpan={7}>
                  {t('job|Running')} · {act.length}
                </td>
              </tr>
            )}
            {act.map((j) => row(j))}
            {wait.length > 0 && (
              <tr className="core-gpq-grp">
                <td colSpan={7}>
                  {t('Waiting')} · {wait.length}
                </td>
              </tr>
            )}
            {wait.map((j, i) => row(j, i + 1))}
            {jobs.length === 0 && (
              <tr>
                <td colSpan={7} className="core-gpu-empty">
                  {t('Empty')}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </>
  );
}

export function GpuPage({ used, runtimes, onRuntime }: { used: Consumer[]; runtimes: Runtime[]; onRuntime: (id: Runtime['id'], action: 'install' | 'cancel' | 'remove') => void }) {
  const [tab, setTab] = useState<'cards' | 'queue'>('cards');
  const [role, setRole] = useState<Role>('all');
  const [jobs, setJobs] = useState(JOBS);
  return (
    <>
      <PageHero
        icon={<GpuIcon size={26} />}
        title="GPU"
        actions={
          <div className="core-gpu-hero">
            <button type="button" className="st-btn">
              <RefreshCw size={14} /> {t('Look again')}
            </button>
          </div>
        }
      />
      {tab === 'cards' && <AccelCard runtimes={runtimes} onRuntime={onRuntime} />}
      {tab === 'cards' && <GpuCard used={used} role={role} jobs={jobs.filter((j) => j.state === 'running').length} onRole={setRole} />}
      {tab === 'queue' && <Queue jobs={jobs} setJobs={setJobs} />}
      <nav className="core-bottom-tabs" aria-label="GPU">
        {(
          [
            ['cards', t('Cards'), 1],
            ['queue', t('Queue'), jobs.length],
          ] as const
        ).map(([id, label, n]) => (
          <button key={id} type="button" className={tab === id ? 'on' : undefined} aria-pressed={tab === id} onClick={() => setTab(id)}>
            {label}
            <small>{n}</small>
          </button>
        ))}
      </nav>
    </>
  );
}
