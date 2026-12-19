// Réglages › Matériel › GPU : chaque GPU (NVIDIA, Intel, AMD), sa charge sur 60 s, qui y travaille
// (les tâches du Core, les plugins), ce qu'il encode et décode ; son rôle et la répartition du travail
// du Core entre les GPU. Rôle et répartition s'appliquent aussitôt (un état, pas un formulaire).
// Les plugins demandent leur GPU au Core (un bail temps réel, ou un travail de la file d'attente) :
// l'onglet « File d'attente » montre ces travaux, leur ordre, leur avancement, et les règle.
// Avec une carte NVIDIA : l'accélération GPU des plugins, un moteur par ligne (ONNX Runtime et CUDA,
// TensorRT), installés par le Core. Les modèles d'IA chargés par les plugins sont dans « Utilisé par »
// (Système › IA) ; le rôle « IA » réserve une carte aux modèles.
import { useMemo, useState } from 'react';
import { ArrowUp, Cast, Cpu, Download, Gpu as GpuIcon, GripVertical, Pause, Play, RefreshCw, Trash2, X, Zap } from 'lucide-react';
import { ChangeTag, Dropdown, Empty, Segmented, Was, confirmDialog, formatBytes, locale, t, toast, type FieldChange, Table } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { appIcon, plainName } from '../../icons';
import { useRememberedTab } from '../../remember';
import { useResource } from '../../resource';
import { usePending, type Pending } from '../../changes/store';
import { gpuDoc, type GpuDoc } from '../../changes/kinds';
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

type Work = 'encode' | 'decode' | 'render' | 'ai';
type Role = 'all' | 'encode' | 'decode' | 'ai' | 'off';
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
  /** Un modèle d'IA : sa mémoire (octets), dite par son plugin ou estimée. */
  memory?: number | null;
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

/** Un travail de la file d'attente (un plugin l'y a déposé). */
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
  /** Mis en pause depuis la page. */
  held: boolean;
  gpu?: string | null;
  card?: string | null;
  progress?: number | null;
  speed?: number | null;
  eta?: number | null;
}

interface Versions {
  onnxruntime: string;
  cuda: string;
  cudnn: string;
}

interface InstallJob {
  running: boolean;
  done: number;
  total: number;
  error?: string | null;
}

/** L'accélération GPU des plugins : ONNX Runtime et les bibliothèques CUDA, TensorRT, dans le Core. */
interface Accel {
  available: boolean;
  installed?: (Versions & { bytes: number }) | null;
  /** Installée avant que le fournisseur TensorRT d'ONNX Runtime soit gardé. */
  outdated?: boolean;
  job: InstallJob;
  download: number;
  versions: Versions;
  tensorrt?: { installed?: { version: string; bytes: number } | null; job: InstallJob; download: number; version: string };
}

interface GpusData {
  gpus: GpuView[];
  mode: Mode;
  reserve: number;
  perCard: number;
  queue: Job[];
  accel?: Accel;
}

const VENDOR: Record<Gpu['vendor'], string> = { nvidia: 'NVIDIA', intel: 'Intel', amd: 'AMD', other: '—' };
const API: Record<string, string> = { nvenc: 'NVENC / NVDEC', vaapi: 'VA-API' };
const CODEC: Record<string, string> = { h264: 'H.264', hevc: 'HEVC', av1: 'AV1', vp9: 'VP9', jpeg: 'JPEG', mpeg2video: 'MPEG-2' };
const codec = (c: string) => CODEC[c] ?? c.toUpperCase();
const KIND: Record<string, string> = { output: 'IP stream', input: 'Source', relay: 'Relay' };
const WORK: Record<Work, string> = { encode: 'Encoding', decode: 'Decoding', render: 'Rendering', ai: 'AI' };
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

const ROLE_LABEL: Record<string, string> = { all: 'All work', encode: 'Encoding', decode: 'Decoding', ai: 'AI', off: 'Turned off' };
const roleText = (v: unknown) => t(ROLE_LABEL[String(v)] ?? String(v));

