// Maquette : Système › Réseau refaite. Quatre onglets (Interfaces, ST 2110, NDI, NMOS) ; les rôles des
// ports et l'adresse se règlent dans la ligne de chaque port, une seule fois ; en DPDK, l'état du port
// vient de MTL. La page est dans reseau-page.tsx ; ici, le faux serveur, la coque et le choix discret
// de la situation montrée (DPDK, Noyau, 2022-7).
// Construite par docs/maquettes/build-reseau.mjs en un seul fichier : docs/maquettes/reseau.html.
import { APPS, clone, noteAt, serve, useMockPath } from './core-mock';
import { StrictMode, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, BellRing, BrainCircuit, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort, FileCog, FlaskConical, Gauge, Globe, Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard,
  LayoutGrid, LogIn, LogOut, Mail, Moon, Newspaper, ScrollText, Server as ServersIcon, Settings as SettingsIcon, Sun, ToggleRight, UserRound, Users as UsersIcon, Waypoints,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { ContextMenuHost, DialogHost, Dropdown, NavItem, NavSection, ServerClock, SidePage, Toasts, TopBar, setTheme, t } from '@strata/ui';
import { appIcon } from '../src/icons';
import { PendingButtons } from '../src/changes/Pending';
import { usePendingAt, usePendingStore } from '../src/changes/store';
import { FLOW_ICON } from '../src/settings/FlowHead';
import { loadHw, type Capacity, type HwConfig, type Nic } from '../src/settings/hardware/store';
import { NetworkPage, type Ifaces } from './reseau-page';

// ---------- Le faux serveur ----------
const A = 'enp1s0f0np0';
const B = 'enp1s0f1np1';
const MGMT = 'enp6s18';

const NICS: Nic[] = [
  { name: A, ipv4: [], mtu: 1500, speed: 25000, up: true, kind: 'ethernet', model: 'Intel E810', pci: '0000:01:00', port: 1, onboard: false, connector: 'sfp', phc: 'ptp1' },
  { name: B, ipv4: [], mtu: 1500, speed: null, up: false, kind: 'ethernet', model: 'Intel E810', pci: '0000:01:00', port: 2, onboard: false, connector: 'sfp', phc: 'ptp2' },
  { name: MGMT, ipv4: [], mtu: 1500, speed: 1000, up: true, kind: 'ethernet', model: null, onboard: true, connector: 'rj45', phc: null },
];

type Io = NonNullable<HwConfig['network']['mediaIo']>;
interface World {
  id: string;
  label: string;
  io: Io;
  /** 2022-7 : A et B, B relié. */
  b: boolean;
}
const WORLDS: World[] = [
  { id: 'dpdk', label: 'DPDK', io: 'dpdk', b: false },
  { id: 'kernel', label: 'Noyau', io: 'kernel', b: false },
  { id: '2022-7', label: '2022-7', io: 'dpdk', b: true },
];

type Config = HwConfig & { ifaces: Ifaces };

function configOf(w: World): Config {
  return {
    cards: [],
    network: { management: MGMT, ndi: '', media1: A, media2: w.b ? B : '', ptp: A, mediaMode: w.b ? 'redundant' : 'separate', mediaIo: w.io, media1Address: '', media2Address: '' },
    ndi: { discovery: '', machine: '' },
    flows: [],
    ptp: { domain: 127, taiOffset: 37, transport: 'udpv4', delay: 'e2e', logAnnounce: -2, logSync: -3, logDelayReq: -3, announceTimeout: 3, timestamping: 'auto', minorVersion: 0 },
    clock: { source: 'ptp', ntpServers: [], house: { rate: '25', offset: 'local', fixedMinutes: 0, dropFrame: false, dailyJam: '00:00' } },
    nmos: { enabled: true, port: 3212, interface: '', allowed: [], origins: [] },
    ifaces: {
      [A]: { mode: 'static', address: '10.1.1.200/24', gateway: '', dns: [], mtu: 1500 },
      [B]: w.b ? { mode: 'static', address: '10.1.2.200/24', gateway: '', dns: [], mtu: 1500 } : { mode: 'system', address: '', gateway: '', dns: [], mtu: null },
      [MGMT]: { mode: 'static', address: '10.40.100.106/24', gateway: '10.40.100.1', dns: ['10.40.100.1'], mtu: 1500 },
    },
  };
}

const srv = { w: WORLDS[0], config: configOf(WORLDS[0]), rev: 1 };

function startWorld(w: World) {
  srv.w = w;
  srv.config = configOf(w);
  srv.rev++;
}

const media = () => [srv.config.network.media1, srv.config.network.media2].filter(Boolean);
const dpdk = () => srv.config.network.mediaIo === 'dpdk';

function snapshot() {
  // Ce que Linux voit : en DPDK, les ports média lui échappent (ni adresse, ni lien).
  const nics = NICS.map((x) => {
    const set = srv.config.ifaces[x.name];
    const up = x.name === B ? srv.w.b : x.up;
    if (dpdk() && media().includes(x.name)) return { ...x, ipv4: [], up: null, speed: null };
    return { ...x, up, speed: up ? (x.name === MGMT ? 1000 : 25000) : null, ipv4: set?.address && set.mode !== 'system' ? [set.address] : x.name === B ? [] : x.ipv4, mtu: set?.mtu ?? x.mtu };
  });
  return { config: clone(srv.config), revision: String(srv.rev), decklink: { built: true, driver: true, fake: false, cards: [] }, models: [], nics, ndi: { path: '/usr/lib/libndi.so.6', version: '6.1.1' } };
}

function capacity(): Capacity {
  const n = srv.config.network;
  const io = n.mediaIo ?? 'off';
  const port = (k: 1 | 2) => ({
    n: k,
    iface: k === 1 ? n.media1 : n.media2,
    speed: 25000,
    up: k === 1 || srv.w.b,
    planned: { rx: 3300, tx: 3400 },
    used: { rx: k === 1 ? 3312 : 3305, tx: 3396 },
    measured: { rx: k === 1 ? 3312 : 3305, tx: 3396 },
    queues: { open: { rx: 16, tx: 16 }, needed: { rx: 6, tx: 6 }, card: { rx: 63, tx: 63 }, receiversLeft: 10, sendersLeft: 10, restart: false },
  });
  return {
    redundant: n.mediaMode !== 'separate',
    house: '1080i50',
    headroom: 0.8,
    ports: io === 'off' ? [] : [port(1), ...(n.media2 ? [port(2)] : [])],
    formats: [
      { name: '1080i50', mbps: 1140, rx: 14, tx: 14 },
      { name: '1080p50', mbps: 2280, rx: 7, tx: 7 },
      { name: '2160p50', mbps: 9120, rx: 1, tx: 1 },
    ],
  };
}

/** Le débit de chaque interface vue par Linux (Mb/s) ; les ports média en DPDK : par MTL (capacity). */
function traffic() {
  const kernelMedia = !dpdk() && srv.config.network.mediaIo !== 'off';
  return {
    [MGMT]: { rx: 18 + Math.random() * 4, tx: 6 + Math.random() * 2 },
    [A]: kernelMedia ? { rx: 3312, tx: 3396 } : { rx: 0, tx: 0 },
    [B]: { rx: 0, tx: 0 },
  };
}

serve((method, url, body) => {
  const path = url.split('?')[0];
  if (path === '/api/hardware' && method === 'GET') return snapshot();
  if (path === '/api/hardware' && method === 'PUT') {
    srv.config = clone(body as Config);
    srv.rev++;
    return {};
  }
  if (path === '/api/hardware/switch') {
    const b = body as { kind: string; on: boolean };
    if (b.kind === 'nmos' && srv.config.nmos) srv.config.nmos.enabled = b.on;
    srv.rev++;
    return {};
  }
  if (path === '/api/hardware/ports') return capacity();
  if (path === '/api/hardware/traffic') return traffic();
  if (path === '/api/hardware/nmos') return { running: !!srv.config.nmos?.enabled && srv.config.network.mediaIo !== 'off', url: 'http://10.40.100.106:3212/x-nmos/', links: {} };
  if (path === '/api/hardware/ip') return { interfaces: [], pendingUntil: null, reverted: false, error: null, defaultRoute: MGMT };
  if (path === '/api/hardware/clock') return { ptp: { locked: true } };
  return undefined;
});

// ---------- La coque (le menu des réglages tel qu'il est : Réseau sous Système) ----------
function Nav() {
  const at = usePendingAt();
  const go = () => {};
  const P = (x: string) => at(`/reglages/${x}`);
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Operation')} />
        <NavItem icon={Waypoints} label={t('Routing')} onClick={go} />
        <NavItem icon={LogIn} label={t('Inputs')} onClick={go} />
        <NavItem icon={LogOut} label={t('Outputs')} onClick={go} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={BellRing} label={t('Alerts')} onClick={go} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={Mail} label={t('Notifications')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={UserRound} label={t('Users')} onClick={go} />
        <NavItem icon={UsersIcon} label={t('Groups')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} pending={P('reseau')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} on onClick={go} pending={P('reseau')} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
        <NavItem icon={FLOW_ICON.sdi} label={t('Video cards')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={FileCog} label={t('Encoding profiles')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label={t('AI')} onClick={go} />
        <NavItem icon={Gauge} label={t('Capacities')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Cluster')} onClick={go} />
      </div>
    </>
  );
}

useMockPath.setState({ path: '/reglages/reseau' });
noteAt('/reglages/reseau');

function App() {
  const [w, setW] = useState(WORLDS[0].id);
  const [dark, setDark] = useState(true);
  const pick = (id: string) => {
    startWorld(WORLDS.find((x) => x.id === id)!);
    usePendingStore.setState({ list: [] });
    void loadHw();
    setW(id);
  };
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette">
              <FlaskConical size={13} />
              <Dropdown value={w} options={WORLDS.map((x) => ({ value: x.id, label: x.label }))} onChange={pick} />
            </span>
            <PendingButtons apps={Object.fromEntries(APPS.map((a) => [a.id, a.name]))} />
            <ServerClock name="strata" />
            <button
              type="button"
              className="st-help"
              title={t('Theme')}
              onClick={() => {
                setTheme(dark ? 'light' : 'dark');
                setDark(!dark);
              }}
            >
              {dark ? <Sun size={17} /> : <Moon size={17} />}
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
        <SidePage className="core-settings" nav={<Nav />}>
          <NetworkPage key={w} />
        </SidePage>
      </div>
      <DialogHost />
      <ContextMenuHost />
      <Toasts />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
