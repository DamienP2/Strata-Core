// Maquette : Flux › 2110 avec un onglet « Réglages » après Receivers et Senders. Les onglets Receivers
// et Senders sont la vraie page (St2110Page) ; Réglages réunit, tels qu'ils sont aujourd'hui, les
// blocs du 2110 pris ailleurs : les rôles des ports (ST 2110 rouge, bleu, et la carte du PTP, de
// Matériel › Réseau › Interfaces), Matériel › Réseau › ST 2110 (le mode MTL, les ports média et leurs
// adresses, leur charge, NMOS, la place par format) et le PTP de la Synchro (suivi en temps réel, état,
// réglages, dont le domaine). En DPDK, les adresses vides prennent celle que Linux donnait au port, et
// le PTP est tenu par MTL sur le port média.
// Les vraies pages, sur un faux serveur (core-mock.ts) : la liste discrète en haut change la situation.
// Construite par docs/maquettes/build-st2110.mjs en un seul fichier : docs/maquettes/st2110.html.
import { APPS, clone, noteAt, picture, serve, useMockPath } from './core-mock';
import { StrictMode, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Activity, Network as NetIcon, Settings2 } from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { Dropdown, Field, NumberField, Segmented, formatTime, t, type DropOption } from '@strata/ui';
import { usePendingStore } from '../src/changes/store';
import { friendly } from '../src/errors';
import { usePoll } from '../src/poll';
import { Bento, Tile } from '../src/settings/Bento';
import { FLOW_KINDS, FlowHead } from '../src/settings/FlowHead';
import { St2110Page } from '../src/settings/hardware/St2110';
import { St2110Settings } from '../src/settings/hardware/Hardware';
import { fmtNs } from '../src/settings/hardware/Clock';
import { Kv, State } from '../src/settings/hardware/bits';
import { useHardware } from '../src/settings/hardware/common';
import { editHw, loadHw, useHwMark, type Capacity, type Flow, type HwConfig, type Nic, type NmosStatus, type PtpSettings } from '../src/settings/hardware/store';
import { Shell } from './core-shell';

// L'onglet de plus, après Receivers et Senders.
FLOW_KINDS.st2110.tabs.push({ id: 'reglages', label: () => t('Settings') });

// ---------- Le faux serveur ----------
type Io = NonNullable<HwConfig['network']['mediaIo']>;

const NICS: Nic[] = [
  { name: 'eno1', ipv4: ['192.168.1.40/24'], mtu: 1500, speed: 1000, up: true, kind: 'ethernet', model: 'Intel I210', onboard: true, connector: 'rj45', phc: 'ptp0' },
  { name: 'enp7s0', ipv4: [], mtu: 1500, speed: null, up: false, kind: 'ethernet', model: 'Realtek RTL8125', onboard: true, connector: 'rj45', phc: null },
  { name: 'ens2f0', ipv4: ['10.10.1.21/24'], mtu: 9000, speed: 25000, up: true, kind: 'ethernet', model: 'Mellanox ConnectX-6 Dx', pci: '0000:3b:00', port: 1, onboard: false, connector: 'sfp', phc: 'ptp1' },
  { name: 'ens2f1', ipv4: ['10.20.1.21/24'], mtu: 9000, speed: 25000, up: true, kind: 'ethernet', model: 'Mellanox ConnectX-6 Dx', pci: '0000:3b:00', port: 2, onboard: false, connector: 'sfp', phc: 'ptp2' },
  { name: 'ens3f0', ipv4: ['10.30.1.21/24'], mtu: 9000, speed: 25000, up: true, kind: 'ethernet', model: 'Intel E810-XXV', pci: '0000:5e:00', port: 1, onboard: false, connector: 'sfp', phc: 'ptp3' },
];

const PTP: PtpSettings = { domain: 127, taiOffset: 37, transport: 'udpv4', delay: 'e2e', logAnnounce: -2, logSync: -3, logDelayReq: -3, announceTimeout: 3, timestamping: 'auto', minorVersion: 0 };

