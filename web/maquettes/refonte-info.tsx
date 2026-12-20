// Maquette « refonte » : la Vue d'ensemble (de l'information, chaque carte mène à sa page) et la page
// Mises à jour (le Core, le système, les plugins, l'historique).
import { type ReactNode } from 'react';
import {
  Activity, ArrowRight, BellRing, ChevronRight, CircleArrowUp, Clock, Cpu, Database, Download, FileArchive, Gpu as GpuIcon, History, MemoryStick, Network, Package, RefreshCw, RotateCw, ScrollText, Search,
  Server as ServerIcon, Upload,
} from 'lucide-react';
import { Banner, Button, IconButton, Switch, Table, Tag, confirmDialog, formatBytes, formatDateTime, formatNumber, t, timeAgo, toast } from '@strata/ui';
import { appIcon } from '../src/icons';
import { Bento, Tile } from '../src/settings/Bento';
import { Spark } from '../src/settings/health/Spark';
import { Row, State } from '../src/settings/Rows';
import { PageHero } from '../src/settings/PageHero';
import { APPS, appOf, go, history, note, pendingUpdates, useTick, useUpd, whenSaved, wobble, type HistLine, type SysFiles } from './refonte-data';

// ---------- Petits morceaux ----------
const num = (v: number, d: number) => formatNumber(v, undefined, d);
const pct = (v: number) => `${Math.round(v)} %`;
const cores = (v: number) => `${formatNumber(v, 1)} cœurs`;
export function bits(v: number): string {
  const [d, u] = v >= 1e9 ? [1e9, 'Gb/s'] : v >= 1e6 ? [1e6, 'Mb/s'] : v >= 1e3 ? [1e3, 'kb/s'] : [1, 'b/s'];
  return `${num(v / d, v / d < 10 ? 1 : 0)} ${u}`;
}
const GB = 1024 ** 3;
const TB = 1024 ** 4;

function Meter({ value, mini }: { value: number; mini?: boolean }) {
  const tone = value >= 95 ? 'bad' : value >= 80 ? 'warn' : '';
  return (
    <span className={`core-meter ${tone} ${mini ? 'mini' : ''}`}>
      <i style={{ width: `${Math.min(100, Math.max(0, value))}%` }} />
    </span>
  );
}

/** Une carte qui mène à sa page (toute la carte : un lien ; › en haut à droite). */
function LinkTile({ to, icon, title, right, span = 1, className, flush, children }: { to: string; icon: ReactNode; title: string; right?: ReactNode; span?: number; className?: string; flush?: boolean; children: ReactNode }) {
  const open = () => go(to);
  return (
    <section
      className={`st-card core-tile rf-go${className ? ` ${className}` : ''}`}
      style={{ gridColumn: `span ${span}` }}
      role="link"
      tabIndex={0}
      aria-label={title}
      onClick={open}
      onKeyDown={(e) => e.key === 'Enter' && open()}
    >
      <header>
        {icon}
        <h2>{title}</h2>
        {right}
        <ChevronRight size={15} className="rf-chev" />
      </header>
      <div className={`core-tile-body${flush ? ' flush' : ''}`}>{children}</div>
    </section>
  );
}

/** Un bloc du haut : la valeur, sa jauge, ses lignes, sa courbe (celui de Resources.tsx), en lien. */
function Block({ to, icon, title, value, of, use, lines, spark, span }: { to: string; icon: ReactNode; title: string; value: string; of?: string; use?: number; lines: [string, ReactNode][]; spark: ReactNode; span?: number }) {
  return (
    <LinkTile to={to} icon={icon} title={title} className="core-ov-block" span={span}>
      <div className="core-ov-big">
        {value} {of && <small>{of}</small>}
      </div>
      {use !== undefined && (
        <span className="core-ov-meter">
          <Meter value={use} />
        </span>
      )}
      {lines.map(([k, v]) => (
        <div key={k} className="core-ov-kv">
          <span>{k}</span>
          <b>{v}</b>
        </div>
      ))}
      {spark}
    </LinkTile>
  );
}

