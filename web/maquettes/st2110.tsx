// Maquette : Flux › 2110, avec un troisième onglet « Réglages » après Receivers et Senders. Il réunit ce
// qui est aujourd'hui dans Matériel › Réseau › ST 2110 et dans la Synchro : le mode des ports média
// (Non / Noyau / AF_XDP / DPDK), les deux ports et leur adresse (en DPDK, pré-remplie avec l'adresse
// que Linux donnait au port), l'état de chaque port, la surveillance du PTP (ptp4l en Noyau et AF_XDP,
// le PTP de MTL en DPDK), l'envoi MTL et NMOS. Les changements passent par les changements en attente
// du Core (Enregistrer en haut). La liste discrète en haut change la situation montrée.
// Faite avec les vrais composants et le vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-st2110.mjs en un seul fichier : docs/maquettes/st2110.html.
import { StrictMode, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, ArrowRight, BellRing, BrainCircuit, Cable, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort, FileCog, FlaskConical, Gauge, Globe,
  Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, MonitorPlay, Moon, Network, Newspaper, Plus, RotateCcw, Save, ScrollText, Send, Server as ServersIcon, ServerCog,
  Settings as SettingsIcon, Sun, ToggleRight, Users, Waves, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { Badge, DialogHost, Dot, Dropdown, Field, Modal, NavItem, NavSection, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t, type FieldChange } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Bento, Tile } from '../src/settings/Bento';
import { Band, Bands, Lane, LaneAddr } from '../src/settings/FlowBand';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { BigMeter, Kv, State } from '../src/settings/hardware/bits';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type Tone = 'ok' | 'warn' | 'bad';
type Io = 'off' | 'kernel' | 'afXdp' | 'dpdk';
type Use = 'redundant' | 'separate';

/** Les réglages (ceux du Core : `network.mediaIo`, `mediaMode`, `media1`, `media1Address`…, `nmos.enabled`). */
interface Cfg {
  mediaIo: Io;
  mediaMode: Use;
  media1: string;
  media2: string;
  media1Address: string;
  media2Address: string;
  nmos: boolean;
}

interface Nic {
  name: string;
  model: string;
  /** L'adresse que Linux donne au port (gardée quand il passe en DPDK). */
  ip: string;
  speed: number;
  up: boolean;
  /** Son horloge matérielle (`ptp0`). */
  phc: string | null;
  /** Son groupe IOMMU (DPDK), null : pas d'IOMMU. */
  iommu: number | null;
  driver: string;
}

interface World {
  id: string;
  label: string;
  nics: Nic[];
  cfg: Cfg;
  /** Le système : IOMMU, hugepages (2 Mo), MTL Manager (AF_XDP). */
  iommu: boolean;
  huge: { have: number; want: number };
  manager: boolean;
  /** Un grandmaster entendu sur le port média. */
  gmHeard: boolean;
  /** Perdu il y a tant de secondes. */
  lostAgo?: number;
}

const GM = { id: 'ec4670.fffe.0a1b2c', cls: 6, src: 'GPS', domain: 127 };

const NICS: Nic[] = [
  { name: 'ens2f0', model: 'Mellanox ConnectX-6 Dx', ip: '10.10.1.21/24', speed: 25, up: true, phc: 'ptp0', iommu: 42, driver: 'mlx5_core' },
  { name: 'ens2f1', model: 'Mellanox ConnectX-6 Dx', ip: '10.20.1.21/24', speed: 25, up: true, phc: 'ptp1', iommu: 43, driver: 'mlx5_core' },
  { name: 'ens3f0', model: 'Intel E810-XXV', ip: '10.30.1.21/24', speed: 25, up: false, phc: 'ptp2', iommu: 51, driver: 'ice' },
  { name: 'eno1', model: 'Intel I210', ip: '192.168.1.40/24', speed: 1, up: true, phc: 'ptp3', iommu: 12, driver: 'igb' },
];
const BASE: Cfg = { mediaIo: 'kernel', mediaMode: 'redundant', media1: 'ens2f0', media2: 'ens2f1', media1Address: '', media2Address: '', nmos: true };

