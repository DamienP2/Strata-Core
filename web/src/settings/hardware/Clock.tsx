// Système › Synchro : le timecode maison en direct, le bilan (l'heure suit-elle le PTP, le timecode
// des entrées est-il celui de la maison), NTP, la recherche des grandmasters, les fichiers que le Core
// écrit pour le système, le PTP (suivi, état, réglages : PtpTiles) et la cadence maison. Le rôle PTP
// d'une carte réseau est dans Système › Réseau, les REF des cartes SDI dans Système › Cartes vidéo.
import { useEffect, useRef, useState } from 'react';
import { Activity, CheckCircle2, Clock, FileCode2, Info, ListChecks, Network, Radar, RefreshCw, Settings2, Timer, TriangleAlert, XCircle } from 'lucide-react';
import { Badge, Banner, Dropdown, Field, NumberField, Segmented, Switch, formatDateTime, formatTime, t, tc, tn, toast, Table, formatNumber } from '@strata/ui';
import { PageHero } from '../PageHero';
import { api } from '../../api';
import { friendly, pollError } from '../../errors';
import { useMounted, usePoll, useRepeat } from '../../poll';
import { useRememberedTab } from '../../remember';
import { useHardware } from './common';
import type { Path } from '../../edits';
import { PTP_KVM, editHw, useHw, useHwMark, type ApplyStep, type PtpSettings, type TcRate } from './store';
import { Bento, Tile } from '../Bento';
import { KpiTile, Kv, State } from './bits';

export interface Check {
  code: string;
  level: 'ok' | 'info' | 'warn' | 'bad';
  params: Record<string, string | number | boolean | null>;
}

interface ClockStatus {
  ntp: { tool?: string | null; synced?: boolean | null; enabled?: boolean | null; source?: string | null; offsetMs?: number | null; ntpGapMs?: number | null };
  ptp: { running: boolean; message?: string | null; domain: number; portState?: string | null; grandmaster?: string | null; offsetNs?: number | null; jitterNs?: number | null; pathDelayNs?: number | null; locked: boolean; setsClock: boolean; by?: 'ptp4l' | 'mtl' | 'kvm' | null };
  checkedAt: number;
  house: { unixMs: number; utcOffset: number; internal: boolean; rates: HouseTc[] };
  timezone: string;
  checks: Check[];
  files: { chrony: string; ptp4l?: string | null; ptp4lUnit?: string | null; phc2sys?: string | null; ptpInterface?: string | null; phc?: string | null };
  /** La version de linuxptp installée. */
  linuxptp?: string | null;
}

// ---------- Le timecode maison, en direct ----------

/** L'image `frame` de la journée en timecode (drop frame : 29,97 seulement). */
function tcOf(frame: number, nominal: number, df: boolean): string {
  const drop = df && nominal === 30;
  const day = drop ? 2589408 : 86400 * nominal;
  let f = ((frame % day) + day) % day;
  if (drop) {
    const d = Math.floor(f / 17982);
    const m = f % 17982;
    f += 18 * d + (m > 2 ? 2 * Math.floor((m - 2) / 1798) : 0);
  }
  const p = (n: number) => String(n).padStart(2, '0');
  return `${p(Math.floor(f / (3600 * nominal)))}:${p(Math.floor(f / (60 * nominal)) % 60)}:${p(Math.floor(f / nominal) % 60)}${drop ? ';' : ':'}${p(f % nominal)}`;
}

/** Le timecode maison compté à une cadence (25, 29,97). */
interface HouseTc {
  rate: string;
  timecode: string;
  frame: number;
  fps: number;
  nominal: number;
  dropFrame: boolean;
}

/** Le timecode maison qui avance de lui-même entre deux lectures du serveur. */
function LiveTc({ house, className = 'core-clock-tc' }: { house: HouseTc; className?: string }) {
  const el = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const at = performance.now();
    let id = 0;
    const tick = () => {
      const n = Math.floor(((performance.now() - at) / 1000) * house.fps);
      if (el.current) el.current.textContent = tcOf(house.frame + n, house.nominal, house.dropFrame);
      id = requestAnimationFrame(tick);
    };
    tick();
    return () => cancelAnimationFrame(id);
  }, [house]);
  return <span ref={el} className={className} />;
}

const RATES: { value: TcRate; label: string }[] = [
  { value: '25', label: '25 (50 Hz)' },
  { value: '29.97', label: '29,97 (59,94 Hz)' },
  { value: '30', label: '30 (60 Hz)' },
  { value: '24', label: '24' },
  { value: '23.98', label: '23,98' },
];

/** Une demi-image à la cadence maison, en ns : au-delà, un grandmaster mesuré dérive. */
export function halfFrameNs(rate: TcRate | undefined): number {
  const fps = rate === '29.97' ? 30000 / 1001 : rate === '23.98' ? 24000 / 1001 : Number(rate ?? '25') || 25;
  return 0.5e9 / fps;
}

function utcText(sec: number) {
  if (sec === 0) return 'UTC';
  const a = Math.abs(sec);
  const h = Math.floor(a / 3600);
  const m = Math.floor((a % 3600) / 60);
  return `UTC${sec > 0 ? '+' : '−'}${h}${m ? `:${String(m).padStart(2, '0')}` : ''}`;
}

// ---------- Le bilan ----------

const CHECK_TEXT: Record<string, string> = {
  timeFromPtp: 'The server time follows PTP (grandmaster {grandmaster})',
  ptpNotFollowed: 'PTP is locked, but the server time does not follow it yet: apply the settings',
  ptpRejected: 'PTP is locked, but its time differs from the NTP servers by {offset}: the server follows NTP ({server}), and the ST 2110 streams are not timed on the grandmaster',
  refMismatch: '{card}: the REF ({format}) cannot lock SDI {output} in {outputFormat} (another frame rate family)',
  ptpFallbackNtp: 'PTP is not locked: the server time comes from NTP ({server}) meanwhile',
  ptpHoldover: 'PTP is lost: the server time runs on by itself (NTP never sets it while the source is PTP); if PTP stays away, set the source to NTP',
  ntpSystemServers: "Ubuntu's NTP servers can still set the time while PTP does not answer (at start, PTP lost): run the installer again (update) so that only PTP sets it",
  noTime: 'The server time is not synchronised',
  timeFromNtp: 'The server time follows NTP ({server})',
  ptpNoInterface: 'No network card has the PTP role (Flows › 2110 › Settings)',
  ptpMeasured: 'PTP measured against the server time: the grandmaster {grandmaster} is {offset} away (less than half a frame, {halfFrame})',
  ptpDrift: 'The grandmaster {grandmaster} is {offset} away from the NTP time, more than half a frame ({halfFrame}): set its time again',
  ptpNoPhc: '{interface} has no hardware clock: PTP is timestamped by the system and keeps the server time to within tens of µs',
  ptpKvmMissing: 'ptp_kvm is missing: run the installer again (update), or modprobe ptp_kvm',
  ptpOnVf: '{interface} is a virtual function: PTP comes from the host (System › Network › PTP: Host (ptp_kvm))',
  timeFromHost: 'The server time follows the host (ptp_kvm)',
  twoClockSetters: 'phc2sys and chrony both set the clock: stop phc2sys',
  refLocked: '{card}: REF locked ({format}), outputs genlocked',
  refLockedNoGenlock: '{card}: REF locked ({format}), genlock off',
  refMissing: '{card}: no REF, the outputs are not genlocked',
  refMissingNoGenlock: '{card}: no REF (genlock off)',
  inputTcMatches: '{input}: its timecode is the house one',
  inputTcOff: '{input}: its timecode is {frames} frames off the house one',
  inputNoTc: '{input}: no timecode in the signal',
};