const ACCENT = 'var(--accent)';
const spark = (values: number[], max?: number) => <Spark max={max} series={[{ color: ACCENT, values }]} />;

// ---------- Vue d'ensemble ----------
interface Nic {
  name: string;
  model: string;
  roles: string[];
  link: number | 'dpdk' | null;
  addr: string;
  rx: number;
  tx: number;
  cap: number;
}
const NICS = (): Nic[] => [
  { name: 'eno1', model: 'Carte mère', roles: [t('Management')], link: 1000, addr: '10.20.1.15', rx: 12e6, tx: 48e6, cap: 1e9 },
  { name: 'ens1f0', model: 'Intel E810-XXV', roles: [t('ST 2110 red'), 'PTP'], link: 'dpdk', addr: '192.168.110.15', rx: 4.2e9, tx: 2.9e9, cap: 25e9 },
  { name: 'ens1f1', model: 'Intel E810-XXV', roles: [t('ST 2110 blue')], link: 'dpdk', addr: '192.168.120.15', rx: 4.2e9, tx: 2.9e9, cap: 25e9 },
  { name: 'ens2f0', model: 'ConnectX-6 Lx', roles: ['NDI'], link: 25000, addr: '10.30.0.15', rx: 1.1e9, tx: 640e6, cap: 25e9 },
  { name: 'ens2f1', model: 'ConnectX-6 Lx', roles: [], link: null, addr: '—', rx: 0, tx: 0, cap: 25e9 },
];

const ALERTS = [
  { tone: 'bad' as const, text: 'SDI 3 · pas de signal', to: 'entrees', at: Date.now() - 4 * 60 * 1000 },
  { tone: 'warn' as const, text: 'Stockage local · 82 % plein', to: 'stockage', at: Date.now() - 38 * 60 * 1000 },
  { tone: 'warn' as const, text: 'Restream · arrêté', to: 'app:restream', at: Date.now() - 3 * 3600 * 1000 },
];

/** Ce que prend chaque programme : les plugins (leur logo), le Core, le système. */
const USES = [
  { id: 'livecut', cores: 6.8, mem: 18.4 * GB, gpu: [22, 3.1 * GB], codec: [34, 0], io: [410e6, 85e6] },
  { id: 'recplay', cores: 3.9, mem: 9.2 * GB, gpu: [8, 1.2 * GB], codec: [12, 18], io: [120e6, 240e6] },
  { id: 'core', cores: 2.4, mem: 3.1 * GB, gpu: null, codec: null, io: [2e6, 4e6] },
  { id: 'graphics', cores: 1.8, mem: 4.6 * GB, gpu: [16, 2.4 * GB], codec: null, io: [0, 0] },
  { id: 'multiview', cores: 1.2, mem: 2.2 * GB, gpu: [6, 0.8 * GB], codec: [0, 22], io: [0, 0] },
  { id: 'call', cores: 0.6, mem: 0.9 * GB, gpu: null, codec: null, io: [0, 1e6] },
  { id: 'newsroom', cores: 0.2, mem: 0.6 * GB, gpu: null, codec: null, io: [0, 0] },
  { id: 'restream', cores: 0, mem: 0, gpu: null, codec: null, io: [0, 0] },
  { id: 'system', cores: 1.1, mem: 2.2 * GB, gpu: null, codec: null, io: [6e6, 12e6] },
];

function io(r: number, w: number) {
  const f = (v: number) => (v >= 1e9 ? `${num(v / 1e9, 1)} Go/s` : v >= 1e6 ? `${num(v / 1e6, 0)} Mo/s` : `${num(v / 1e3, 0)} Ko/s`);
  const parts = [r >= 1000 && `↓ ${f(r)}`, w >= 1000 && `↑ ${f(w)}`].filter(Boolean);
  return parts.join(' · ') || '—';
}