function GpuCard({ g, role, changed, jobs, onRole }: { g: GpuView; role: Role; changed?: FieldChange; jobs: number; onRole: (r: Role) => void }) {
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
          <h3>
            {g.name} {changed && <ChangeTag kind="changed" />}
          </h3>
          <small>{sub}</small>
          {changed && <Was {...changed} />}
        </div>
        <span className="st-spacer" />
        <Dropdown<Role>
          className={`core-gpu-role${changed ? ' core-dirty' : ''}`}
          title={g.name}
          value={role}
          options={[
            { value: 'all', label: t('All work') },
            { value: 'encode', label: t('Encoding') },
            { value: 'decode', label: t('Decoding') },
            { value: 'ai', label: t('AI') },
            { value: 'off', label: t('Turned off') },
          ]}
          onChange={onRole}
        />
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
            <Table className="core-gpu-t">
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
                    <td className="n">{c.use ? formatBytes(c.use.memory) : c.memory != null ? formatBytes(c.memory) : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </Table>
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
        {count('ai') > 0 && (
          <span>
            {t('AI')} <b>{count('ai')}</b>
          </span>
        )}
        {g.api === 'nvenc' && u?.sessions != null && (
          <span>
            {t('NVENC sessions')} <b>{u.sessions}</b>
            {g.nvencLimit != null && ` / ${g.nvencLimit === 0 ? t('unlimited') : g.nvencLimit}`}
          </span>
        )}
        <span>
          {t('queue|Queue')} <b>{jobs}</b> {t('queue|running')}
        </span>
        <span className="st-spacer" />
        <span>
          {t('CPU fallback')} <b>{g.fallbacks}</b>
        </span>
      </div>
    </section>
  );
}

/** Un moteur : son état (installé, sa taille), son installation en cours, ses actions. */
function RuntimeRow({ name, version, installed, job, download, update, onAct, busy }: {
  name: string;
  version: string;
  installed: number | null;
  job: InstallJob;
  download: number;
  update: boolean;
  onAct: (action: 'install' | 'cancel' | 'remove') => void;
  busy: boolean;
}) {
  const done = job.total ? Math.min(100, (job.done / job.total) * 100) : 0;
  const install = (label: string) => (
    <button type="button" className="st-btn small primary" disabled={busy} onClick={() => onAct('install')}>
      <Download size={14} /> {label} <small>{formatBytes(download)}</small>
    </button>
  );
  return (
    <div className={`core-sys-row${job.error && !job.running ? ' core-gpu-rt-err' : ''}`}>
      <span className="core-gpu-rt">
        <b>{name}</b>
        <small>{version}</small>
      </span>
      <span className="r">
        {job.running ? (
          <span className="core-ai-dl">
            <span className="core-progress">
              <span style={{ width: `${done}%` }} />
            </span>
            <small>{Math.floor(done)} %</small>
          </span>
        ) : job.error ? (
          <span className="core-sys-state" title={friendly(job.error)}>
            <span className="st-dot bad" />
            {t('Failed')}
          </span>
        ) : (
          <span className="core-sys-state">
            <span className={installed != null ? 'st-dot ok' : 'st-dot'} />
            {installed != null ? t('Installed · {size}', { size: formatBytes(installed) }) : t('Not installed')}
          </span>
        )}
        {job.running ? (
          <button type="button" className="st-btn small" disabled={busy} onClick={() => onAct('cancel')}>
            <X size={14} /> {t('Cancel')}
          </button>
        ) : installed != null ? (
          <>
            {update && install(t('Update'))}
            <button type="button" className="st-btn small danger" disabled={busy} onClick={() => onAct('remove')}>
              <Trash2 size={14} /> {t('Delete')}
            </button>
          </>
        ) : (
          install(t('Install'))
        )}
      </span>
    </div>
  );
}