function checkText(c: Check): string {
  const p: Record<string, string> = {};
  for (const [k, v] of Object.entries(c.params)) p[k] = v == null ? '—' : String(v);
  if (c.code === 'inputTcOff') p.frames = `${Number(c.params.frames) > 0 ? '+' : ''}${c.params.frames}`;
  if (c.code === 'ptpRejected') {
    const ms = Math.abs(Number(c.params.offsetMs));
    p.offset = !Number.isFinite(ms) ? '—' : ms >= 1000 ? `${formatNumber(ms / 1000, 1)} s` : `${formatNumber(ms, ms < 10 ? 2 : 0)} ms`;
  }
  if (c.code === 'ptpMeasured' || c.code === 'ptpDrift') {
    p.offset = fmtNs(Number(c.params.offsetMs) * 1e6, true);
    p.halfFrame = `±${fmtNs(Number(c.params.halfFrameMs) * 1e6)}`;
  }
  if (c.code === 'ptpFallbackNtp' && !c.params.running) return t('ptp4l does not run: the server time comes from NTP ({server})', p);
  return t(CHECK_TEXT[c.code] ?? c.code, p);
}

const LEVEL_ICON = { ok: CheckCircle2, info: Info, warn: TriangleAlert, bad: XCircle };

export function CheckList({ checks }: { checks: Check[] }) {
  return (
    <div className="core-checks">
      {checks.map((c, i) => {
        const Icon = LEVEL_ICON[c.level];
        return (
          <div key={i} className={`core-check ${c.level}`}>
            <Icon size={15} />
            <span>{checkText(c)}</span>
          </div>
        );
      })}
    </div>
  );
}

function Checks({ checks, span = 4 }: { checks: Check[]; span?: number }) {
  const worst = checks.some((c) => c.level === 'bad') ? 'bad' : checks.some((c) => c.level === 'warn') ? 'warn' : 'ok';
  return (
    <Tile icon={<ListChecks size={15} />} title={t('Check-up')} span={span} right={<State tone={worst}>{worst === 'ok' ? t('All good') : worst === 'warn' ? t('To look at') : t('To fix')}</State>}>
      <CheckList checks={checks} />
    </Tile>
  );
}

// ---------- Les fichiers du système ----------

const STEP_TEXT: Record<ApplyStep['what'], string> = {
  chrony: 'chrony settings written',
  ptp4l: 'ptp4l settings written',
  unit: 'strata-ptp4l service written',
  phc2sys: 'phc2sys settings written',
  restartChrony: 'chrony restarted',
  startPtp4l: 'ptp4l started',
  stopPtp4l: 'ptp4l stopped',
};