function UpdateBanner() {
  const s = useUpd();
  const p = pendingUpdates(s);
  if (!p.n) return null;
  const list = [s.core.latest && `Core ${s.core.latest}`, ...p.apps.map((a) => `${a.name} ${s.apps[a.id].latest}`), p.sys && t('System')].filter(Boolean).join(' · ');
  return (
    <Banner
      tone="info"
      detail={list}
      action={
        <a
          className="rf-a"
          href="#"
          onClick={(e) => {
            e.preventDefault();
            go('mises-a-jour');
          }}
        >
          {t('Updates')}
          <ChevronRight size={14} />
        </a>
      }
    >
      {p.n > 1 ? `${p.n} mises à jour disponibles` : '1 mise à jour disponible'}
    </Banner>
  );
}

export function OverviewPage() {
  const k = useTick();
  const upd = useUpd();
  const cpu = wobble(38, 0.12, k);
  const gpu = wobble(46, 0.1, k, 2);
  const nics = NICS().map((n, i) => (n.rx ? { ...n, rx: wobble(n.rx, 0.06, k, i), tx: wobble(n.tx, 0.06, k, i + 3) } : n));
  const rx = nics.reduce((a, n) => a + n.rx, 0);
  const tx = nics.reduce((a, n) => a + n.tx, 0);
  const offset = Math.round(wobble(12, 0.8, k, 5));
  const name = (id: string) => (id === 'core' ? 'Strata Core' : id === 'system' ? t('System') : appOf(id).name);
  const logo = (id: string) => {
    if (id === 'core') return <ServerIcon size={16} />;
    if (id === 'system') return <Cpu size={16} />;
    const I = appIcon(appOf(id).icon);
    return <I size={18} />;
  };
  return (
    <>
      <PageHero title={t('Overview')} />
      <UpdateBanner />
      <Bento>
        <Block
          to="tests"
          icon={<Cpu size={15} />}
          title={t('Processors')}
          value={pct(cpu)}
          of="sur 32 cœurs"
          use={cpu}
          lines={[
            [t('cores|Used'), cores((32 * cpu) / 100)],
            [t('cores|Free'), cores(32 * (1 - cpu / 100))],
            [t('Load'), '11,8 · 12,4 · 12,1'],
          ]}
          spark={spark(history(38, 0.12, k), 100)}
        />
        <Block
          to="tests"
          icon={<MemoryStick size={15} />}
          title={t('Memory')}
          value={formatBytes(41.2 * GB)}
          of={`sur ${formatBytes(128 * GB)}`}
          use={32}
          lines={[
            [t('Available'), formatBytes(84.6 * GB)],
            [t('Hugepages'), formatBytes(8 * GB)],
            [t('Swap'), '0 o / 8 Go'],
          ]}
          spark={spark(history(32, 0.02, k, 1), 100)}
        />
        <Block
          to="gpu"
          icon={<GpuIcon size={15} />}
          title="GPU"
          value={pct(gpu)}
          of="RTX A4000"
          use={gpu}
          lines={[
            [t('Encoder'), pct(wobble(34, 0.1, k, 3))],
            [t('Decoder'), pct(wobble(40, 0.1, k, 6))],
            [t('Memory'), '7,5 Go / 16 Go'],
          ]}
          spark={spark(history(46, 0.1, k, 2), 100)}
        />
        <Block
          to="stockage"
          icon={<Database size={15} />}
          title={t('Local storage')}
          value={formatBytes(6.3 * TB)}
          of={`sur ${formatBytes(7.7 * TB)}`}
          use={82}
          lines={[
            [t('Data'), `${formatBytes(1.4 * TB)} libres`],
            [t('System'), `${formatBytes(388 * GB)} libres`],
            [t('I/O'), '↓ 540 · ↑ 340 Mo/s'],
          ]}
          spark={spark(history(880, 0.1, k, 4))}
        />
        <LinkTile to="reseau" icon={<Network size={15} />} title={t('Network')} span={4} flush right={<span className="rf-fig">↓ {bits(rx)} · ↑ {bits(tx)}</span>}>
          <Table className="rf-net">
            <thead>
              <tr>
                <th>Interface</th>
                <th>Rôles</th>
                <th className="rf-hide-m">Lien</th>
                <th className="num">↓ {t('Received')}</th>
                <th className="num rf-hide-m">↑ {t('Sent')}</th>
                <th className="rf-hide-m" />
              </tr>
            </thead>
            <tbody>
              {nics.map((n, i) => {
                const link = n.link === 'dpdk' ? <State>DPDK</State> : n.link ? <State tone="ok">{n.link >= 1000 ? `${n.link / 1000} Gb/s` : `${n.link} Mb/s`}</State> : <State tone="bad">{t('No link')}</State>;
                return (
                <tr key={n.name}>
                  <td>
                    <span className="rf-nic">
                      <b className="st-mono">{n.name}</b>
                      <small className="rf-hide-m">
                        {n.model} · {n.addr}
                      </small>
                      <span className="rf-show-m">{link}</span>
                    </span>
                  </td>
                  <td>
                    <span className="st-tags">{n.roles.length ? n.roles.map((r) => <Tag key={r}>{r}</Tag>) : <span className="st-muted">—</span>}</span>
                  </td>
                  <td className="rf-hide-m">{link}</td>
                  <td className="num">
                    <span className="core-use">
                      <Meter mini value={(n.rx / n.cap) * 100} />
                      <span className="st-num">{n.rx ? bits(n.rx) : '—'}</span>
                    </span>
                    {n.tx > 0 && <small className="rf-show-m">↑ {bits(n.tx)}</small>}
                  </td>
                  <td className="num rf-hide-m">
                    <span className="core-use">
                      <Meter mini value={(n.tx / n.cap) * 100} />
                      <span className="st-num">{n.tx ? bits(n.tx) : '—'}</span>
                    </span>
                  </td>
                  <td className="rf-spark rf-hide-m">
                    {n.rx > 0 && (
                      <Spark
                        series={[
                          { color: 'var(--text-2)', values: history(n.rx, 0.06, k, i) },
                          { color: 'var(--line-input)', values: history(n.tx, 0.06, k, i + 3) },
                        ]}
                      />
                    )}
                  </td>
                </tr>
                );
              })}
            </tbody>
          </Table>
        </LinkTile>
        <Block
          to="horloge"
          icon={<Clock size={15} />}
          title={t('Synchro')}
          value={`${offset > 0 ? '+' : ''}${offset} ns`}
          of="PTP"
          lines={[
            [t('State'), <State tone="ok">{t('Locked')}</State>],
            [t('Grandmaster'), <span className="st-mono">ac1f6b.fffe.025e10</span>],
            [t('Domain'), '127'],
            [t('Interface'), <span className="st-mono">ens1f0 · MTL</span>],
          ]}
          spark={spark(history(12, 0.8, k, 5))}
        />
        <LinkTile to="alertes" icon={<BellRing size={15} />} title={t('Alerts')} span={2} flush right={<Tag>{ALERTS.length}</Tag>}>
          <div className="rf-alerts">
            {ALERTS.map((a) => (
              <div
                key={a.text}
                className="rf-alert"
                role="link"
                tabIndex={0}
                onClick={(e) => {
                  e.stopPropagation();
                  go(a.to);
                }}
              >
                <span className={`st-dot ${a.tone}`} />
                <span className="rf-alert-t">
                  <b>{a.text}</b>
                  <small>{timeAgo(a.at)}</small>
                </span>
                <ChevronRight size={14} />
              </div>
            ))}
          </div>
        </LinkTile>
        <LinkTile to="adresses" icon={<ServerIcon size={15} />} title={t('This server')}>
          <div className="core-lines">
            <div className="core-line">
              <span>{t('Machine')}</span>
              <span className="st-muted st-mono">strata-core</span>
            </div>
            <div className="core-line">
              <span>{t('DNS name')}</span>
              <span className="st-muted st-mono">strata.prod.lan</span>
            </div>
            <div className="core-line">
              <span>HTTPS</span>
              <State tone="ok">214 j</State>
            </div>
            <div className="core-line">
              <span>Core</span>
              <span className="core-sys-vers">
                <span className="st-muted st-mono">{upd.core.version}</span>
                {upd.core.latest && (
                  <button
                    type="button"
                    className="core-sys-ver next rf-ver-link"
                    data-tip={t('Updates')}
                    onClick={(e) => {
                      e.stopPropagation();
                      go('mises-a-jour');
                    }}
                  >
                    {upd.core.latest}
                  </button>
                )}
              </span>
            </div>
            <div className="core-line">
              <span>{t('Running for')}</span>
              <span className="st-muted">12 j 4 h</span>
            </div>
          </div>
        </LinkTile>
        <LinkTile to="bibliotheque" icon={<Activity size={15} />} title={t('Usage')} span={4} flush>
          <Table className="core-table core-ov-use rf-use">
            <thead>
              <tr>
                <th>{t('Program')}</th>
                <th className="num">{t('Processors')}</th>
                <th className="num">{t('Memory')}</th>
                <th className="num rf-hide-m">GPU</th>
                <th className="num rf-hide-m">{t('Enc. · Dec.')}</th>
                <th className="num rf-hide-m">{t('Disk')}</th>
              </tr>
            </thead>
            <tbody>
              {USES.map((u, i) => {
                const c = u.cores ? wobble(u.cores, 0.1, k, i) : 0;
                const off = u.id !== 'core' && u.id !== 'system' && !appOf(u.id).on;
                return (
                  <tr key={u.id} className={off ? 'rf-off' : undefined}>
                    <td>
                      <span className="core-sys-name rf-prog">
                        <span className="rf-logo">{logo(u.id)}</span>
                        {name(u.id)}
                        {off && <State>{t('Stopped')}</State>}
                      </span>
                    </td>
                    <td className="num">
                      <span className="core-use">
                        <Meter mini value={(c / 32) * 100} />
                        <span className="st-num">{c ? cores(c) : '—'}</span>
                      </span>
                    </td>
                    <td className="num">
                      <span className="core-use">
                        <Meter mini value={(u.mem / (128 * GB)) * 100} />
                        <span className="st-num">{u.mem ? formatBytes(u.mem) : '—'}</span>
                      </span>
                    </td>
                    <td className="num st-num rf-hide-m">{u.gpu ? `${pct(u.gpu[0])} · ${formatBytes(u.gpu[1])}` : '—'}</td>
                    <td className="num st-num rf-hide-m">{u.codec && (u.codec[0] || u.codec[1]) ? `${u.codec[0] ? pct(u.codec[0]) : '—'} · ${u.codec[1] ? pct(u.codec[1]) : '—'}` : '—'}</td>
                    <td className="num st-num rf-hide-m">{io(u.io[0], u.io[1])}</td>
                  </tr>
                );
              })}
            </tbody>
          </Table>
        </LinkTile>
      </Bento>
    </>
  );
}