const v = (id: string, name: string, dir: Flow['direction'], n: number, extra: Partial<Flow> = {}): Flow => ({
  id: `${id}-v`, name, direction: dir, essence: 'video', group: id, format: '1080i50', red: `239.10.${dir === 'input' ? 1 : 9}.${n}:5004`, blue: `239.20.${dir === 'input' ? 1 : 9}.${n}:5004`, enabled: true, ...extra,
});
const a = (id: string, name: string, dir: Flow['direction'], n: number, extra: Partial<Flow> = {}): Flow => ({
  id: `${id}-a`, name, direction: dir, essence: 'audio', group: id, channels: 8, bits: 24, ptimeUs: 1000, red: `239.10.${dir === 'input' ? 1 : 9}.${n + 1}:5004`, blue: `239.20.${dir === 'input' ? 1 : 9}.${n + 1}:5004`, enabled: true, ...extra,
});
const FLOWS: Flow[] = [
  v('cam1', 'CAM 1', 'input', 1, { sender: 'HDC-3500 CAM1' }),
  a('cam1', 'CAM 1', 'input', 1),
  v('cam2', 'CAM 2', 'input', 3, { sender: 'HDC-3500 CAM2' }),
  a('cam2', 'CAM 2', 'input', 3),
  v('replay', 'REPLAY A', 'input', 5, { sender: 'XT-VIA REC A' }),
  a('replay', 'REPLAY A', 'input', 5),
  v('cam3', 'CAM 3', 'input', 7, { red: '', blue: '' }),
  a('cam3', 'CAM 3', 'input', 7, { red: '', blue: '' }),
  v('pgm', 'STRATA-PGM', 'output', 1, { plugin: 'livecut', num: 1 }),
  a('pgm', 'STRATA-PGM', 'output', 1, { plugin: 'livecut', num: 1 }),
  v('clean', 'STRATA-CLEAN', 'output', 3, { plugin: 'livecut', num: 2 }),
  a('clean', 'STRATA-CLEAN', 'output', 3, { plugin: 'livecut', num: 2 }),
  v('mv1', 'STRATA-MV1', 'output', 5, { plugin: 'multiview', num: 3, format: '1080p50' }),
  a('mv1', 'STRATA-MV1', 'output', 5, { plugin: 'multiview', num: 3 }),
];

const CONFIG: HwConfig = {
  cards: [],
  network: { management: 'eno1', ndi: 'eno1', media1: 'ens2f0', media2: 'ens2f1', ptp: 'ens2f0', mediaMode: 'redundant', mediaIo: 'kernel', media1Address: '', media2Address: '' },
  ndi: { discovery: '', machine: '' },
  flows: FLOWS,
  ptp: PTP,
  clock: { source: 'ptp', ntpServers: ['10.0.0.1'], house: { rate: '25', offset: 'local', fixedMinutes: 0, dropFrame: false, dailyJam: '00:00' } },
  nmos: { enabled: true, port: 3212, interface: '' },
};

interface World {
  id: string;
  label: string;
  io: Io;
  iommu: boolean;
  /** Un grandmaster entendu (domaine 127). */
  gm: boolean;
}
const WORLDS: World[] = [
  { id: 'kernel', label: 'Noyau OK', io: 'kernel', iommu: true, gm: true },
  { id: 'dpdk', label: 'DPDK OK', io: 'dpdk', iommu: true, gm: true },
  { id: 'noiommu', label: 'DPDK sans IOMMU', io: 'dpdk', iommu: false, gm: true },
  { id: 'afxdp', label: 'AF_XDP OK', io: 'afXdp', iommu: true, gm: true },
  { id: 'ptp', label: 'PTP perdu', io: 'kernel', iommu: true, gm: false },
];
const GM = 'ec4670.fffe.0a1b2c';
const IOMMU_OFF = 'the IOMMU is off: add intel_iommu=on iommu=pt to the kernel command line (GRUB_CMDLINE_LINUX in /etc/default/grub, then update-grub) and restart the server';

interface Sample {
  t: number;
  offsetNs?: number | null;
  pathDelayNs?: number | null;
  state?: string | null;
}
const srv = { w: WORLDS[0], config: clone(CONFIG), rev: 1, settleUntil: 0, samples: [] as Sample[], packets: 0 };

function startWorld(w: World) {
  srv.w = w;
  srv.config = clone(CONFIG);
  srv.config.network.mediaIo = w.io;
  if (w.io === 'dpdk') Object.assign(srv.config.network, { media1Address: '10.10.1.21/24', media2Address: '10.20.1.21/24' });
  srv.rev++;
  srv.settleUntil = 0;
  srv.samples = [];
  const now = Date.now();
  const by = run().by;
  for (let i = 300; i > 0; i--) srv.samples.push(sampleAt(now - i * 1000, !!by && (w.gm || i > 25)));
}