function SystemFiles({ files }: { files: ClockStatus['files'] }) {
  const [busy, setBusy] = useState(false);
  const [steps, setSteps] = useState<ApplyStep[] | null>(null);
  const apply = async () => {
    setBusy(true);
    try {
      const r = await api<{ steps: ApplyStep[] }>('POST', '/api/hardware/clock/apply');
      setSteps(r.steps);
      toast(r.steps.every((s) => s.ok) ? t('The server time is set up') : t('The server time could not be set up completely'), r.steps.every((s) => s.ok) ? 'info' : 'error');
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  // Du détail technique (ce que le Core écrit pour chrony et ptp4l) : replié.
  return (
    <details className="st-card core-fold" open={steps?.some((x) => !x.ok) || undefined}>
      <summary>
        <FileCode2 size={15} /> <b>{t('System files')}</b> <span className="st-muted">chrony · ptp4l</span>
      </summary>
      <div className="core-fold-body">
      <div>
        <button type="button" className="st-btn small" disabled={busy} onClick={() => void apply()}>
          <RefreshCw size={13} /> {t('Apply again')}
        </button>
      </div>
      {steps && (
        <div className="core-checks">
          {steps.map((s, i) => {
            const Icon = s.ok ? CheckCircle2 : XCircle;
            return (
              <div key={i} className={`core-check ${s.ok ? 'ok' : 'bad'}`}>
                <Icon size={15} />
                <span>{s.ok ? t(STEP_TEXT[s.what]) : `${t(STEP_TEXT[s.what])} : ${friendly(s.message ?? '')}`}</span>
              </div>
            );
          })}
        </div>
      )}
      <details className="core-files">
        <summary>/etc/chrony/conf.d/strata.conf</summary>
        <pre>{files.chrony}</pre>
      </details>
      {files.ptp4l && (
        <details className="core-files">
          <summary>/etc/strata/ptp4l.conf</summary>
          <pre>{files.ptp4l}</pre>
        </details>
      )}
      {files.ptp4lUnit && (
        <details className="core-files">
          <summary>/etc/systemd/system/strata-ptp4l.service</summary>
          <pre>{files.ptp4lUnit}</pre>
        </details>
      )}
      {files.phc2sys && (
        <details className="core-files">
          <summary>/etc/strata/phc2sys.env</summary>
          <pre>{files.phc2sys}</pre>
        </details>
      )}
      </div>
    </details>
  );
}

// ---------- Le PTP ----------

/** Un temps en ns, à la bonne unité. */
export function fmtNs(ns: number | null | undefined, signed = false): string {
  if (ns == null || !Number.isFinite(ns)) return '—';
  const a = Math.abs(ns);
  const s = signed && ns > 0 ? '+' : ns < 0 ? '−' : '';
  if (a < 1000) return `${s}${Math.round(a)} ns`;
  if (a < 1e6) return `${s}${formatNumber(a / 1000, a < 1e4 ? 2 : 1)} µs`;
  return `${s}${formatNumber(a / 1e6, a < 1e7 ? 2 : 1)} ms`;
}

/** Le haut d'une échelle : 1, 2 ou 5 × 10ⁿ. */
function nice(v: number): number {
  const p = 10 ** Math.floor(Math.log10(v));
  return ([1, 2, 5, 10].find((m) => m * p >= v) ?? 10) * p;
}

interface PtpSample {
  t: number;
  offsetNs?: number | null;
  pathDelayNs?: number | null;
  state?: string | null;
}

/** Les repères du décalage : où l'on est très bien, dans la norme, et la limite du calage. */
const GUIDES = [
  { ns: 100, label: '±100 ns', kind: 'fine' },
  { ns: 1000, label: '±1 µs · ST 2110', kind: 'norm' },
  { ns: 10000, label: '±10 µs', kind: 'limit' },
] as const;

const H = 190;

/** La largeur réelle d'un élément (le graphique se dessine à sa taille : le texte n'est pas étiré). */
function useWidth<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(640);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(Math.max(240, Math.round(el.clientWidth))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}
const PAD = { l: 58, r: 10, t: 10, b: 20 };

/** Le décalage au maître, centré sur zéro, avec ses repères ; le délai du chemin en dessous. */
function PtpChart({ samples, halfFrame }: { samples: PtpSample[]; halfFrame?: number }) {
  const [wrap, W] = useWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const box = useRef<SVGSVGElement>(null);
  const n = samples.length;
  const offs = samples.map((s) => s.offsetNs ?? null);
  // Mesuré seulement : l'échelle montre toujours la demi-image.
  const worst = Math.max(halfFrame ? halfFrame * 1.3 : 150, ...offs.filter((v): v is number => v != null).map(Math.abs));
  const top = nice(worst * 1.15);
  const x = (i: number) => PAD.l + (n <= 1 ? 0 : (i / (n - 1)) * (W - PAD.l - PAD.r));
  const y = (v: number) => PAD.t + (1 - (Math.max(-top, Math.min(top, v)) + top) / (2 * top)) * (H - PAD.t - PAD.b);
  // Un trait par suite de mesures (un trou quand le PTP ne répond pas).
  let d = '';
  offs.forEach((v, i) => {
    if (v == null) return;
    d += `${i && offs[i - 1] != null ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
  });
  const move = (e: React.PointerEvent) => {
    const r = box.current?.getBoundingClientRect();
    if (!r || n < 2) return;
    const px = ((e.clientX - r.left) / r.width) * W;
    setHover(Math.max(0, Math.min(n - 1, Math.round(((px - PAD.l) / (W - PAD.l - PAD.r)) * (n - 1)))));
  };
  const norm = Math.min(halfFrame ?? 1000, top);
  const guides: { ns: number; label: string; kind: string }[] = halfFrame
    ? [{ ns: halfFrame, label: t('{v} · half a frame', { v: `±${fmtNs(halfFrame)}` }), kind: 'frame' }]
    : GUIDES.map((g) => ({ ...g, label: g.kind === 'limit' ? t('±10 µs · lock limit') : g.label }));
  const span = n > 1 ? Math.round((samples[n - 1].t - samples[0].t) / 60000) : 0;
  return (
    <div className="core-chart core-ptp-chart" ref={wrap}>
      <div className="core-chart-head">
        <span>{halfFrame ? t('Grandmaster against the server time') : t('Offset from the grandmaster')}</span>
        {span > 0 && <span className="st-muted">{t('last {n} min', { n: String(span) })}</span>}
      </div>
      <svg ref={box} viewBox={`0 0 ${W} ${H}`} onPointerMove={move} onPointerLeave={() => setHover(null)} role="img" aria-label={t('Offset from the grandmaster')}>
        <rect x={PAD.l} x2={W - PAD.r} width={W - PAD.l - PAD.r} y={y(norm)} height={y(-norm) - y(norm)} className="core-ptp-zone" />
        {[top, 0, -top].map((v) => (
          <g key={v}>
            <line x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} className={v === 0 ? 'core-ptp-zero' : 'core-chart-grid'} />
            <text x={PAD.l - 6} y={y(v) + 3} textAnchor="end" className="core-chart-tick">
              {v === 0 ? '0' : fmtNs(v, true)}
            </text>
          </g>
        ))}
        {guides.filter((g) => g.ns < top).map((g) =>
          [g.ns, -g.ns].map((v) => (
            <g key={v}>
              <line x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} className={`core-ptp-guide ${g.kind}`} />
              {v > 0 && (
                <text x={W - PAD.r - 4} y={y(v) - 4} textAnchor="end" className="core-ptp-guide-label">
                  {g.label}
                </text>
              )}
            </g>
          )),
        )}
        <path d={d} fill="none" className="core-ptp-line" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
        {hover !== null && <line x1={x(hover)} x2={x(hover)} y1={PAD.t} y2={H - PAD.b} className="core-chart-cross" />}
      </svg>
      {hover !== null && samples[hover] && (
        <div className="core-chart-tip" style={{ left: `${(x(hover) / W) * 100}%` }}>
          <div className="st-muted">{formatTime(samples[hover].t)}</div>
          <div>
            {t('Offset')} <strong>{fmtNs(samples[hover].offsetNs, true)}</strong>
          </div>
          <div>
            {t('Path delay')} <strong>{fmtNs(samples[hover].pathDelayNs)}</strong>
          </div>
          {samples[hover].state && <div className="st-muted">{samples[hover].state}</div>}
        </div>
      )}
      <DelayStrip samples={samples} W={W} />
    </div>
  );
}

/** Le délai du chemin : il doit rester plat (ses variations sont le bruit du réseau). */
function DelayStrip({ samples, W }: { samples: PtpSample[]; W: number }) {
  const vals = samples.map((s) => s.pathDelayNs).filter((v): v is number => v != null);
  if (vals.length < 2) return null;
  const lo = Math.min(...vals);
  const hi = Math.max(...vals);
  const pad = Math.max(20, (hi - lo) * 0.2);
  const [a, b] = [lo - pad, hi + pad];
  const h = 44;
  const n = samples.length;
  const x = (i: number) => PAD.l + (n <= 1 ? 0 : (i / (n - 1)) * (W - PAD.l - PAD.r));
  const y = (v: number) => 4 + (1 - (v - a) / (b - a)) * (h - 8);
  let d = '';
  samples.forEach((s, i) => {
    if (s.pathDelayNs == null) return;
    d += `${i && samples[i - 1].pathDelayNs != null ? 'L' : 'M'}${x(i).toFixed(1)},${y(s.pathDelayNs).toFixed(1)}`;
  });
  return (
    <div className="core-ptp-delay">
      <span className="core-chart-head">
        <span>{t('Path delay')}</span>
        <span className="st-muted">
          {fmtNs(lo)} – {fmtNs(hi)} · {t('variation {v}', { v: fmtNs(hi - lo) })}
        </span>
      </span>
      <svg viewBox={`0 0 ${W} ${h}`} aria-hidden="true">
        <path d={d} fill="none" className="core-ptp-delay-line" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
      </svg>
    </div>
  );
}

/** Les intervalles PTP proposés (log2 de secondes). */
const intervals = () =>
  [-7, -6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4].map((v) => ({
    value: String(v),
    label: v >= 0 ? `${2 ** v} s` : `1/${2 ** -v} s`,
    sub: v >= 0 ? (v === 0 ? t('one a second') : t('one every {n} s', { n: String(2 ** v) })) : t('{n} a second', { n: String(2 ** -v) }),
  }));
const intervalText = (v: number | null | undefined) => (v == null ? '—' : v >= 0 ? `${2 ** v} s` : `1/${2 ** -v} s`);

/** Les profils : des réglages tout faits, comme ceux des grandmasters. */
const PROFILES: { id: string; label: string; v: Omit<PtpSettings, 'taiOffset' | 'timestamping' | 'minorVersion'> }[] = [
  { id: 'st2059', label: 'SMPTE ST 2059-2', v: { domain: 127, transport: 'udpv4', delay: 'e2e', logAnnounce: -2, logSync: -3, logDelayReq: -3, announceTimeout: 3 } },
  { id: 'aes67', label: 'AES67', v: { domain: 0, transport: 'udpv4', delay: 'e2e', logAnnounce: 1, logSync: -3, logDelayReq: 0, announceTimeout: 3 } },
  { id: 'default', label: 'IEEE 1588', v: { domain: 0, transport: 'udpv4', delay: 'e2e', logAnnounce: 1, logSync: 0, logDelayReq: 0, announceTimeout: 3 } },
];

function profileOf(p: PtpSettings): string {
  return PROFILES.find((x) => (Object.keys(x.v) as (keyof typeof x.v)[]).every((k) => x.v[k] === p[k]))?.id ?? 'custom';
}

interface FoundGm {
  domain: number;
  grandmaster: string;
  announcers: { identity: string; address: string }[];
  priority1: number;
  priority2: number;
  clockClass: number;
  clockAccuracy: number;
  stepsRemoved: number;
  timeSource: number;
  utcOffset: number;
  logAnnounce?: number | null;
  logSync?: number | null;
  twoStep?: boolean | null;
  delay?: 'e2e' | 'p2p' | null;
  announces: number;
  syncs: number;
  version: string;
}

interface ScanResult {
  found: FoundGm[];
  messages: number;
  v1Messages: number;
  errors: string[];
  seconds: number;
}

/** L'état du port PTP (ptp4l, MTL), en mots : « Suiveur », « Maître »… */
const portWord = (s?: string | null) => (s ? tc('ptp', s) : null);

/** L'état du PTP, un seul calcul : la tuile du haut, le suivi en direct, le bandeau et le bilan le
 *  lisent ici. Sans carte au rôle PTP, rien d'autre ne compte. */
export type PtpCond = { id: 'unused' | 'noRole' | 'near' | 'far' | 'locked' | 'notLocked' | 'notRunning'; tone?: 'ok' | 'warn' | 'bad'; word: string };
export function ptpCondition(o: { usePtp: boolean; role: string | null | undefined; ptp?: ClockStatus['ptp'] | null; offset: number | null; half: number }): PtpCond {
  const { usePtp, role, ptp, offset, half } = o;
  if (!role) return usePtp ? { id: 'noRole', tone: 'bad', word: t('No PTP card') } : { id: 'unused', word: t('Not used') };
  const measuring = !!ptp?.grandmaster && (ptp.portState === 'SLAVE' || ptp.portState === 'UNCALIBRATED') && offset != null;
  if (!usePtp && measuring) return Math.abs(offset!) <= half ? { id: 'near', tone: 'ok', word: t('Within half a frame') } : { id: 'far', tone: 'bad', word: t('More than half a frame') };
  if (usePtp && ptp?.locked) return { id: 'locked', tone: 'ok', word: t('Locked') };
  if (ptp?.running) return { id: 'notLocked', tone: 'warn', word: portWord(ptp.portState) ?? t('Not locked') };
  return { id: 'notRunning', tone: 'warn', word: t('Not running') };
}

const CLASS_TEXT: Record<number, string> = {
  6: 'locked to a primary source (GPS)',
  7: 'holdover (lost its primary source)',
  13: 'locked to an application source',
  52: 'degraded',
  135: 'holdover (application source)',
  187: 'degraded',
  248: 'default (free running)',
  255: 'slave only',
};
const SOURCE_TEXT: Record<number, string> = { 0x10: 'atomic clock', 0x20: 'GPS', 0x30: 'radio', 0x40: 'PTP', 0x50: 'NTP', 0x60: 'set by hand', 0x90: 'other', 0xa0: 'internal oscillator' };

/** Les horloges PTP vues sur le réseau, et de quoi régler ptp4l comme elles. */
function PtpScan({ settings, iface, span = 4 }: { settings: PtpSettings; iface: string; span?: number }) {
  const [busy, setBusy] = useState(false);
  const [res, setRes] = useState<ScanResult | null>(null);
  const look = async () => {
    setBusy(true);
    try {
      setRes(await api<ScanResult>('GET', '/api/hardware/ptp/scan'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  const use = (g: FoundGm) =>
    editHw((x) => {
      x.ptp.domain = g.domain;
      if (g.logAnnounce != null) x.ptp.logAnnounce = g.logAnnounce;
      if (g.logSync != null) x.ptp.logSync = g.logSync;
      if (g.delay) x.ptp.delay = g.delay;
      x.ptp.minorVersion = g.version === '2.1' ? 1 : 0;
      x.ptp.transport = 'udpv4';
    });
  return (
    <Tile
      icon={<Radar size={15} />}
      title={t('PTP clocks on the network')}
      span={span}
      right={
        <button type="button" className="st-btn small" disabled={busy} onClick={() => void look()} title={iface || undefined}>
          <Radar size={13} /> {busy ? t('Listening… (5 s)') : t('Look on the network')}
        </button>
      }
    >
      {res ? (
        <>
          {res.errors.length > 0 && <p className="core-note bad">{res.errors.join(' · ')}</p>}
          {res.v1Messages > 0 && (
            <Banner>
              {tn(res.v1Messages, '{n} PTP version 1 message heard (IEEE 1588-2002): an old grandmaster that ptp4l cannot follow (it speaks version 2).', '{n} PTP version 1 messages heard (IEEE 1588-2002): an old grandmaster that ptp4l cannot follow (it speaks version 2).')}
            </Banner>
          )}
          {!busy && res.found.length === 0 && (
            <div className="core-note">
              <p>{tn(res.messages, 'No PTP announce heard in {s} s ({n} PTP message seen).', 'No PTP announce heard in {s} s ({n} PTP messages seen).', { s: String(res.seconds) })}</p>
              <ul className="st-muted core-ptp-hints">
                <li>{t('The PTP role is on the network card that is cabled to the PTP network (Flows › 2110 › Settings)?')}</li>
                <li>{t('The switch lets the multicast 224.0.1.129 through (IGMP snooping, VLAN)?')}</li>
                <li>{t('A grandmaster in Ethernet (L2) transport is not heard by this search: set the transport by hand.')}</li>
              </ul>
            </div>
          )}
          {res.found.length > 0 && (
            <Table className="core-ctbl core-ptp-found">
              <thead>
                <tr>
                  <th>{t('Domain')}</th>
                  <th>{t('Version')}</th>
                  <th>{t('Grandmaster')}</th>
                  <th>{t('Quality')}</th>
                  <th>{t('Announce')}</th>
                  <th>{t('Sync')}</th>
                  <th>{t('Delay')}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {res.found.map((g) => {
                  const gv = g.version === '2.1' ? 1 : 0;
                  const same = g.domain === settings.domain && gv === settings.minorVersion && (g.logAnnounce == null || g.logAnnounce === settings.logAnnounce) && (!g.delay || g.delay === settings.delay);
                  return (
                    <tr key={`${g.domain}-${g.grandmaster}`}>
                      <td className="st-mono">
                        {g.domain} {g.domain !== settings.domain && <Badge tone="warn">{t('not ours')}</Badge>}
                      </td>
                      <td className="st-mono">
                        {g.version || '2.0'} {gv !== settings.minorVersion && <Badge tone="warn">{t('differs')}</Badge>}
                      </td>
                      <td>
                        <span className="st-mono">{g.grandmaster}</span>{' '}
                        <span className="st-muted core-ctbl-sub">
                          {g.announcers.map((a) => a.address).join(', ')}
                          {g.stepsRemoved > 0 && ` · ${tn(g.stepsRemoved, '{n} switch away', '{n} switches away')}`}
                        </span>
                      </td>
                      <td>
                        <span>
                          P1 {g.priority1} · P2 {g.priority2} · {t('class')} {g.clockClass}
                        </span>{' '}
                        <span className="st-muted core-ctbl-sub">
                          {t(CLASS_TEXT[g.clockClass] ?? 'class {c}', { c: String(g.clockClass) })}
                          {SOURCE_TEXT[g.timeSource] && ` · ${t(SOURCE_TEXT[g.timeSource])}`}
                        </span>
                      </td>
                      <td className="st-mono">
                        {intervalText(g.logAnnounce)} {g.logAnnounce != null && g.logAnnounce !== settings.logAnnounce && <Badge tone="warn">{t('differs')}</Badge>}
                      </td>
                      <td className="st-mono">
                        {intervalText(g.logSync)}
                        {g.twoStep != null && <span className="st-muted"> · {g.twoStep ? t('two-step') : t('one-step')}</span>}
                      </td>
                      <td className="st-mono">{g.delay ? g.delay.toUpperCase() : '—'}</td>
                      <td className="r">
                        {same ? (
                          <span className="st-badge">{t('Our settings')}</span>
                        ) : (
                          <button type="button" className="st-btn small" onClick={() => use(g)}>
                            {t('Use these settings')}
                          </button>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </Table>
          )}
        </>
      ) : undefined}
    </Tile>
  );
}

/** Les réglages de ptp4l. */
function PtpForm({ p, phc, linuxptp }: { p: PtpSettings; phc: boolean; linuxptp?: string | null }) {
  const v4 = !linuxptp || Number(linuxptp.split('.')[0]) >= 4;
  const profile = profileOf(p);
  const set = (f: (x: PtpSettings) => void) => editHw((x) => void f(x.ptp));
  const mk = useHwMark();
  const ch = (k: keyof PtpSettings, opts?: { value: string; label: React.ReactNode }[]) => mk(['ptp', k], opts && ((v) => String(opts.find((o) => o.value === String(v))?.label ?? v)));
  const steps = intervals();
  const interval = (label: React.ReactNode, v: number, put: (x: PtpSettings, v: number) => void, k: keyof PtpSettings) => (
    <Field label={label} changed={ch(k, steps)}>
      <Dropdown value={String(v)} options={steps} onChange={(s) => set((x) => put(x, Number(s)))} />
    </Field>
  );
  return (
    <div className="core-clock-form">
      <Field label={t('Profile')} group>
        <Segmented<string>
          className="core-seg-full"
          value={profile}
          options={[...PROFILES.map((x) => ({ value: x.id, label: x.label })), { value: 'custom', label: t('Custom') }]}
          onChange={(v) => {
            const pr = PROFILES.find((x) => x.id === v);
            if (pr) set((x) => Object.assign(x, pr.v));
          }}
        />
      </Field>
      <div className="core-clock-grid">
        <Field label={t('Domain')} group changed={ch('domain')}>
          <NumberField value={p.domain} min={0} max={127} onChange={(v) => set((x) => void (x.domain = Math.round(v)))} />
        </Field>
        <Field label={t('PTP version')} group changed={ch('minorVersion')}>
          <Segmented<string>
            className="core-seg-full"
            value={String(p.minorVersion ?? 0)}
            options={[
              { value: '0', label: '2.0 (1588-2008)' },
              { value: '1', label: '2.1 (1588-2019)', disabled: !v4 },
            ]}
            onChange={(v) => set((x) => void (x.minorVersion = Number(v)))}
          />
        </Field>
        <Field label={t('Transport')} group changed={ch('transport', [{ value: 'udpv4', label: 'UDP / IPv4' }, { value: 'l2', label: 'Ethernet (L2)' }])}>
          <Segmented<'udpv4' | 'l2'>
            className="core-seg-full"
            value={p.transport}
            options={[
              { value: 'udpv4', label: 'UDP / IPv4' },
              { value: 'l2', label: 'Ethernet (L2)' },
            ]}
            onChange={(v) => set((x) => void (x.transport = v))}
          />
        </Field>
        <Field label={t('Delay measurement')} group changed={ch('delay', [{ value: 'e2e', label: t('End to end (E2E)') }, { value: 'p2p', label: t('Peer to peer (P2P)') }])}>
          <Segmented<'e2e' | 'p2p'>
            className="core-seg-full"
            value={p.delay}
            options={[
              { value: 'e2e', label: t('End to end (E2E)') },
              { value: 'p2p', label: t('Peer to peer (P2P)') },
            ]}
            onChange={(v) => set((x) => void (x.delay = v))}
          />
        </Field>
        <Field label={t('Timestamping')} group changed={ch('timestamping', [{ value: 'auto', label: t('Auto') }, { value: 'hardware', label: t('Network card') }, { value: 'software', label: t('System') }])}>
          <Segmented<PtpSettings['timestamping']>
            className="core-seg-full"
            value={p.timestamping}
            options={[
              { value: 'auto', label: phc ? t('Auto (card)') : t('Auto (system)') },
              { value: 'hardware', label: t('Network card') },
              { value: 'software', label: t('System') },
            ]}
            onChange={(v) => set((x) => void (x.timestamping = v))}
          />
        </Field>
        {interval(t('Announce interval'), p.logAnnounce, (x, v) => (x.logAnnounce = v), 'logAnnounce')}
        <Field label={t('Missed announces')} group changed={ch('announceTimeout')}>
          <NumberField value={p.announceTimeout} min={2} max={10} onChange={(v) => set((x) => void (x.announceTimeout = Math.round(v)))} />
        </Field>
        {interval(t('Sync interval'), p.logSync, (x, v) => (x.logSync = v), 'logSync')}
        {interval(t('Delay request interval'), p.logDelayReq, (x, v) => (x.logDelayReq = v), 'logDelayReq')}
        <Field label="TAI − UTC (s)" group changed={ch('taiOffset')}>
          <NumberField value={p.taiOffset} min={0} max={100} onChange={(v) => set((x) => void (x.taiOffset = Math.round(v)))} />
        </Field>
      </div>
    </div>
  );
}

// ---------- Le PTP : suivi, état, réglages ----------

/** Le PTP tenu par MTL (DPDK, le port PTP est un port média), d'après les réglages enregistrés. */
function ptpByMtl(n: { mediaIo?: string | null; media1: string; media2: string; ptp: string }): boolean {
  return n.mediaIo === 'dpdk' && !!n.ptp && (n.ptp === n.media1 || n.ptp === n.media2);
}

/** Le suivi en direct, l'état et les réglages du PTP (Flux › 2110 › Réglages ; dans la Synchro
 *  quand le 2110 est coupé). `st` : l'état lu par la page (sinon, lu ici). */
export function PtpTiles({ st: given }: { st?: ClockStatus | null }) {
  const hw = useHardware();
  const polled = usePoll<ClockStatus>(given === undefined ? '/api/hardware/clock' : null, 2000);
  const st = given === undefined ? polled : given;
  const hist = usePoll<{ samples: PtpSample[] }>('/api/hardware/ptp/history', 1000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const ptp = st?.ptp;
  const ntp = st?.ntp;
  const c = draft.clock;
  const samples = hist?.samples ?? [];
  const last = samples.length ? samples[samples.length - 1] : null;
  const offset = last?.offsetNs ?? ptp?.offsetNs ?? null;
  const ptpNic = snap.nics.find((n) => n.name === draft.network.ptp);
  const usePtp = c.source === 'ptp';
  const measured = !usePtp && !!draft.network.ptp;
  const half = halfFrameNs(c.house.rate);
  const kvm = draft.network.ptp === PTP_KVM;
  const mtl = !kvm && (ptp?.by === 'mtl' || ptpByMtl(snap.config.network));
  const cond = ptpCondition({ usePtp, role: draft.network.ptp, ptp, offset, half });
  const follow = cond.id === 'unused' ? null : <State tone={cond.tone}>{cond.word}</State>;
  const iface = !draft.network.ptp
    ? null
    : kvm
      ? (snap.ptpKvm ?? t('ptp_kvm missing'))
      : mtl
        ? `${draft.network.ptp} · DPDK`
        : `${draft.network.ptp}${ptpNic?.phc ? ` · /dev/${ptpNic.phc}` : ` · ${t('no hardware clock')}`}`;
  const by = !st ? null : kvm ? t('Host (ptp_kvm)') : mtl ? 'MTL (DPDK)' : `${t('ptp4l (kernel)')} · ${st.linuxptp ?? t('not installed')}`;
  return (
    <>
      <Tile icon={<Activity size={15} />} title={t('Live follow-up')} span={4} right={follow}>
        {samples.some((s) => s.offsetNs != null) ? (
          <PtpChart samples={samples} halfFrame={measured ? half : undefined} />
        ) : (
          <p className="st-muted core-note">
            {!draft.network.ptp
              ? t('The graph starts once PTP is set up.')
              : kvm
                ? t('chrony does not follow the host yet.')
                : mtl
                ? ptp?.message
                  ? friendly(ptp.message)
                  : t('MTL follows no grandmaster yet.')
                : ptp?.running
                  ? t('ptp4l runs but follows no master yet ({state}): look for the grandmaster on the network below, and check its domain and intervals.', { state: portWord(ptp.portState) ?? '—' })
                  : t('ptp4l does not answer (is linuxptp installed and running?)')}
          </p>
        )}
      </Tile>
      <Tile icon={<Network size={15} />} title={t('State')} span={2}>
        <div className="core-lines">
          <Kv label={t('Interface')}>{iface}</Kv>
          <Kv label="PTP">{by}</Kv>
          <Kv label={t('PTP version')}>{draft.ptp.minorVersion === 1 ? '2.1 (IEEE 1588-2019)' : '2.0 (IEEE 1588-2008)'}</Kv>
          <Kv label={t('Port state')}>{portWord(ptp?.portState)}</Kv>
          <Kv label={t('Grandmaster')}>{ptp?.grandmaster}</Kv>
          <Kv label={t('Offset')}>{fmtNs(offset, true)}</Kv>
          <Kv label={t('Jitter')}>{ptp?.jitterNs != null ? `± ${fmtNs(ptp.jitterNs)}` : null}</Kv>
          <Kv label={t('Path delay')}>{fmtNs(ptp?.pathDelayNs)}</Kv>
          <Kv label={t('Sets the server time')}>
            {ntp?.source === 'PTP' ? (kvm ? t('yes (chrony follows the host)') : mtl ? t('yes (chrony follows the clock of MTL)') : ptpNic?.phc ? t('yes (chrony follows the card clock)') : t('yes (chrony follows the measures of ptp4l)')) : t('no')}
          </Kv>
        </div>
      </Tile>
      {!kvm && (
        <Tile icon={<Settings2 size={15} />} title={t('PTP settings')} span={2}>
          <PtpForm p={draft.ptp} phc={mtl || !!ptpNic?.phc} linuxptp={mtl ? null : st?.linuxptp} />
        </Tile>
      )}
    </>
  );
}

// ---------- La page ----------

type Tab = 'ptp' | 'ntp' | 'timecode';

export function ClockPage() {
  const hw = useHardware();
  const mk = useHwMark();
  const hwEdits = useHw((x) => x.edits);
  /** Les changements en attente d'un onglet (d'après leur chemin). */
  const pend = (f: (p: Path) => boolean) => hwEdits.filter((e) => f(e.path)).length;
  const [st, setSt] = useState<ClockStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useRememberedTab<Tab>('synchro', 'ptp', ['ptp', 'ntp', 'timecode'] as const);
  const mounted = useMounted();
  const read = async (alive: () => boolean = mounted, polled = false) => {
    // « Relire » seul grise son bouton.
    if (!polled) setBusy(true);
    try {
      const r = await api<ClockStatus>('GET', '/api/hardware/clock');
      if (alive()) setSt((cur) => (JSON.stringify(cur) === JSON.stringify(r) ? cur : r));
    } catch (e) {
      if (alive()) {
        if (polled) pollError(e);
        else toast(friendly(e), 'error');
      }
    }
    if (!polled && mounted()) setBusy(false);
  };
  // Relu toutes les 5 s, et dès que les réglages enregistrés changent ; le graphique, chaque seconde.
  const saved = hw ? JSON.stringify(hw[0].config) : '';
  useRepeat(saved, 5000, (alive) => read(alive, true));
  const hist = usePoll<{ samples: PtpSample[] }>(tab === 'ptp' ? '/api/hardware/ptp/history' : null, 1000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const ptp = st?.ptp;
  const ntp = st?.ntp;
  const c = draft.clock;
  const samples = hist?.samples ?? [];
  const last = samples.length ? samples[samples.length - 1] : null;
  const offset = last?.offsetNs ?? ptp?.offsetNs ?? null;
  const ptpNic = snap.nics.find((n) => n.name === draft.network.ptp);
  const usePtp = c.source === 'ptp';
  // L'heure suit le NTP, une carte a le rôle PTP : le grandmaster est mesuré contre elle.
  const measured = !usePtp && !!draft.network.ptp;
  const half = halfFrameNs(c.house.rate);
  const cond = ptpCondition({ usePtp, role: draft.network.ptp, ptp, offset, half });
  const from = ntp?.source === 'PTP' ? t('PTP') : ntp?.synced ? t('NTP') : t('Not synchronised');
  const offTone =
    offset == null ? undefined : measured ? (Math.abs(offset) <= half ? 'ok' : 'bad') : Math.abs(offset) <= 1000 ? 'ok' : Math.abs(offset) <= 10000 ? 'warn' : 'bad';
  const tcChecks = (st?.checks ?? []).filter((x) => x.code.startsWith('input'));
  // Le bilan dit le même état que le reste : sans carte PTP (même pas encore enregistré), ses
  // constats sur un PTP verrouillé ne tiennent plus.
  const mainChecks = (st?.checks ?? []).filter((x) => !x.code.startsWith('ref') && !x.code.startsWith('input') && !(cond.id === 'noRole' && /^ptp|^timeFromPtp/.test(x.code)));
  if (cond.id === 'noRole') mainChecks.unshift({ level: 'bad', code: 'ptpNoInterface', params: {} } as Check);
  const offsetText =
    c.house.offset === 'utc' ? 'UTC' : c.house.offset === 'fixed' ? (st ? utcText(st.house.utcOffset) : '') : st ? t('local time ({zone}, {utc})', { zone: st.timezone, utc: utcText(st.house.utcOffset) }) : '';
  const firstTc = st?.house.rates?.[0] as HouseTc | undefined;
  return (
    <>
      <PageHero
        icon={<Clock size={26} />}
        title={t('Synchro')}
        actions={
          <button type="button" className="st-btn" disabled={busy} onClick={() => void read()}>
            <RefreshCw size={14} /> {t('Read again')}
          </button>
        }
        tabs={[
          { id: 'ptp', label: 'PTP', pending: pend((p) => p[0] === 'ptp') },
          { id: 'ntp', label: t('NTP · server time'), pending: pend((p) => p[0] === 'clock' && p[1] !== 'house') },
          { id: 'timecode', label: t('Timecode'), pending: pend((p) => p[0] === 'clock' && p[1] === 'house') },
        ]}
        value={tab}
        onTab={(v: string) => setTab(v as Tab)}
        tabsLabel={t('Synchro')}
      />

      <div className="core-ckpis">
        <KpiTile label={t('Server time')} value={from} tone={ntp?.source === 'PTP' || ntp?.synced ? 'ok' : 'bad'} detail={ntp?.source && ntp.source !== 'PTP' ? ntp.source : (ntp?.tool ?? undefined)} />
        <KpiTile
          label="PTP"
          value={cond.word}
          tone={cond.tone}
          detail={usePtp || measured ? `${t('Domain')} ${draft.ptp.domain}${ptp?.grandmaster ? ` · ${ptp.grandmaster}` : ''}` : undefined}
        />
        <KpiTile
          label={measured ? t('Grandmaster vs server') : t('PTP offset')}
          value={cond.id !== 'noRole' && (usePtp || measured) ? fmtNs(offset, true) : '—'}
          tone={cond.id !== 'noRole' && (usePtp || measured) ? offTone : undefined}
          detail={measured ? t('alert beyond {v}', { v: `±${fmtNs(half)}` }) : ptp?.jitterNs != null ? `± ${fmtNs(ptp.jitterNs)}` : undefined}
        />
        <KpiTile label={t('House timecode')} mono value={firstTc && 'frame' in firstTc ? <LiveTc house={firstTc} className="" /> : '--:--:--:--'} detail={offsetText} />
      </div>

      {tab === 'ptp' && (cond.id === 'unused' || measured) && (
        <Banner
          tone="info"
          action={
            <button type="button" className="st-btn small" onClick={() => editHw((x) => void (x.clock.source = 'ptp'))}>
              {t('Use PTP')}
            </button>
          }
        >
          {measured ? t('The server time follows NTP: PTP is only measured.') : t('The server time follows NTP only: PTP is not used.')}
        </Banner>
      )}


      <Bento>
        {mainChecks.length > 0 && <Checks span={4} checks={mainChecks} />}

        {tab === 'ptp' && <PtpTiles st={st} />}
        {tab === 'ptp' && <PtpScan span={4} settings={draft.ptp} iface={draft.network.ptp} />}

        {tab === 'ntp' && (
          <Tile icon={<Clock size={15} />} title={t('Server time')} span={2} right={ntp?.synced == null ? null : ntp.synced ? <State tone="ok">{t('Synchronised')}</State> : <State tone="warn">{t('Not synchronised')}</State>}>
            <div className="core-lines">
              <Kv label={t('Follows')}>{ntp?.source === 'PTP' ? (draft.network.ptp === PTP_KVM ? t('Host (ptp_kvm)') : ptpNic?.phc ? t('PTP (network card clock)') : t('PTP (timestamped by the system)')) : ntp?.source}</Kv>
              <Kv label={t('Offset')}>{ntp?.offsetMs != null ? (Math.abs(ntp.offsetMs) < 0.01 ? `${Math.round(ntp.offsetMs * 1e6)} ns` : `${formatNumber(ntp.offsetMs, 3)} ms`) : null}</Kv>
              {ntp?.source === 'PTP' && ntp.ntpGapMs != null && <Kv label={t('Gap with the NTP servers')}>{`${formatNumber(ntp.ntpGapMs, 1)} ms`}</Kv>}
              <Kv label={t('Read with')}>{ntp?.tool}</Kv>
              <Kv label={t('Read at')}>{st ? formatDateTime(st.checkedAt) : null}</Kv>
            </div>
          </Tile>
        )}
        {tab === 'ntp' && (
          <Tile icon={<Settings2 size={15} />} title={t('Settings')} span={2}>
            <div className="core-clock-form">
              <Field label={t('Source')} group changed={mk(['clock', 'source'], (v) => (v === 'ntp' ? t('NTP only') : t('PTP only')))}>
                <Segmented<'ptp' | 'ntp'>
                  className="core-seg-full"
                  value={c.source}
                  options={[
                    { value: 'ptp', label: t('PTP only') },
                    { value: 'ntp', label: t('NTP only') },
                  ]}
                  onChange={(v) => editHw((x) => void (x.clock.source = v))}
                />
              </Field>
              <Field label={t('NTP servers')} changed={mk(['clock', 'ntpServers'])}>
                <textarea rows={4} className="st-mono" value={c.ntpServers.join('\n')} placeholder="10.0.0.1" onChange={(e) => editHw((x) => void (x.clock.ntpServers = e.target.value.split('\n')))} />
              </Field>
            </div>
          </Tile>
        )}

        {tab === 'timecode' && (
          <Tile icon={<Timer size={15} />} title={t('House timecode')} span={2}>
            <div className="core-clock">
              <div className="core-clock-rates">
                {(st?.house.rates ?? [{ rate: '25' }, { rate: '29.97' }]).map((h) => (
                  <div key={h.rate} className="core-clock-rate">
                    {'frame' in h ? <LiveTc house={h as HouseTc} /> : <span className="core-clock-tc">--:--:--:--</span>}
                    <span className="st-muted">
                      {st?.house.internal ? t('Internal rate: {rate}', { rate: RATES.find((r) => r.value === h.rate)?.label ?? h.rate }) : h.rate === '25' ? t('Formats at 50 Hz (25 frames)') : t('Formats at 59.94 Hz (29.97 frames)')}
                    </span>
                  </div>
                ))}
              </div>
              <div className="core-clock-sub">
                <span>{offsetText}</span>
              </div>
            </div>
          </Tile>
        )}
        {tab === 'timecode' && (
          <Tile icon={<Settings2 size={15} />} title={t('Timecode settings')} span={2}>
            <div className="core-clock-form">
              <Field label={t('House rate')} group changed={mk(['clock', 'house', 'rate'], (v) => String(RATES.find((r) => r.value === v)?.label ?? v))}>
                <Segmented<TcRate> className="core-seg-full" value={c.house.rate ?? '25'} options={RATES} onChange={(v) => editHw((x) => void (x.clock.house.rate = v))} />
              </Field>
              <Field label={t('Timecode time')} group changed={mk(['clock', 'house', 'offset'], (v) => (v === 'utc' ? 'UTC' : v === 'fixed' ? t('Fixed offset') : t('Local time'))) ?? mk(['clock', 'house', 'fixedMinutes'])}>
                <div className="core-service">
                  <Segmented<'local' | 'utc' | 'fixed'>
                    value={c.house.offset}
                    options={[
                      { value: 'local', label: t('Local time') },
                      { value: 'utc', label: 'UTC' },
                      { value: 'fixed', label: t('Fixed offset') },
                    ]}
                    onChange={(v) => editHw((x) => void (x.clock.house.offset = v))}
                  />
                  {c.house.offset === 'fixed' && (
                    <span className="core-service">
                      <NumberField value={c.house.fixedMinutes} min={-1440} max={1440} onChange={(v) => editHw((x) => void (x.clock.house.fixedMinutes = Math.round(v)))} />
                      <span className="st-muted">{t('minutes from UTC')}</span>
                    </span>
                  )}
                </div>
              </Field>
              <div className="core-clock-grid">
                <Field label={t('Drop frame')} group changed={mk(['clock', 'house', 'dropFrame'])}>
                  <Switch checked={c.house.dropFrame} onChange={(v) => editHw((x) => void (x.clock.house.dropFrame = v))} label={t('Drop frame (29.97 DF)')} />
                </Field>
                <Field label={t('Daily jam')} changed={mk(['clock', 'house', 'dailyJam'])}>
                  <input className="st-mono" value={c.house.dailyJam} placeholder="00:00" onChange={(e) => editHw((x) => void (x.clock.house.dailyJam = e.target.value))} />
                </Field>
              </div>
            </div>
          </Tile>
        )}
        {tab === 'timecode' && tcChecks.length > 0 && <Checks span={4} checks={tcChecks} />}
      </Bento>

      {st && <SystemFiles files={st.files} />}
    </>
  );
}