// ---------- Mises à jour ----------
/** Fait avancer une mise à jour (`id`) puis l'applique. */
function run(id: string, done: () => void, ms = 3200) {
  const st = useUpd.getState();
  if (id in st.jobs) return;
  const t0 = Date.now();
  useUpd.setState({ jobs: { ...st.jobs, [id]: 0 } });
  const timer = setInterval(() => {
    const p = Math.min(1, (Date.now() - t0) / ms);
    if (p < 1) {
      useUpd.setState((s) => ({ jobs: { ...s.jobs, [id]: p } }));
      return;
    }
    clearInterval(timer);
    useUpd.setState((s) => {
      const { [id]: _, ...jobs } = s.jobs;
      return { jobs };
    });
    done();
  }, 120);
}
const addHist = (h: Omit<HistLine, 'at'>) => useUpd.setState((s) => ({ hist: [{ ...h, at: Date.now() }, ...s.hist] }));

function updateApp(id: string) {
  const s = useUpd.getState();
  const a = appOf(id);
  const from = s.apps[id].version;
  const to = s.apps[id].latest!;
  run(id, () => {
    useUpd.setState((x) => ({ apps: { ...x.apps, [id]: { version: to } } }));
    addHist({ what: a.name, icon: a.icon, from, to, ok: true });
    toast(`${a.name} ${to}`);
  });
}