const WORLDS: World[] = [
  { id: 'kernel', label: 'Noyau OK', nics: NICS, cfg: BASE, iommu: true, huge: { have: 512, want: 512 }, manager: true, gmHeard: true },
  {
    id: 'dpdk',
    label: 'DPDK OK',
    nics: NICS,
    cfg: { ...BASE, mediaIo: 'dpdk', media1Address: '10.10.1.21/24', media2Address: '10.20.1.21/24' },
    iommu: true,
    huge: { have: 1024, want: 1024 },
    manager: true,
    gmHeard: true,
  },
  {
    id: 'noiommu',
    label: 'DPDK sans IOMMU',
    nics: NICS.map((n) => ({ ...n, iommu: null })),
    cfg: { ...BASE, mediaIo: 'dpdk', media1Address: '10.10.1.21/24', media2Address: '10.20.1.21/24' },
    iommu: false,
    huge: { have: 1024, want: 1024 },
    manager: true,
    gmHeard: true,
  },
  { id: 'afxdp', label: 'AF_XDP OK', nics: NICS, cfg: { ...BASE, mediaIo: 'afXdp' }, iommu: true, huge: { have: 512, want: 512 }, manager: true, gmHeard: true },
  { id: 'ptp', label: 'PTP perdu', nics: NICS, cfg: BASE, iommu: true, huge: { have: 512, want: 512 }, manager: true, gmHeard: false, lostAgo: 25 },
];

// ---------- Les mots ----------
const IO: Record<Io, string> = { off: t('No'), kernel: t('Kernel'), afXdp: 'AF_XDP', dpdk: 'DPDK' };
const USE: Record<Use, string> = { redundant: t('SMPTE 2022-7 (red + blue)'), separate: t('Two separate ports') };
const KEY: Record<keyof Cfg, string> = {
  mediaIo: 'Mode',
  mediaMode: t('Use of the two ports'),
  media1: 'Port 1',
  media2: 'Port 2',
  media1Address: t('Address of port 1'),
  media2Address: 'Adresse du port 2',
  nmos: 'NMOS',
};
const show = <K extends keyof Cfg>(k: K, v: Cfg[K]): string =>
  k === 'mediaIo' ? IO[v as Io] : k === 'mediaMode' ? USE[v as Use] : k === 'nmos' ? (v ? 'Oui' : 'Non') : String(v || '—');

const fr1 = (s: string) => s.replace('.', ',');
function fmtNs(ns: number | null | undefined, signed = false): string {
  if (ns == null || !Number.isFinite(ns)) return '—';
  const a = Math.abs(ns);
  if (a < 0.5) return '0 ns';
  const s = signed && ns > 0 ? '+' : ns < 0 ? '−' : '';
  if (a < 1000) return `${s}${Math.round(a)} ns`;
  if (a < 1e6) return `${s}${fr1((a / 1000).toFixed(a < 1e4 ? 2 : 1))} µs`;
  return `${s}${fr1((a / 1e6).toFixed(2))} ms`;
}
const gbps = (n: Nic) => (n.speed >= 1 ? `${n.speed} Gb/s` : `${n.speed * 1000} Mb/s`);

// ---------- Ce qui tourne (les réglages enregistrés, sur ce système) ----------
interface Run {
  io: Io;
  /** MTL ouvert. */
  mtl: boolean;
  /** Pourquoi il ne s'ouvre pas. */
  why?: string;
  /** Le PTP : ptp4l (noyau) ou celui de MTL (DPDK). */
  ptpBy: 'ptp4l' | 'mtl' | null;
  locked: boolean;
  /** Recalage après un enregistrement. */
  settling?: boolean;
}

function runOf(w: World, c: Cfg, settling: boolean): Run {
  const io = c.mediaIo;
  if (io === 'off') return { io, mtl: false, ptpBy: null, locked: false };
  let why: string | undefined;
  if (io === 'dpdk' && !w.iommu) why = 'IOMMU';
  if (io === 'afXdp' && !w.manager) why = 'MTL Manager';
  const mtl = !why;
  const ptpBy = io === 'dpdk' ? 'mtl' : 'ptp4l';
  const locked = w.gmHeard && (ptpBy === 'ptp4l' || mtl) && !settling;
  return { io, mtl, why, ptpBy: ptpBy === 'mtl' && !mtl ? null : ptpBy, locked, settling: settling && mtl && w.gmHeard };
}