/** Ce qui tourne, d'après les réglages enregistrés. */
function run() {
  const n = srv.config.network;
  const io = n.mediaIo ?? 'off';
  const dpdk = io === 'dpdk';
  const mtl = io !== 'off' && !(dpdk && !srv.w.iommu);
  const onMedia = n.ptp === n.media1 || n.ptp === n.media2;
  const by: 'mtl' | 'ptp4l' | null = !n.ptp ? null : dpdk && onMedia ? (mtl ? 'mtl' : null) : 'ptp4l';
  const nic = NICS.find((x) => x.name === n.ptp);
  const settling = Date.now() < srv.settleUntil;
  const heard = srv.w.gm && srv.config.ptp.domain === 127 && !!nic?.up;
  return { io, dpdk, mtl, by, nic, settling, heard, locked: !!by && heard && !settling };
}

const gauss = () => (Math.random() + Math.random() + Math.random() + Math.random() - 2) / 1.15;
function sampleAt(t: number, ok: boolean, mtl = false): Sample {
  if (!ok) return { t, offsetNs: null, pathDelayNs: null, state: 'LISTENING' };
  return { t, offsetNs: gauss() * (mtl ? 26 : 16) + Math.sin(t / 8000) * 12, pathDelayNs: 412 + gauss() * 5 + Math.sin(t / 15000) * 4, state: 'SLAVE' };
}
function history(): Sample[] {
  const r = run();
  const last = srv.samples[srv.samples.length - 1]?.t ?? Date.now() - 1000;
  for (let t = last + 1000; t <= Date.now(); t += 1000) {
    const s = sampleAt(t, r.locked, r.by === 'mtl');
    srv.samples.push(r.by && r.heard && r.settling ? { ...sampleAt(t, true, r.by === 'mtl'), offsetNs: 4000 * Math.exp(-(t - srv.settleUntil + 6000) / 1500), state: 'UNCALIBRATED' } : s);
  }
  srv.samples = srv.samples.slice(-300);
  return srv.samples;
}

function snapshot() {
  const r = run();
  const n = srv.config.network;
  // En DPDK, le noyau ne voit plus les ports média.
  const nics = NICS.map((x) => (r.dpdk && r.mtl && (x.name === n.media1 || x.name === n.media2) ? { ...x, ipv4: [] } : x));
  return { config: clone(srv.config), revision: String(srv.rev), decklink: { built: true, driver: true, fake: false, cards: [] }, models: [], nics, ndi: {} };
}

function flowsState() {
  const r = run();
  srv.packets += 4500;
  const p = srv.packets;
  const groups = srv.config.flows;
  if (!r.mtl) return { flows: groups.map((f) => ({ id: f.id, io: null })), io: { active: false, problem: r.io === 'off' ? null : r.dpdk ? IOMMU_OFF : null }, revision: String(srv.rev), sources: [] };
  return {
    flows: groups.map((f) => {
      const unset = !f.red;
      const oneLeg = f.group === 'replay';
      const input = f.direction === 'input';
      return {
        id: f.id,
        usedBy: input ? (f.group === 'cam2' ? ['livecut', 'multiview'] : unset ? [] : ['livecut']) : [],
        sending: !input,
        appName: f.plugin,
        io: unset
          ? null
          : { state: 'running', format: f.essence === 'video' ? f.format : null, frames: p / 900, packets: p, lost: 0, unrecovered: 0, legs: [{ packets: p, lost: 0 }, { packets: oneLeg ? 0 : p, lost: 0 }] },
      };
    }),
    io: { active: true, problem: null },
    revision: String(srv.rev),
    sources: [],
  };
}

function capacity(): Capacity {
  const r = run();
  const n = srv.config.network;
  const port = (k: 1 | 2) => ({
    n: k,
    iface: k === 1 ? n.media1 : n.media2,
    speed: 25000,
    up: true,
    planned: { rx: 4560, tx: 4120 },
    used: { rx: k === 2 ? 3420 : 4560, tx: 4120 },
    measured: r.mtl ? { rx: k === 2 ? 3405 : 4548, tx: 4111 } : null,
    queues: r.mtl ? { open: { rx: 16, tx: 16 }, needed: { rx: 12, tx: 12 }, card: { rx: 63, tx: 63 }, receiversLeft: 1, sendersLeft: 1, restart: false } : null,
  });
  return {
    redundant: n.mediaMode !== 'separate',
    house: '1080i50',
    headroom: 0.8,
    ports: r.io === 'off' ? [] : n.mediaMode === 'separate' ? [port(1), port(2)] : [port(1), port(2)],
    formats: [
      { name: '1080i50', mbps: 1140, rx: 13, tx: 13 },
      { name: '1080p50', mbps: 2280, rx: 6, tx: 6 },
      { name: '2160p50', mbps: 9120, rx: 1, tx: 1 },
    ],
  };
}