async function updateCore() {
  const s = useUpd.getState();
  const ok = await confirmDialog({ title: `Mettre le Core à jour en ${s.core.latest} ?`, message: t('The Core restarts at the end, with the apps it starts.'), confirm: t('Update') });
  if (!ok) return;
  const from = s.core.version;
  const to = s.core.latest!;
  run(
    'core',
    () => {
      useUpd.setState((x) => ({ core: { ...x.core, version: to, latest: undefined }, sysfiles: 'running' }));
      addHist({ what: 'Strata Core', from, to, ok: true });
      setTimeout(() => {
        useUpd.setState({ sysfiles: 'ok' });
        addHist({ what: 'Fichiers du système', from, to, ok: true });
      }, 2600);
    },
    5000,
  );
}

async function updateSystem() {
  const ok = await confirmDialog({ title: t('Update the NVIDIA driver and the kernel, then restart the server?'), message: '6 sorties à l’antenne : elles s’arrêtent.', confirm: t('Update and restart'), danger: true });
  if (!ok) return;
  const s = useUpd.getState().system;
  run(
    'system',
    () => {
      useUpd.setState((x) => ({ system: { nvidia: x.system.nvidiaNext ?? x.system.nvidia, kernel: x.system.kernelNext ?? x.system.kernel } }));
      addHist({ what: t('NVIDIA driver'), from: s.nvidia, to: s.nvidiaNext ?? s.nvidia, ok: true });
      addHist({ what: t('Kernel'), from: s.kernel, to: s.kernelNext ?? s.kernel, ok: true });
    },
    4500,
  );
}