// ---------- Les mesures, en direct ----------
const WINDOW = 90;
const SETTLE = 5000;
interface Sim {
  t: number;
  off: (number | null)[];
  delay: (number | null)[];
}
const gauss = () => (Math.random() + Math.random() + Math.random() + Math.random() - 2) / 1.15;
function sample(r: Run, t: number): [number | null, number | null] {
  if (!r.ptpBy || !r.locked) return [null, null];
  const mtl = r.ptpBy === 'mtl';
  return [gauss() * (mtl ? 28 : 18) + Math.sin(t / 8) * (mtl ? 22 : 12), 412 + gauss() * 6 + Math.sin(t / 15) * 4];
}
/** `lostAgo` : le PTP verrouillé jusqu'à il y a tant de secondes. */
function startSim(r: Run, lostAgo?: number): Sim {
  const before: Run = { ...r, ptpBy: r.ptpBy ?? 'ptp4l', locked: true };
  const s = Array.from({ length: WINDOW }, (_, i) => sample(lostAgo != null && i < WINDOW - lostAgo ? before : r, i));
  return { t: WINDOW, off: s.map((x) => x[0]), delay: s.map((x) => x[1]) };
}
function step(s: Sim, r: Run): Sim {
  const [o, d] = sample(r, s.t + 1);
  return { t: s.t + 1, off: [...s.off.slice(1 - WINDOW), o], delay: [...s.delay.slice(1 - WINDOW), d] };
}

// ---------- Une petite courbe ----------
function useWidth<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(300);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(Math.max(160, Math.round(el.clientWidth))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}
function nice(v: number): number {
  const p = 10 ** Math.floor(Math.log10(v));
  return ([1, 2, 5, 10].find((m) => m * p >= v) ?? 10) * p;
}
const H = 120;
const PAD = { l: 50, r: 6, t: 8, b: 8 };