serve((method, url, body) => {
  const path = url.split('?')[0];
  if (path === '/api/hardware' && method === 'GET') return snapshot();
  if (path === '/api/hardware' && method === 'PUT') {
    const was = JSON.stringify([srv.config.network, srv.config.ptp]);
    srv.config = clone(body as HwConfig);
    srv.rev++;
    if (JSON.stringify([srv.config.network, srv.config.ptp]) !== was) srv.settleUntil = Date.now() + 6000;
    return {};
  }
  if (path === '/api/hardware/switch') return {};
  if (path === '/api/hardware/flows') return flowsState();
  if (path === '/api/hardware/flows/levels') return { levels: Object.fromEntries(srv.config.flows.filter((f) => f.essence === 'audio').map((f) => [f.id, Array.from({ length: 8 }, (_, i) => -18 - i - Math.random() * 6)])) };
  if (path === '/api/hardware/nmos') return { running: run().mtl && !!srv.config.nmos?.enabled, url: 'http://192.168.1.40:3212/x-nmos/', links: {} };
  if (path === '/api/hardware/ports') return capacity();
  if (path === '/api/hardware/ptp/history') return { samples: history() };
  if (path === '/api/hardware/clock') {
    const r = run();
    const s = history().slice(-1)[0];
    return {
      ptp: {
        running: !!r.by,
        locked: r.locked,
        domain: srv.config.ptp.domain,
        portState: !r.by ? null : r.locked ? 'SLAVE' : r.heard ? 'UNCALIBRATED' : 'LISTENING',
        grandmaster: r.locked || (r.settling && r.heard) ? GM : null,
        offsetNs: s?.offsetNs ?? null,
        jitterNs: r.locked ? 14 : null,
        pathDelayNs: s?.pathDelayNs ?? null,
        setsClock: r.locked,
      },
    };
  }
  if (path === '/api/destinations')
    return {
      destinations: ['pgm', 'clean', 'mv1'].map((g) => {
        const f = srv.config.flows.find((x) => x.group === g)!;
        return { id: `2110:${g}`, kind: '2110', name: f.name, plugin: f.plugin ?? '', channel: g, channelName: g === 'pgm' ? 'PGM' : g === 'clean' ? 'Clean' : 'Multiview 1', source: '', enabled: true, audioOnly: false, used: true, fit: [f.plugin ?? ''], preview: '', detail: f.format ?? '', tag: '', sending: run().mtl };
      }),
      plugins: APPS.map((x) => ({ ...x, feeds: true })),
      channels: [],
      sources: [],
    };
  return undefined;
});

const HUES: Record<string, [number, string]> = { 'cam1-v': [205, 'CAM 1'], 'cam2-v': [280, 'CAM 2'], 'replay-v': [140, 'REPLAY A'], 'pgm-v': [20, 'PGM'], 'clean-v': [190, 'CLEAN'], 'mv1-v': [240, 'MV 1'] };
picture((p) => {
  const id = decodeURIComponent(p.split('/')[4] ?? '');
  const h = HUES[id];
  return h && run().mtl ? { hue: h[0], label: h[1] } : null;
});

// ---------- Les rôles des ports du 2110 (Matériel › Réseau › Interfaces, RolesCard) ----------
function speed(mb?: number | null) {
  if (!mb) return '—';
  return mb >= 1000 ? `${mb / 1000} Gb/s` : `${mb} Mb/s`;
}

/** L'état d'un port : son lien et sa vitesse, son adresse dessous (NicState). */
function NicState({ n }: { n: Nic }) {
  return (
    <span className="core-nic-state">
      <State tone={n.up ? 'ok' : n.up === false ? 'bad' : undefined}>{n.up === false ? t('No link') : speed(n.speed)}</State>
      <span className="st-muted st-mono">{n.ipv4[0] ?? t('no address')}</span>
    </span>
  );
}

type RoleKey = 'media1' | 'media2' | 'ptp';