/** L'état des fichiers du système (`systemFiles.state`), et ce qu'on peut y faire. */
function SysFilesState({ s }: { s: SysFiles }) {
  if (s === 'running')
    return (
      <State>
        <RefreshCw size={12} className="st-spin" /> {t('Updating…')}
      </State>
    );
  if (s === 'failed')
    return (
      <>
        <State tone="bad">{t('Failed')}</State>
        <IconButton tip={t('Log')} icon={<ScrollText size={13} />} onClick={() => toast(t('Log'))} />
        <IconButton tip={t('Apply again')} icon={<RotateCw size={13} />} onClick={() => useUpd.setState({ sysfiles: 'running' })} />
      </>
    );
  if (s === 'installer') return <State tone="warn">{t('Installer to run again')}</State>;
  if (s === 'restart') return <State tone="warn">{t('Restart needed')}</State>;
  return <State tone="ok">{t('Up to date')}</State>;
}

function Vers({ from, to, big }: { from: string; to?: string; big?: boolean }) {
  return (
    <span className="core-sys-vers">
      <span className={`core-sys-ver${big ? ' big' : ''}`}>{from}</span>
      {to && (
        <>
          <ArrowRight size={big ? 14 : 13} />
          <span className={`core-sys-ver next${big ? ' big' : ''}`}>{to}</span>
        </>
      )}
    </span>
  );
}

function Progress({ p }: { p: number }) {
  return (
    <div className="core-progress rf-progress">
      <span style={{ width: `${Math.round(p * 100)}%` }} />
    </div>
  );
}