/** `center` : centrée sur zéro (l'écart) ; sinon de 0 au haut (le délai). */
function Spark({ title, values, center, zone, cls }: { title: string; values: (number | null)[]; center?: boolean; zone?: number; cls: string }) {
  const [wrap, W] = useWidth<HTMLDivElement>();
  const vals = values.filter((v): v is number => v != null);
  const last = values[values.length - 1];
  const n = values.length;
  const top = center ? nice(Math.max(60, ...vals.map(Math.abs)) * 1.2) : Math.ceil((Math.max(0, ...vals) + 15) / 20) * 20;
  const lo = center ? -top : Math.max(0, Math.floor((Math.min(top, ...vals) - 15) / 20) * 20);
  const x = (i: number) => PAD.l + (i / (n - 1)) * (W - PAD.l - PAD.r);
  const y = (v: number) => PAD.t + (1 - (Math.max(lo, Math.min(top, v)) - lo) / (top - lo)) * (H - PAD.t - PAD.b);
  let d = '';
  values.forEach((v, i) => {
    if (v != null) d += `${i && values[i - 1] != null ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
  });
  const ticks = center ? [top, 0, -top] : [top, lo];
  const z = zone ? Math.min(zone, top) : 0;
  return (
    <div className="mq-chart" ref={wrap}>
      <div className="mq-chart-h">
        <span>{title}</span>
        <b>{fmtNs(last, center)}</b>
      </div>
      {!vals.length ? (
        <div className="mq-none">—</div>
      ) : (
        <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={title}>
          {zone && <rect x={PAD.l} width={W - PAD.l - PAD.r} y={y(z)} height={Math.max(1, y(-z) - y(z))} className="core-ptp-zone" />}
          {ticks.map((v) => (
            <g key={v}>
              <line x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} className={v === 0 && center ? 'core-ptp-zero' : 'core-chart-grid'} />
              <text x={PAD.l - 6} y={y(v) + 3} textAnchor="end" className="core-chart-tick">
                {v === 0 && center ? '0' : fmtNs(v, center)}
              </text>
            </g>
          ))}
          <path d={d} fill="none" className={cls} vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
        </svg>
      )}
    </div>
  );
}

// ---------- Receivers et Senders (simplifiés) ----------
interface Fl {
  id: string;
  name: string;
  from?: string;
  pic: '' | 'b' | 'c';
  tone?: Tone;
  state: string;
  use: string;
  on: boolean;
  fmt: string;
  red: [string, string];
  blue: [string, string];
  /** Le réseau bleu ne reçoit rien. */
  oneLeg?: boolean;
}
const RX: Fl[] = [
  { id: 'r1', name: 'CAM 1', from: 'Sony HDC-3500', pic: '', tone: 'ok', state: 'Reçu', use: 'LiveCut', on: true, fmt: '1080i50', red: ['239.10.1.1:5004', '239.10.1.2:5004'], blue: ['239.20.1.1:5004', '239.20.1.2:5004'] },
  { id: 'r2', name: 'CAM 2', from: 'Sony HDC-3500', pic: 'b', tone: 'ok', state: 'Reçu', use: 'LiveCut · Multiview', on: true, fmt: '1080i50', red: ['239.10.1.3:5004', '239.10.1.4:5004'], blue: ['239.20.1.3:5004', '239.20.1.4:5004'] },
  { id: 'r3', name: 'REPLAY A', from: 'EVS XT-VIA', pic: 'c', tone: 'warn', state: 'Un seul réseau', use: 'LiveCut', on: true, fmt: '1080i50', red: ['239.10.2.1:5004', '239.10.2.2:5004'], blue: ['239.20.2.1:5004', '239.20.2.2:5004'], oneLeg: true },
  { id: 'r4', name: 'CAM 3', pic: '', state: 'Non connecté', tone: 'warn', use: '—', on: false, fmt: '1080i50', red: ['—', '—'], blue: ['—', '—'] },
];
const TX: Fl[] = [
  { id: 't1', name: 'STRATA-PGM', pic: '', tone: 'ok', state: 'Envoi', use: 'LiveCut · PGM', on: true, fmt: '1080i50', red: ['239.10.9.1:5004', '239.10.9.2:5004'], blue: ['239.20.9.1:5004', '239.20.9.2:5004'] },
  { id: 't2', name: 'STRATA-CLEAN', pic: 'b', tone: 'ok', state: 'Envoi', use: 'LiveCut · Clean', on: true, fmt: '1080i50', red: ['239.10.9.3:5004', '239.10.9.4:5004'], blue: ['239.20.9.3:5004', '239.20.9.4:5004'] },
  { id: 't3', name: 'STRATA-MV1', pic: 'c', tone: 'ok', state: 'Envoi', use: 'Multiview', on: true, fmt: '1080p50', red: ['239.10.9.5:5004', '239.10.9.6:5004'], blue: ['239.20.9.5:5004', '239.20.9.6:5004'] },
];

function FlowsTab({ list, redundant, out }: { list: Fl[]; redundant: boolean; out: boolean }) {
  return (
    <Bands>
      {list.map((f) => (
        <Band
          key={f.id}
          pic={<div className={`mq-pic ${f.on ? `on ${f.pic}` : ''}`}>{f.on ? '' : '—'}</div>}
          name={f.name}
          from={f.from}
          tone={f.tone}
          state={f.state}
          use={<span className="st-muted">{f.use}</span>}
          on={f.on}
          lanes={(['Vidéo', 'Audio'] as const).map((e, i) => (
            <Lane key={e} title={e} what={i ? '8 can. · L24 · 1 ms' : `${f.fmt} · 2110-20`}>
              <LaneAddr letter={redundant ? <em className="core-net-r">A</em> : undefined} tone={f.on ? 'ok' : undefined}>
                {f.red[i]}
              </LaneAddr>
              {redundant && (
                <LaneAddr letter={<em className="core-net-b">B</em>} tone={f.on ? (f.oneLeg ? 'warn' : 'ok') : undefined}>
                  {f.blue[i]}
                </LaneAddr>
              )}
            </Lane>
          ))}
          sw={out ? <Switch checked={f.on} onChange={() => {}} /> : undefined}
          onOpen={() => {}}
          onDelete={() => {}}
        />
      ))}
    </Bands>
  );
}

// ---------- Réglages ----------
type Mark = (k: keyof Cfg) => FieldChange | undefined;
type Put = (p: Partial<Cfg>) => void;

function SettingsTab({ w, c, run, sim, mk, put }: { w: World; c: Cfg; run: Run; sim: Sim; mk: Mark; put: Put }) {
  const io = c.mediaIo;
  const redundant = c.mediaMode === 'redundant';
  const nicOf = (name: string) => w.nics.find((n) => n.name === name);
  /** Le mode : en DPDK, les adresses vides prennent celle que Linux donne au port. */
  const setIo = (v: Io) => {
    const p: Partial<Cfg> = { mediaIo: v };
    if (v === 'dpdk') {
      if (!c.media1Address) p.media1Address = nicOf(c.media1)?.ip ?? '';
      if (!c.media2Address) p.media2Address = nicOf(c.media2)?.ip ?? '';
    }
    put(p);
  };
  const setPort = (k: 1 | 2, v: string) => {
    const old = nicOf(k === 1 ? c.media1 : c.media2);
    const addr = k === 1 ? c.media1Address : c.media2Address;
    const p: Partial<Cfg> = k === 1 ? { media1: v } : { media2: v };
    // L'adresse suit le port quand c'était celle de Linux.
    if (io === 'dpdk' && (!addr || addr === old?.ip)) Object.assign(p, k === 1 ? { media1Address: nicOf(v)?.ip ?? '' } : { media2Address: nicOf(v)?.ip ?? '' });
    put(p);
  };
  const mtlState = run.io === 'off' ? undefined : run.mtl ? <State tone="ok">MTL ouvert</State> : <State tone="bad">MTL arrêté</State>;
  const sending = TX.filter((f) => f.on).length;
  const threads = run.io === 'dpdk' ? 1 : sending;
  const load = run.io === 'dpdk' ? 23 : 38;
  return (
    <Bento>
      <Tile icon={<Waves size={15} />} title={t('Media ports')} span={4} right={mtlState}>
        <div className="mq-two">
          <Field label="Mode" group changed={mk('mediaIo')}>
            <Segmented<Io>
              className="core-seg-full"
              value={io}
              options={(['off', 'kernel', 'afXdp', 'dpdk'] as Io[]).map((v) => ({ value: v, label: IO[v] }))}
              onChange={setIo}
            />
          </Field>
          {io !== 'off' && (
            <Field label={t('Use of the two ports')} group changed={mk('mediaMode')}>
              <Segmented<Use> className="core-seg-full" value={c.mediaMode} options={(['redundant', 'separate'] as Use[]).map((v) => ({ value: v, label: USE[v] }))} onChange={(v) => put({ mediaMode: v })} />
            </Field>
          )}
        </div>
        {io === 'dpdk' && (
          <div className="mq-pre" data-pre="dpdk">
            <span className="st-field-label">Prérequis</span>
            <State tone={w.iommu ? 'ok' : 'bad'}>IOMMU</State>
            {!w.iommu && <span className="st-mono st-muted">intel_iommu=on iommu=pt</span>}
            <State tone={w.huge.have >= w.huge.want ? 'ok' : 'warn'}>
              Hugepages <span className="st-mono st-muted">{w.huge.have.toLocaleString('fr-FR')} × 2 Mo</span>
            </State>
            <State tone={w.iommu ? 'ok' : undefined}>vfio-pci</State>
          </div>
        )}
        {io === 'afXdp' && (
          <div className="mq-pre" data-pre="afxdp">
            <span className="st-field-label">Prérequis</span>
            <State tone={w.manager ? 'ok' : 'bad'}>MTL Manager</State>
            <State tone={w.huge.have >= w.huge.want ? 'ok' : 'warn'}>
              Hugepages <span className="st-mono st-muted">{w.huge.have.toLocaleString('fr-FR')} × 2 Mo</span>
            </State>
          </div>
        )}
      </Tile>

      {io !== 'off' &&
        ([1, 2] as const).map((k) => {
          const name = k === 1 ? c.media1 : c.media2;
          const nic = nicOf(name);
          const addr = k === 1 ? c.media1Address : c.media2Address;
          const dpdkNow = run.io === 'dpdk';
          const title = redundant ? (k === 1 ? t('Port 1 · red') : t('Port 2 · blue')) : `Port ${k}`;
          return (
            <Tile
              key={k}
              icon={redundant ? <span className={`mq-net ${k === 1 ? 'r' : 'b'}`} /> : <EthernetPort size={15} />}
              title={title}
              span={2}
              right={nic ? <State tone={nic.up ? 'ok' : 'bad'}>{nic.up ? gbps(nic) : t('No link')}</State> : undefined}
            >
              <div className="mq-two">
                <Field label={t('Interface')} changed={mk(k === 1 ? 'media1' : 'media2')}>
                  <Dropdown
                    value={name}
                    options={w.nics.map((n) => ({ value: n.name, label: n.name, note: n.model.replace(/^(Mellanox|Intel) /, '') }))}
                    onChange={(v) => setPort(k, v)}
                  />
                </Field>
                {io === 'dpdk' ? (
                  <Field label={t('Address')} changed={mk(k === 1 ? 'media1Address' : 'media2Address')} hint={nic && addr === nic.ip ? <span data-linux>IP Linux</span> : nic ? <button type="button" className="core-chip add" onClick={() => put(k === 1 ? { media1Address: nic.ip } : { media2Address: nic.ip })}>IP Linux · {nic.ip}</button> : undefined}>
                    <input className="st-mono" value={addr} placeholder={nic?.ip ?? '10.10.1.21/24'} onChange={(e) => put(k === 1 ? { media1Address: e.target.value } : { media2Address: e.target.value })} />
                  </Field>
                ) : (
                  <Field label={t('Address')} group>
                    <span className="mq-addr">
                      <span className="st-mono">{nic?.ip ?? '—'}</span>
                      <span className="st-badge">Linux</span>
                    </span>
                  </Field>
                )}
              </div>
              {nic && (
                <div className="core-lines">
                  <Kv label="Horodatage matériel">{nic.phc ? <State tone="ok">{nic.phc}</State> : <State tone="warn">Non</State>}</Kv>
                  {io === 'dpdk' && <Kv label="IOMMU">{nic.iommu != null ? <State tone="ok">Groupe {nic.iommu}</State> : <State tone="bad">Non</State>}</Kv>}
                  <Kv label={t('Driver')}>{dpdkNow && run.mtl ? 'vfio-pci' : nic.driver}</Kv>
                </div>
              )}
            </Tile>
          );
        })}

      {io !== 'off' && (
        <Tile
          icon={<Clock size={15} />}
          title="PTP"
          span={4}
          right={run.io === 'off' ? undefined : run.locked ? <State tone="ok">{t('Locked')}</State> : run.settling ? <State tone="warn">Recalage</State> : <State tone="bad">{t('Not locked')}</State>}
        >
          <div className="mq-ptp">
            <div className="core-lines">
              <Kv label="Source">{run.ptpBy === 'mtl' ? 'MTL (DPDK)' : run.ptpBy === 'ptp4l' ? 'ptp4l (Noyau)' : '—'}</Kv>
              <Kv label={t('Interface')}>{run.ptpBy ? c.media1 : null}</Kv>
              <Kv label={t('Grandmaster')}>{run.locked ? GM.id : null}</Kv>
              <Kv label="Classe">{run.locked ? `${GM.cls} · ${GM.src}` : null}</Kv>
              <Kv label={t('Domain')}>{GM.domain}</Kv>
              <Kv label={t('Port state')}>{!run.ptpBy ? null : run.locked ? 'SLAVE' : w.gmHeard ? 'UNCALIBRATED' : 'LISTENING'}</Kv>
              <Kv label="Horloge du serveur">
                {!run.ptpBy ? null : <State tone={run.locked ? 'ok' : run.settling ? 'warn' : 'bad'}>{run.ptpBy === 'mtl' ? 'PHC2SYS (MTL)' : 'phc2sys'}</State>}
              </Kv>
            </div>
            <div className="mq-charts">
              <Spark title="Écart au maître" values={sim.off} center zone={1000} cls="core-ptp-line" />
              <Spark title="Délai" values={sim.delay} cls="mq-delay" />
            </div>
          </div>
        </Tile>
      )}

      {io !== 'off' && (
        <Tile icon={<Send size={15} />} title="Envoi MTL" span={2} right={run.mtl ? <span className="st-badge">{IO[run.io]}</span> : undefined}>
          <div className="core-lines">
            <Kv label="Fils d’envoi">{run.mtl ? threads : null}</Kv>
            <Kv label="Senders">{run.mtl ? sending : null}</Kv>
          </div>
          <BigMeter label="Charge" value={run.mtl ? `${load} %` : '—'} pct={run.mtl ? load : null} />
        </Tile>
      )}
      {io !== 'off' && (
        <Tile icon={<Cable size={15} />} title="NMOS (IS-04 · IS-05)" span={2} right={c.nmos ? run.mtl ? <State tone="ok">{t('Announced')}</State> : <State tone="warn">—</State> : undefined}>
          <Field label="Annonce" group changed={mk('nmos')}>
            <Switch checked={c.nmos} onChange={(v) => put({ nmos: v })} />
          </Field>
          {c.nmos && (
            <div className="core-lines">
              <Kv label={t('Address')}>http://192.168.1.40:3212/x-nmos</Kv>
            </div>
          )}
        </Tile>
      )}
    </Bento>
  );
}

// ---------- Le récapitulatif ----------
interface Line {
  key: keyof Cfg;
  from: string;
  to: string;
}

function Recap({ lines, busy, onDrop, onSave, onClose }: { lines: Line[]; busy: boolean; onDrop: (k: keyof Cfg) => void; onSave: () => void; onClose: () => void }) {
  const n = lines.length;
  return (
    <Modal
      wide
      title={
        <>
          {t('Changes')} <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && onSave()}
      footer={
        <button type="submit" className="st-btn primary" disabled={busy}>
          <Save size={14} /> Enregistrer {n} changement{n > 1 ? 's' : ''}
        </button>
      }
    >
      <div className="core-recap">
        {lines.map((l) => (
          <div key={l.key} className="core-recap-l">
            <span className="core-recap-path">
              <span>{t('Flows')}</span>
              <ChevronRight size={12} />
              <span>2110</span>
              <ChevronRight size={12} />
              <b>{KEY[l.key]}</b>
            </span>
            <span className="core-recap-v">
              <span className="core-recap-old">{l.from}</span>
              <ArrowRight size={13} />
              <span className="core-recap-new">{l.to}</span>
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(l.key)}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

// ---------- Le menu ----------
const APPS = [
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid' },
  { id: 'recplay', name: 'RecPlay', icon: 'recplay' },
];

function Nav({ pending }: { pending: number }) {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} pending={pending} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} on={k === 'st2110'} pending={k === 'st2110' ? pending : undefined} onClick={go} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

// ---------- L'appli ----------
type Tab = 'receivers' | 'senders' | 'reglages';

function App() {
  const [w, setW] = useState<World>(WORLDS[0]);
  const [saved, setSaved] = useState<Cfg>(WORLDS[0].cfg);
  const [draft, setDraft] = useState<Cfg>(WORLDS[0].cfg);
  const [settle, setSettle] = useState(0);
  const [sim, setSim] = useState<Sim>(() => startSim(runOf(WORLDS[0], WORLDS[0].cfg, false), WORLDS[0].lostAgo));
  const [tab, setTab] = useState<Tab>('reglages');
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [dark, setDark] = useState(true);
  const gen = useRef(0);
  const [, tick] = useState(0);

  const run = runOf(w, saved, Date.now() < settle);
  const live = useRef(run);
  live.current = run;
  useEffect(() => {
    const id = setInterval(() => {
      setSim((x) => step(x, live.current));
      tick((n) => n + 1);
    }, 1000);
    return () => clearInterval(id);
  }, []);

  const keys = (Object.keys(saved) as (keyof Cfg)[]).filter((k) => saved[k] !== draft[k]);
  const n = keys.length;
  const lines: Line[] = keys.map((k) => ({ key: k, from: show(k, saved[k]), to: show(k, draft[k]) }));
  const put: Put = (p) => setDraft((d) => ({ ...d, ...p }));
  const mk: Mark = (k) => (saved[k] === draft[k] ? undefined : { old: show(k, saved[k]), revert: () => put({ [k]: saved[k] }) });
  const redundant = saved.mediaMode === 'redundant';

  useEffect(() => {
    if (!n) setRecap(false);
  }, [n]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setRecap(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [n]);

  const pick = (id: string) => {
    const x = WORLDS.find((y) => y.id === id)!;
    gen.current++;
    setW(x);
    setSaved(x.cfg);
    setDraft(x.cfg);
    setSettle(0);
    setSim(startSim(runOf(x, x.cfg, false), x.lostAgo));
    setRecap(false);
  };
  const discard = () => void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((y) => y && setDraft(saved));
  const save = () => {
    setBusy(true);
    const at = gen.current;
    setTimeout(() => {
      setBusy(false);
      if (at !== gen.current) return;
      setSaved(draft);
      if (keys.some((k) => k !== 'nmos')) setSettle(Date.now() + SETTLE);
    }, 900);
  };

  const ptpTone = run.locked ? 'ok' : run.settling ? 'warn' : 'bad';
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette : la situation montrée">
              <FlaskConical size={13} />
              <Dropdown value={w.id} options={WORLDS.map((x) => ({ value: x.id, label: x.label }))} onChange={pick} />
            </span>
            {n > 0 && (
              <span className="core-save">
                <button type="button" className="st-btn" onClick={discard}>
                  <RotateCcw size={14} /> {t('Cancel')}
                </button>
                <button type="button" className="st-btn core-save-go" onClick={() => setRecap(true)}>
                  <Save size={14} /> {t('Save')} ({n})
                </button>
              </span>
            )}
            <ServerClock />
            <button type="button" className="st-help" title={dark ? t('Light theme') : t('Dark theme')} onClick={() => { setTheme(dark ? 'light' : 'dark'); setDark(!dark); }}>
              {dark ? <Moon size={17} /> : <Sun size={17} />}
            </button>
            <button type="button" className="st-help" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav pending={n} />}>
          <PageHero
            icon={<Waves size={26} />}
            title="2110"
            actions={
              <>
                <span className="core-2110-badges">
                  {run.io !== 'off' && (
                    <Badge title={run.locked ? t('PTP locked') : undefined}>
                      <Dot tone={ptpTone} /> PTP {GM.domain}
                    </Badge>
                  )}
                  {redundant && run.io !== 'off' && (
                    <Badge>
                      <Dot tone="warn" /> 2022-7
                    </Badge>
                  )}
                </span>
                {tab !== 'reglages' && (
                  <button type="button" className="st-btn primary">
                    <Plus size={14} /> {t('New flow')}
                  </button>
                )}
              </>
            }
            tabs={[
              { id: 'receivers', label: 'Receivers', count: RX.length },
              { id: 'senders', label: 'Senders', count: TX.length },
              { id: 'reglages', label: t('Settings'), pending: n },
            ]}
            value={tab}
            onTab={(v) => setTab(v as Tab)}
            tabsLabel="2110"
          />
          {tab === 'receivers' && <FlowsTab list={RX} redundant={redundant} out={false} />}
          {tab === 'senders' && <FlowsTab list={TX} redundant={redundant} out />}
          {tab === 'reglages' && <SettingsTab w={w} c={draft} run={run} sim={sim} mk={mk} put={put} />}
        </SidePage>
      </div>
      {recap && n > 0 && <Recap lines={lines} busy={busy} onDrop={(k) => put({ [k]: saved[k] })} onSave={save} onClose={() => setRecap(false)} />}
      <DialogHost />
      <Toasts />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