function RolesTile({ nics, cfg, locked }: { nics: Nic[]; cfg: HwConfig; locked: boolean }) {
  const n = cfg.network;
  const redundant = n.mediaMode !== 'separate';
  const dpdk = n.mediaIo === 'dpdk';
  const media = [n.media1, n.media2];
  const usable = nics.filter((x) => x.kind !== 'virtual' || x.ipv4.length > 0);
  const options = (k: RoleKey): DropOption<string>[] => [
    { value: '', label: t('None') },
    ...usable.map((x) => ({
      value: x.name,
      label: x.name,
      note:
        k === 'ptp'
          ? dpdk && media.includes(x.name)
            ? 'MTL (DPDK)'
            : [x.model ?? '', x.phc ? `/dev/${x.phc}` : t('no hardware clock: less precise')].filter(Boolean).join(' · ')
          : [x.model ?? (x.onboard ? t('motherboard') : ''), x.ipv4[0], x.speed ? speed(x.speed) : ''].filter(Boolean).join(' · '),
    })),
  ];
  const set = (k: RoleKey, val: string) =>
    editHw((x) => {
      const m = x.network as Record<RoleKey, string>;
      m[k] = val;
      if (val && k === 'media1' && m.media2 === val) m.media2 = '';
      if (val && k === 'media2' && m.media1 === val) m.media1 = '';
    });
  const mk = useHwMark();
  const rows: { k: RoleKey; label: string }[] = [
    { k: 'media1', label: redundant ? t('ST 2110 red') : t('Media 1') },
    { k: 'media2', label: redundant ? t('ST 2110 blue') : t('Media 2') },
    { k: 'ptp', label: 'PTP' },
  ];
  return (
    <Tile icon={<NetIcon size={15} />} title={t('Roles of the ports')} span={4}>
      <div className="core-roles">
        {rows.map((r) => {
          const name = (n as Record<RoleKey, string>)[r.k];
          const nic = nics.find((x) => x.name === name);
          const mtl = r.k === 'ptp' && dpdk && media.includes(name);
          return (
            <div key={r.k} className="core-role">
              <Field label={r.label} changed={mk(['network', r.k])}>
                <Dropdown value={name ?? ''} options={options(r.k)} onChange={(val) => set(r.k, val)} />
              </Field>
              {!name ? (
                <State>{t('Not given')}</State>
              ) : mtl ? (
                <span className="core-nic-state">
                  <State tone={locked ? 'ok' : 'warn'}>MTL (DPDK)</State>
                  <span className="st-muted st-mono">{(name === n.media1 ? n.media1Address : n.media2Address) || t('no address')}</span>
                </span>
              ) : nic ? (
                <NicState n={nic} />
              ) : (
                <State tone="bad">{t('Not on this server')}</State>
              )}
              {r.k === 'ptp' && !mtl && nic && !nic.phc && <span className="st-muted core-role-note">{t('no hardware clock: less precise')}</span>}
            </div>
          );
        })}
      </div>
    </Tile>
  );
}

// ---------- Le PTP (Réglages › Matériel › Synchro, onglet PTP : PtpChart, État, PtpForm) ----------
interface ClockPoll {
  ptp: { running: boolean; locked: boolean; domain: number; portState?: string | null; grandmaster?: string | null; offsetNs?: number | null; jitterNs?: number | null; pathDelayNs?: number | null; setsClock: boolean };
}

function nice(x: number): number {
  const p = 10 ** Math.floor(Math.log10(x));
  return ([1, 2, 5, 10].find((m) => m * p >= x) ?? 10) * p;
}
const GUIDES = [
  { ns: 100, label: '±100 ns', kind: 'fine' },
  { ns: 1000, label: '±1 µs · ST 2110', kind: 'norm' },
  { ns: 10000, label: '±10 µs', kind: 'limit' },
] as const;
const H = 190;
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