let savedDaily: boolean | null = null;
whenSaved(() => (savedDaily = null));

export function UpdatesPage() {
  const s = useUpd();
  useTick(10000);
  const p = pendingUpdates(s);
  const checking = 'check' in s.jobs;
  const coreJob = s.jobs.core;
  const sysJob = s.jobs.system;
  const check = () =>
    run(
      'check',
      () => {
        useUpd.setState({ checkedAt: Date.now() });
        toast(p.n ? `${p.n} mises à jour disponibles` : t('Up to date'));
      },
      1400,
    );
  const updateAll = () => {
    for (const a of p.apps) updateApp(a.id);
  };
  const setDaily = (v: boolean) => {
    if (savedDaily === null) savedDaily = s.daily;
    useUpd.setState({ daily: v });
    note('mises-a-jour', () => useUpd.setState({ daily: savedDaily ?? !v }));
  };
  return (
    <>
      <PageHero
        title={t('Updates')}
        sub={<span className="st-muted">{timeAgo(s.checkedAt)}</span>}
        actions={
          <Button icon={<RefreshCw size={14} className={checking ? 'st-spin' : undefined} />} disabled={checking} onClick={check}>
            {checking ? t('Checking…') : t('Check now')}
          </Button>
        }
      />
      <Bento>
        <Tile icon={<CircleArrowUp size={15} />} title="Strata Core" span={2} className="rf-core">
          <div className="rf-core-top">
            <Vers big from={s.core.version} to={s.core.latest} />
            <span className="st-spacer" />
            {coreJob !== undefined ? (
              <State>
                <RefreshCw size={12} className="st-spin" /> {t('Updating…')}
              </State>
            ) : s.core.latest ? (
              <Button variant="primary" icon={<Download size={14} />} onClick={() => void updateCore()}>
                {t('Update')}
              </Button>
            ) : (
              <State tone="ok">{t('Up to date')}</State>
            )}
          </div>
          {coreJob !== undefined && <Progress p={coreJob} />}
          {s.core.latest && (
            <div className="rf-notes">
              <span className="st-field-label">{s.core.latest}</span>
              <ul>
                {s.core.notes.map((n) => (
                  <li key={n}>{n}</li>
                ))}
              </ul>
            </div>
          )}
        </Tile>
        <Tile
          icon={<Cpu size={15} />}
          title={t('System')}
          span={2}
          right={
            sysJob !== undefined ? (
              <State>
                <RefreshCw size={12} className="st-spin" /> {t('Updating…')}
              </State>
            ) : (
              p.sys && (
                <Button size="sm" className="core-sys-hb" icon={<Download size={13} />} onClick={() => void updateSystem()}>
                  {t('Update and restart')}
                </Button>
              )
            )
          }
        >
          <div className="core-sys-rows">
            <Row label={t('System files')}>
              <span className="core-sys-vers">
                <SysFilesState s={s.sysfiles} />
              </span>
            </Row>
            <Row label={t('NVIDIA driver')}>
              <Vers from={s.system.nvidia} to={s.system.nvidiaNext} />
            </Row>
            <Row label={t('Kernel')}>
              <Vers from={s.system.kernel} to={s.system.kernelNext} />
            </Row>
            <Row label={t('Automatic slot')}>
              <span className="st-muted">{t('Off')}</span>
            </Row>
          </div>
          {sysJob !== undefined && <Progress p={sysJob} />}
        </Tile>
        <Tile
          icon={<Package size={15} />}
          title={t('Plugins')}
          span={4}
          flush
          right={
            p.apps.length > 1 && (
              <Button size="sm" className="core-sys-hb" disabled={p.apps.every((a) => a.id in s.jobs)} onClick={updateAll}>
                {t('Update all ({n})', { n: p.apps.length })}
              </Button>
            )
          }
        >
          <Table className="rf-plugins">
            <thead>
              <tr>
                <th>{t('Plugin')}</th>
                <th>{t('Version')}</th>
                <th className="rf-hide-m">Nouveautés</th>
                <th className="rf-hide-m">{t('State')}</th>
                <th className="act" />
              </tr>
            </thead>
            <tbody>
              {APPS.map((a) => {
                const x = s.apps[a.id];
                const job = s.jobs[a.id];
                const I = appIcon(a.icon);
                return (
                  <tr key={a.id}>
                    <td>
                      <span className="core-sys-name rf-prog">
                        <span className="rf-logo">
                          <I size={18} />
                        </span>
                        {a.name}
                      </span>
                    </td>
                    <td>
                      <Vers from={x.version} to={x.latest} />
                    </td>
                    <td className="rf-hide-m rf-note1">{x.latest ? a.notes?.join(' · ') : ''}</td>
                    <td className="rf-hide-m">{job !== undefined ? <State>{t('Updating…')}</State> : x.latest ? <State tone="ok">{t('Available')}</State> : <State>{t('Up to date')}</State>}</td>
                    <td className="act">
                      {job !== undefined ? (
                        <Progress p={job} />
                      ) : (
                        x.latest && (
                          <>
                            <Button size="sm" className="rf-hide-m" onClick={() => updateApp(a.id)}>
                              {t('Update')}
                            </Button>
                            <IconButton tip={t('Update')} className="rf-show-m" icon={<Download size={14} />} onClick={() => updateApp(a.id)} />
                          </>
                        )
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </Table>
        </Tile>
        <Tile icon={<Search size={15} />} title="Recherche" span={2}>
          <div className="core-sys-rows">
            <Row label={t('Last check')}>{timeAgo(s.checkedAt)}</Row>
            <Row label={t('Check every day')} changed={savedDaily !== null && savedDaily !== s.daily ? { old: savedDaily ? t('On') : t('Off'), revert: () => useUpd.setState({ daily: savedDaily! }) } : undefined}>
              <Switch checked={s.daily} onChange={setDaily} />
            </Row>
            <Row label="GitHub">
              <State tone={s.key ? 'ok' : undefined}>{s.key ? t('Key saved') : t('No key')}</State>
              <Button size="sm" variant="ghost" onClick={() => toast(t('Replace'))}>
                {t('Replace')}
              </Button>
            </Row>
          </div>
        </Tile>
        <Tile icon={<FileArchive size={15} />} title={t('Offline update')} span={2}>
          <button type="button" className="core-sys-drop" onClick={() => toast(t('Send an archive'))}>
            <Upload size={18} />
            <b>{t('Send an archive')}</b>
            <small>strata-core-x.y.z-linux-x86_64.tar.gz</small>
          </button>
        </Tile>
        <Tile icon={<History size={15} />} title="Historique" span={4} flush>
          <Table className="rf-hist">
            <tbody>
              {s.hist.slice(0, 7).map((h, i) => {
                const I = h.icon ? appIcon(h.icon) : null;
                return (
                  <tr key={`${h.at}-${i}`}>
                    <td className="rf-when rf-hide-m">{formatDateTime(h.at)}</td>
                    <td>
                      <span className="core-sys-name rf-prog">
                        <span className="rf-logo">{I ? <I size={18} /> : h.what === 'Strata Core' ? <CircleArrowUp size={15} /> : <Cpu size={15} />}</span>
                        <span className="rf-hist-n">
                          {h.what}
                          <small className="rf-show-m rf-when">{formatDateTime(h.at)}</small>
                        </span>
                      </span>
                    </td>
                    <td className="rf-hide-m">
                      <Vers from={h.from} to={h.to} />
                    </td>
                    <td>{h.ok ? <State tone="ok">{t('Succeeded')}</State> : <State tone="bad">{t('Failed')}</State>}</td>
                  </tr>
                );
              })}
            </tbody>
          </Table>
        </Tile>
      </Bento>
    </>
  );
}