/** L'accélération GPU des plugins : un moteur par ligne (ONNX Runtime, TensorRT), installés par le Core. */
function AccelCard({ a, reload }: { a: Accel; reload: () => Promise<unknown> }) {
  const [busy, setBusy] = useState(false);
  const act = async (runtime: 'onnxruntime' | 'tensorrt', name: string, action: 'install' | 'cancel' | 'remove') => {
    if (action === 'remove' && !(await confirmDialog({ title: t('Delete {name}?', { name }), confirm: t('Delete'), danger: true }))) return;
    setBusy(true);
    try {
      await api('POST', '/api/hardware/gpus/accel', { action, runtime });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const { installed: i, versions: v } = a;
  const shown = i ?? v;
  const trt = a.tensorrt;
  return (
    <section className="core-gpu core-gpu-acc">
      <div className="core-gpu-head">
        <span className="ic">
          <Zap size={18} />
        </span>
        <div>
          <h3>{t('GPU acceleration')}</h3>
          <small>{`CUDA ${shown.cuda} · cuDNN ${shown.cudnn}`}</small>
        </div>
      </div>
      <div className="core-sys-rows core-gpu-rts">
        <RuntimeRow
          name="ONNX Runtime"
          version={shown.onnxruntime}
          installed={i ? i.bytes : null}
          job={a.job}
          download={a.download}
          update={!!i && (i.onnxruntime !== v.onnxruntime || !!a.outdated)}
          busy={busy}
          onAct={(x) => void act('onnxruntime', 'ONNX Runtime', x)}
        />
        {trt && (
          <RuntimeRow
            name="TensorRT"
            version={trt.installed?.version ?? trt.version}
            installed={trt.installed ? trt.installed.bytes : null}
            job={trt.job}
            download={trt.download}
            update={!!trt.installed && trt.installed.version !== trt.version}
            busy={busy}
            onAct={(x) => void act('tensorrt', 'TensorRT', x)}
          />
        )}
      </div>
    </section>
  );
}

/** `1:05`, `1:02:03`. */
function clock(s: number) {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(Math.floor(s % 60)).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

const STATE: Record<Job['state'], [string, string]> = { running: ['run', 'job|Running'], paused: ['pause', 'Paused'], queued: ['', 'Waiting'] };

/** La file d'attente : ses réglages (appliqués aussitôt), les travaux en cours puis en attente. */
function Queue({ data, reload, d }: { data: GpusData; reload: () => Promise<unknown>; d: Pending<GpuDoc> }) {
  const [busy, setBusy] = useState<Record<string, boolean>>({});
  const [drag, setDrag] = useState<string | null>(null);
  const jobs = data.queue;
  const act = jobs.filter((j) => j.state !== 'queued');
  const wait = jobs.filter((j) => j.state === 'queued');
  // Les réglages de la file attendent l'enregistrement (en haut).
  const reserve = d.view?.reserve ?? data.reserve;
  const perCard = d.view?.perCard ?? data.perCard;
  const order = async (id: string, action: string, to?: number) => {
    setBusy((b) => ({ ...b, [id]: true }));
    try {
      await api('POST', `/api/hardware/gpus/queue/${encodeURIComponent(id)}`, { action, to });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy((b) => {
        const n = { ...b };
        delete n[id];
        return n;
      });
    }
  };
  const num = (v: number) => v.toLocaleString(locale(), { maximumFractionDigits: 1 });
  const row = (j: Job, i?: number) => {
    const Icon = appIcon(j.appIcon ?? '');
    const [cls, label] = STATE[j.state];
    const what = j.task || [t(WORK[j.work]), j.codec ? codec(j.codec) : null, j.format].filter(Boolean).join(' · ');
    const card = j.card ?? (j.state === 'queued' ? t('Auto') : t('Processor'));
    const waiting = j.state === 'queued';
    return (
      <tr
        key={j.id}
        draggable={waiting}
        className={drag === j.id ? 'drag' : undefined}
        onDragStart={(e) => {
          e.dataTransfer.effectAllowed = 'move';
          setDrag(j.id);
        }}
        onDragEnd={() => setDrag(null)}
        onDragOver={(e) => waiting && drag && e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          if (drag && drag !== j.id && i !== undefined) void order(drag, 'move', i - 1);
          setDrag(null);
        }}
      >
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
                {[
                  j.progress != null ? `${Math.round(j.progress)} %` : '—',
                  j.state === 'running' && j.speed != null ? `×${num(j.speed)}` : '—',
                  j.state === 'running' && j.eta != null ? clock(j.eta) : '—',
                ].join(' · ')}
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
              <button type="button" className="st-icon-btn ghost" title={t('Move up')} aria-label={t('Move up')} disabled={busy[j.id] || i === 1} onClick={() => void order(j.id, 'up')}>
                <ArrowUp size={14} />
              </button>
            ) : (
              <button
                type="button"
                className="st-icon-btn ghost"
                title={t(j.held ? 'Resume' : 'Pause')}
                aria-label={t(j.held ? 'Resume' : 'Pause')}
                disabled={busy[j.id]}
                onClick={() => void order(j.id, j.held ? 'resume' : 'pause')}
              >
                {j.held ? <Play size={14} /> : <Pause size={14} />}
              </button>
            )}
            <button type="button" className="st-icon-btn ghost" title={t('Cancel')} aria-label={t('Cancel')} disabled={busy[j.id]} onClick={() => void order(j.id, 'cancel')}>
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
        <label className={d.changed('reserve') ? 'core-dirty' : undefined}>
          {t('Real-time reserve')}
          <input
            type="range"
            min={0}
            max={80}
            step={5}
            value={reserve}
            onChange={(e) => {
              d.set({ reserve: Number(e.target.value) });
            }}
          />
          <b>{reserve} %</b>
          {d.mark('reserve').changed && <Was {...d.mark('reserve', (v) => `${v} %`).changed!} />}
        </label>
        <label className={d.changed('perCard') ? 'core-dirty' : undefined}>
          {t('At once per card')}
          <input
            className="st-input"
            type="number"
            min={1}
            max={8}
            value={perCard}
            onChange={(e) => {
              const v = Math.round(Number(e.target.value));
              if (!(v >= 1 && v <= 8)) return;
              d.set({ perCard: v });
            }}
          />
          {d.mark('perCard').changed && <Was {...d.mark('perCard').changed!} />}
        </label>
      </div>
      <div className="core-gpq">
        <Table className="core-gpu-t core-gpq-t">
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
        </Table>
      </div>
    </>
  );
}

export function GpuPage() {
  // Relue toutes les 3 s (la charge ; chaque seconde pendant une installation), et dès qu'un
  // réglage du matériel change ailleurs.
  const [fast, setFast] = useState(false);
  const res = useResource<GpusData>('/api/hardware/gpus', 'hardware', { ms: fast ? 1000 : 3000 });
  const data = res.data;
  // La répartition, les rôles et la file : leurs changements attendent l'enregistrement (en haut).
  const server = useMemo(() => (data ? (gpuDoc(data as never) as GpuDoc) : null), [data]);
  const d = usePending<GpuDoc>('gpu', '', server);
  const gpus = data?.gpus ?? null;
  const [tab, setTab] = useRememberedTab<'cards' | 'queue'>('gpu', 'cards', ['cards', 'queue']);
  const jobs = data?.queue ?? [];
  const accel = data?.accel;
  const installing = !!accel?.job.running || !!accel?.tensorrt?.job.running;
  if (installing !== fast) setFast(installing);
  const mode = d.view?.mode ?? data?.mode ?? 'balance';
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
                  className={d.changed('mode') ? 'core-dirty' : undefined}
                  value={mode}
                  options={[
                    { value: 'balance', label: t('Balanced') },
                    { value: 'first', label: t('First card') },
                  ]}
                  onChange={(m) => d.set({ mode: m })}
                />
                {d.mark('mode').changed && <Was {...d.mark('mode', (v) => (v === 'first' ? t('First card') : t('Balanced'))).changed!} />}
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
      {tab === 'cards' && accel?.available && (accel.installed || accel.tensorrt?.installed || installing || gpus?.some((g) => g.vendor === 'nvidia')) && <AccelCard a={accel} reload={res.reload} />}
      {tab === 'cards' &&
        gpus?.map((g) => (
          <GpuCard
            key={g.pci}
            g={g}
            role={(d.view?.roles[g.pci] as Role | undefined) ?? g.role}
            changed={d.mark(['roles', g.pci], roleText).changed}
            jobs={jobs.filter((j) => j.state === 'running' && j.gpu === g.pci).length}
            onRole={(r) => d.edit((x) => (x.roles[g.pci] = r))}
          />
        ))}
      {tab === 'queue' && data && <Queue data={data} reload={res.reload} d={d} />}
      {gpus && gpus.length > 0 && (
        <nav className="st-ltabs bottom bar" aria-label="GPU">
          {(
            [
              ['cards', t('Cards'), gpus.length],
              ['queue', t('Queue'), jobs.length],
            ] as const
          ).map(([id, label, n]) => {
            // Les changements en attente de l'onglet : la file (réserve, simultanés), les cartes (le reste).
            const pend = d.edits.filter((e) => (e.path[0] === 'reserve' || e.path[0] === 'perCard') === (id === 'queue')).length;
            return (
              <button key={id} type="button" className={tab === id ? 'on' : undefined} aria-pressed={tab === id} onClick={() => setTab(id)}>
                {label}
                <small>{n}</small>
                {!!pend && <span className="st-pending">{pend}</span>}
              </button>
            );
          })}
        </nav>
      )}
    </>
  );
}