function PtpChart({ samples }: { samples: Sample[] }) {
  const [wrap, W] = useWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const box = useRef<SVGSVGElement>(null);
  const n = samples.length;
  const offs = samples.map((s) => s.offsetNs ?? null);
  const worst = Math.max(150, ...offs.filter((x): x is number => x != null).map(Math.abs));
  const top = nice(worst * 1.15);
  const x = (i: number) => PAD.l + (n <= 1 ? 0 : (i / (n - 1)) * (W - PAD.l - PAD.r));
  const y = (val: number) => PAD.t + (1 - (Math.max(-top, Math.min(top, val)) + top) / (2 * top)) * (H - PAD.t - PAD.b);
  let d = '';
  offs.forEach((val, i) => {
    if (val == null) return;
    d += `${i && offs[i - 1] != null ? 'L' : 'M'}${x(i).toFixed(1)},${y(val).toFixed(1)}`;
  });
  const move = (e: React.PointerEvent) => {
    const r = box.current?.getBoundingClientRect();
    if (!r || n < 2) return;
    const px = ((e.clientX - r.left) / r.width) * W;
    setHover(Math.max(0, Math.min(n - 1, Math.round(((px - PAD.l) / (W - PAD.l - PAD.r)) * (n - 1)))));
  };
  const norm = Math.min(1000, top);
  const guides = GUIDES.map((g) => ({ ...g, label: g.kind === 'limit' ? t('±10 µs · lock limit') : g.label }));
  const span = n > 1 ? Math.round((samples[n - 1].t - samples[0].t) / 60000) : 0;
  return (
    <div className="core-chart core-ptp-chart" ref={wrap}>
      <div className="core-chart-head">
        <span>{t('Offset from the grandmaster')}</span>
        {span > 0 && <span className="st-muted">{t('last {n} min', { n: String(span) })}</span>}
      </div>
      <svg ref={box} viewBox={`0 0 ${W} ${H}`} onPointerMove={move} onPointerLeave={() => setHover(null)} role="img" aria-label={t('Offset from the grandmaster')}>
        <rect x={PAD.l} width={W - PAD.l - PAD.r} y={y(norm)} height={y(-norm) - y(norm)} className="core-ptp-zone" />
        {[top, 0, -top].map((val) => (
          <g key={val}>
            <line x1={PAD.l} x2={W - PAD.r} y1={y(val)} y2={y(val)} className={val === 0 ? 'core-ptp-zero' : 'core-chart-grid'} />
            <text x={PAD.l - 6} y={y(val) + 3} textAnchor="end" className="core-chart-tick">
              {val === 0 ? '0' : fmtNs(val, true)}
            </text>
          </g>
        ))}
        {guides
          .filter((g) => g.ns < top)
          .map((g) =>
            [g.ns, -g.ns].map((val) => (
              <g key={val}>
                <line x1={PAD.l} x2={W - PAD.r} y1={y(val)} y2={y(val)} className={`core-ptp-guide ${g.kind}`} />
                {val > 0 && (
                  <text x={W - PAD.r - 4} y={y(val) - 4} textAnchor="end" className="core-ptp-guide-label">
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

function DelayStrip({ samples, W }: { samples: Sample[]; W: number }) {
  const vals = samples.map((s) => s.pathDelayNs).filter((x): x is number => x != null);
  if (vals.length < 2) return null;
  const lo = Math.min(...vals);
  const hi = Math.max(...vals);
  const pad = Math.max(20, (hi - lo) * 0.2);
  const [a0, b0] = [lo - pad, hi + pad];
  const h = 44;
  const n = samples.length;
  const x = (i: number) => PAD.l + (n <= 1 ? 0 : (i / (n - 1)) * (W - PAD.l - PAD.r));
  const y = (val: number) => 4 + (1 - (val - a0) / (b0 - a0)) * (h - 8);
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

const INTERVALS = [-7, -6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4].map((x) => ({
  value: String(x),
  label: x >= 0 ? `${2 ** x} s` : `1/${2 ** -x} s`,
  sub: x >= 0 ? (x === 0 ? t('one a second') : t('one every {n} s', { n: String(2 ** x) })) : t('{n} a second', { n: String(2 ** -x) }),
}));
const PROFILES: { id: string; label: string; v: Omit<PtpSettings, 'taiOffset' | 'timestamping' | 'minorVersion'> }[] = [
  { id: 'st2059', label: 'SMPTE ST 2059-2', v: { domain: 127, transport: 'udpv4', delay: 'e2e', logAnnounce: -2, logSync: -3, logDelayReq: -3, announceTimeout: 3 } },
  { id: 'aes67', label: 'AES67', v: { domain: 0, transport: 'udpv4', delay: 'e2e', logAnnounce: 1, logSync: -3, logDelayReq: 0, announceTimeout: 3 } },
  { id: 'default', label: 'IEEE 1588', v: { domain: 0, transport: 'udpv4', delay: 'e2e', logAnnounce: 1, logSync: 0, logDelayReq: 0, announceTimeout: 3 } },
];
function profileOf(p: PtpSettings): string {
  return PROFILES.find((x) => (Object.keys(x.v) as (keyof typeof x.v)[]).every((k) => x.v[k] === p[k]))?.id ?? 'custom';
}

function PtpForm({ p, phc }: { p: PtpSettings; phc: boolean }) {
  const profile = profileOf(p);
  const set = (f: (x: PtpSettings) => void) => editHw((x) => void f(x.ptp));
  const mk = useHwMark();
  const ch = (k: keyof PtpSettings, opts?: { value: string; label: React.ReactNode }[]) => mk(['ptp', k], opts && ((val) => String(opts.find((o) => o.value === String(val))?.label ?? val)));
  const interval = (label: React.ReactNode, val: number, put: (x: PtpSettings, val: number) => void, k: keyof PtpSettings) => (
    <Field label={label} changed={ch(k, INTERVALS)}>
      <Dropdown value={String(val)} options={INTERVALS} onChange={(s) => set((x) => put(x, Number(s)))} />
    </Field>
  );
  return (
    <div className="core-clock-form">
      <Field label={t('Profile')} group>
        <Segmented<string>
          className="core-seg-full"
          value={profile}
          options={[...PROFILES.map((x) => ({ value: x.id, label: x.label })), { value: 'custom', label: t('Custom') }]}
          onChange={(val) => {
            const pr = PROFILES.find((x) => x.id === val);
            if (pr) set((x) => Object.assign(x, pr.v));
          }}
        />
      </Field>
      <div className="core-clock-grid">
        <Field label={t('Domain')} group changed={ch('domain')}>
          <NumberField value={p.domain} min={0} max={127} onChange={(val) => set((x) => void (x.domain = Math.round(val)))} />
        </Field>
        <Field label={t('PTP version')} group changed={ch('minorVersion')}>
          <Segmented<string>
            className="core-seg-full"
            value={String(p.minorVersion ?? 0)}
            options={[
              { value: '0', label: '2.0 (1588-2008)' },
              { value: '1', label: '2.1 (1588-2019)' },
            ]}
            onChange={(val) => set((x) => void (x.minorVersion = Number(val)))}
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
            onChange={(val) => set((x) => void (x.transport = val))}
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
            onChange={(val) => set((x) => void (x.delay = val))}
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
            onChange={(val) => set((x) => void (x.timestamping = val))}
          />
        </Field>
        {interval(t('Announce interval'), p.logAnnounce, (x, val) => (x.logAnnounce = val), 'logAnnounce')}
        <Field label={t('Missed announces')} group changed={ch('announceTimeout')}>
          <NumberField value={p.announceTimeout} min={2} max={10} onChange={(val) => set((x) => void (x.announceTimeout = Math.round(val)))} />
        </Field>
        {interval(t('Sync interval'), p.logSync, (x, val) => (x.logSync = val), 'logSync')}
        {interval(t('Delay request interval'), p.logDelayReq, (x, val) => (x.logDelayReq = val), 'logDelayReq')}
        <Field label="TAI − UTC (s)" group changed={ch('taiOffset')}>
          <NumberField value={p.taiOffset} min={0} max={100} onChange={(val) => set((x) => void (x.taiOffset = Math.round(val)))} />
        </Field>
      </div>
    </div>
  );
}

// ---------- L'onglet Réglages ----------
function Reglages() {
  const hw = useHardware();
  const cap = usePoll<Capacity>('/api/hardware/ports', 1000);
  const nmos = usePoll<NmosStatus>('/api/hardware/nmos', 5000);
  const clock = usePoll<ClockPoll>('/api/hardware/clock', 1000);
  const hist = usePoll<{ samples: Sample[] }>('/api/hardware/ptp/history', 1000);
  const flows = usePoll<{ io?: { problem?: string | null } }>('/api/hardware/flows', 2000);
  const io = hw?.[1].network.mediaIo;
  // En DPDK, une adresse vide prend celle que Linux donne au port.
  const before = useRef(io);
  useEffect(() => {
    if (io === 'dpdk' && before.current && before.current !== 'dpdk')
      editHw((x) => {
        const n = x.network;
        const ip = (name: string) => hw?.[0].nics.find((y) => y.name === name)?.ipv4[0] ?? '';
        if (!n.media1Address) n.media1Address = ip(n.media1);
        if (!n.media2Address) n.media2Address = ip(n.media2);
      });
    before.current = io;
  }, [io]);
  if (!hw) return null;
  const [snap, draft] = hw;
  const ins = new Set(draft.flows.filter((f) => f.direction === 'input').map((f) => f.group || f.id)).size;
  const outs = new Set(draft.flows.filter((f) => f.direction === 'output' && !f.unused).map((f) => f.group || f.id)).size;
  const ptp = clock?.ptp;
  const samples = hist?.samples ?? [];
  const n = snap.config.network;
  const mtl = n.mediaIo === 'dpdk' && (n.ptp === n.media1 || n.ptp === n.media2);
  const ptpNic = snap.nics.find((x) => x.name === n.ptp);
  const follow = ptp ? ptp.locked ? <State tone="ok">{t('Locked')}</State> : ptp.running ? <State tone="warn">{ptp.portState ?? t('Not locked')}</State> : <State>{t('Not running')}</State> : null;
  const last = samples.length ? samples[samples.length - 1] : null;
  return (
    <>
      <FlowHead kind="st2110" tab="reglages" counts={{ receivers: ins, senders: outs }} />
      {flows?.io?.problem && <p className="core-warn">{friendly(flows.io.problem)}</p>}
      <div className="core-bento">
        <RolesTile nics={snap.nics} cfg={draft} locked={!!ptp?.locked} />
      </div>
      <St2110Settings snap={snap} draft={draft} cap={cap} nmos={nmos} />
      <Bento>
        <Tile icon={<Activity size={15} />} title={t('Live follow-up')} span={4} right={follow}>
          {samples.some((s) => s.offsetNs != null) ? <PtpChart samples={samples} /> : <p className="st-muted core-note">{t('The graph starts once PTP is set up.')}</p>}
        </Tile>
        <Tile icon={<NetIcon size={15} />} title={t('State')} span={2}>
          <div className="core-lines">
            <Kv label={t('Interface')}>{n.ptp ? (mtl ? `${n.ptp} · DPDK` : `${n.ptp}${ptpNic?.phc ? ` · /dev/${ptpNic.phc}` : ` · ${t('no hardware clock')}`}`) : null}</Kv>
            <Kv label="PTP">{!ptp?.running ? null : mtl ? 'MTL (DPDK)' : 'ptp4l (Noyau)'}</Kv>
            <Kv label={t('PTP version')}>{draft.ptp.minorVersion === 1 ? '2.1 (IEEE 1588-2019)' : '2.0 (IEEE 1588-2008)'}</Kv>
            <Kv label={t('Port state')}>{ptp?.portState}</Kv>
            <Kv label={t('Grandmaster')}>{ptp?.grandmaster}</Kv>
            <Kv label={t('Offset')}>{ptp?.running ? fmtNs(last?.offsetNs ?? ptp.offsetNs, true) : null}</Kv>
            <Kv label={t('Jitter')}>{ptp?.jitterNs != null ? `± ${fmtNs(ptp.jitterNs)}` : null}</Kv>
            <Kv label={t('Path delay')}>{ptp?.running ? fmtNs(ptp.pathDelayNs) : null}</Kv>
            <Kv label={t('Sets the server time')}>{!ptp?.setsClock ? t('no') : mtl ? 'oui (PHC2SYS de MTL)' : t('yes (chrony follows the card clock)')}</Kv>
          </div>
        </Tile>
        <Tile icon={<Settings2 size={15} />} title={t('PTP settings')} span={2}>
          <PtpForm p={draft.ptp} phc={mtl || !!ptpNic?.phc} />
        </Tile>
      </Bento>
    </>
  );
}

// ---------- L'appli ----------
startWorld(WORLDS[0]);
useMockPath.setState({ path: '/reglages/flux/st2110/reglages' });

function App() {
  const path = useMockPath((s) => s.path);
  const [w, setW] = useState(WORLDS[0].id);
  const [tab, setTab] = useState('reglages');
  useEffect(() => {
    const m = /^\/reglages\/flux\/st2110\/(receivers|senders|reglages)$/.exec(path);
    if (m) setTab(m[1]);
  }, [path]);
  noteAt(`/reglages/flux/st2110/${tab}`, tab === 'reglages' ? '/reglages/flux/st2110' : `/reglages/flux/st2110/${tab}`);
  const pick = (id: string) => {
    startWorld(WORLDS.find((x) => x.id === id)!);
    usePendingStore.setState({ list: [] });
    void loadHw();
    setW(id);
  };
  return (
    <Shell flow="st2110" worlds={WORLDS} world={w} onWorld={pick}>
      <div key={`${w}/${tab}`} style={{ display: 'contents' }}>
        {tab === 'receivers' && <St2110Page only="input" />}
        {tab === 'senders' && <St2110Page only="output" />}
        {tab === 'reglages' && <Reglages />}
      </div>
    </Shell>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
