// Réglages › Vue d'ensemble : de l'information seulement, chaque carte mène à sa page (› en haut à
// droite). Les ressources de la machine (processeurs, mémoire, GPU, stockage local) avec leurs 10
// dernières minutes ; le réseau, une interface par ligne (son modèle, son adresse, ses rôles, son
// lien, ce qu'elle reçoit et envoie) ; la synchro ; les alertes en cours ; ce serveur ; ce que prend
// chaque programme (chaque plugin, son logo ; le Core ; le système). Les mises à jour qui attendent :
// un bandeau vers leur page. Relu toutes les 2 s.
import { useEffect, type ReactNode } from 'react';
import { Activity, BellRing, ChevronRight, Clock, Cpu, Database, Gpu as GpuIcon, MemoryStick, Network, Server as ServerIcon } from 'lucide-react';
import { Banner, Tag, formatBytes, formatDuration, locale, t, tc, timeAgo, tn, Table } from '@strata/ui';
import { api } from '../../api';
import { usePoll } from '../../poll';
import { useResource } from '../../resource';
import { navigate } from '../../router';
import { appIcon, plainName } from '../../icons';
import { alertLink } from '../nav';
import type { Gpu } from '../hardware/Gpu';
import type { Capacity, Nic, Snapshot } from '../hardware/store';
import type { AppInfo } from '../Library';
import { PageHero } from '../PageHero';
import { State } from '../Rows';
import { httpsLine, useServer } from '../Server';
import { updateCount, useUpdates, type UpdatesInfo } from '../Updates';
import { Spark } from './Spark';
import { Bento } from '../Bento';

/** Ce qu'un processus prend des GPU NVIDIA (octets pour la mémoire). */
interface ProcGpu {
  gpu: number;
  encoder: number;
  decoder: number;
  memory: number;
}

interface Use {
  id: string;
  cores: number;
  memory: number;
  read: number;
  write: number;
  gpu?: ProcGpu | null;
}

interface Now {
  cpu: number;
  load: [number, number, number];
  memUsed: number;
  memTotal: number;
  memAvailable: number;
  memCache: number;
  memHuge?: number;
  swapUsed: number;
  swapTotal: number;
  disks: { mount: string; fs: string; total: number; free: number; data: boolean }[];
  read: number;
  write: number;
  net: { rx: number; tx: number; cap: number; cards: number[] };
  /** Chaque interface ; `card` : une carte physique ; `speed` : son lien monté (Mb/s). */
  nets?: { name: string; rx: number; tx: number; card?: boolean; speed?: number }[];
  uses: Use[];
  system: Use;
}

interface Res {
  now: Now | null;
  history: { t: number; cpu: number; mem: number; gpu?: number | null; read: number; write: number; rx: number; tx: number; nets?: Record<string, [number, number]> }[];
  names: Record<string, string>;
  gpus?: Gpu[];
  machine: { cores: number };
}

interface ClockStatus {
  ntp: { synced?: boolean | null; source?: string | null; offsetMs?: number | null };
  ptp: { running: boolean; domain: number; portState?: string | null; grandmaster?: string | null; offsetNs?: number | null; locked: boolean; by?: 'ptp4l' | 'mtl' | 'kvm' | null };
  files: { ptpInterface?: string | null };
}

interface ActiveAlert {
  key: string;
  level: 'error' | 'warn';
  since: number;
  text: string;
}

const ACCENT = 'var(--accent)';

/** Un nombre à `d` décimales au plus (`fixed` : exactement), dans la langue de l'interface (3,8). */
const num = (v: number, d: number, fixed = false) => v.toLocaleString(locale(), { maximumFractionDigits: d, minimumFractionDigits: fixed ? d : 0 });
const pct = (v: number) => `${Math.round(v)} %`;
const cores = (v: number) => t('{n} cores', { n: num(v, 1, true) });

/** Un débit réseau : « 2,4 Gb/s », « 25 Gb/s ». */
export function bits(v: number): string {
  const [d, u] = v >= 1e9 ? [1e9, 'Gb/s'] : v >= 1e6 ? [1e6, 'Mb/s'] : v >= 1e3 ? [1e3, 'kb/s'] : [1, 'b/s'];
  return `${num(v / d, v / d < 10 ? 1 : 0)} ${u}`;
}

/** Un débit en octets/s, en base 1000 comme les disques : [« 410 », « Mo/s »]. */
function rate(v: number): [string, string] {
  const [d, u] = v >= 1e9 ? [1e9, 'GB'] : v >= 1e6 ? [1e6, 'MB'] : [1e3, 'KB'];
  return [num(v / d, v / d < 10 ? 1 : 0), `${t(u)}/s`];
}

/** Ce qui est lu et écrit : « ↓ 410 · ↑ 85 Mo/s » (une seule unité si possible). */
function io(read: number, write: number): string {
  const parts = (
    [
      ['↓', read],
      ['↑', write],
    ] as [string, number][]
  )
    .filter(([, v]) => v >= 1000)
    .map(([a, v]) => [a, ...rate(v)]);
  if (!parts.length) return '—';
  if (parts.every((p) => p[2] === parts[0][2])) return `${parts.map((p) => `${p[0]} ${p[1]}`).join(' · ')} ${parts[0][2]}`;
  return parts.map((p) => p.join(' ')).join(' · ');
}

/** Ce qu'un programme prend des GPU : « 12 % · 2,4 Go ». */
function gpuText(g?: ProcGpu | null): string {
  if (!g) return '—';
  const parts = [g.gpu >= 0.5 && pct(g.gpu), g.memory > 0 && formatBytes(g.memory)].filter(Boolean);
  return parts.join(' · ') || '—';
}

/** Ce qu'il prend des encodeurs et décodeurs vidéo du GPU : « 30 % · 12 % » (« — » : rien). */
function codecText(g?: ProcGpu | null): string {
  if (!g || (g.encoder < 0.5 && g.decoder < 0.5)) return '—';
  return `${g.encoder >= 0.5 ? pct(g.encoder) : '—'} · ${g.decoder >= 0.5 ? pct(g.decoder) : '—'}`;
}

/** Un décalage d'horloge : « +9 ns », « −1,2 µs », « 3 ms ». */
function offset(ns: number): string {
  const a = Math.abs(ns);
  const s = ns > 0 ? '+' : ns < 0 ? '−' : '';
  if (a < 1000) return `${s}${Math.round(a)} ns`;
  if (a < 1e6) return `${s}${num(a / 1000, 1)} µs`;
  return `${s}${num(a / 1e6, 1)} ms`;
}

/** Une barre de remplissage (couleur d'état seulement au-delà des seuils, avec le texte à côté). */
export function Meter({ value, warn = 80, bad = 95, mini }: { value: number; warn?: number; bad?: number; mini?: boolean }) {
  const tone = value >= bad ? 'bad' : value >= warn ? 'warn' : '';
  return (
    <span className={`core-meter ${tone} ${mini ? 'mini' : ''}`}>
      <i style={{ width: `${Math.min(100, Math.max(0, value))}%` }} />
    </span>
  );
}

/** Une carte qui mène à sa page (toute la carte : un lien ; › en haut à droite). */
function LinkTile({ to, icon, title, right, span = 1, className, flush, children }: { to: string; icon: ReactNode; title: string; right?: ReactNode; span?: number; className?: string; flush?: boolean; children: ReactNode }) {
  const open = () => navigate(to);
  return (
    <section
      className={`st-card core-tile rf-go${className ? ` ${className}` : ''}`}
      style={{ gridColumn: `span ${span}` }}
      role="link"
      tabIndex={0}
      aria-label={title}
      onClick={open}
      onKeyDown={(e) => e.key === 'Enter' && e.currentTarget === e.target && open()}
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

/** Un bloc du haut : la valeur rapportée au maximum, sa barre, ses lignes, sa courbe ; un lien. */
function Block({ to, icon, title, value, of, use, lines, spark, span }: { to: string; icon: ReactNode; title: string; value: string; of?: string; use?: number; lines: [string, ReactNode][]; spark: ReactNode; span?: number }) {
  return (
    <LinkTile to={to} icon={icon} title={title} className="core-ov-block" span={span}>
      <div className="core-ov-big">
        {value} {of && <small title={of}>{of}</small>}
      </div>
      {use !== undefined && (
        <span className="core-ov-meter">
          <Meter value={use} />
        </span>
      )}
      {lines.map(([k, v]) => (
        <div key={k} className="core-ov-kv">
          <span>{k}</span>
          <b title={typeof v === 'string' ? v : undefined}>{v}</b>
        </div>
      ))}
      {spark}
    </LinkTile>
  );
}

const spark = (values: number[], max?: number) => <Spark max={max} series={[{ color: ACCENT, values }]} />;

/** Le nom d'un rôle réseau (comme Système › Réseau). */
function roleLabel(redundant: boolean, k: string): string {
  return { management: t('Management'), ptp: 'PTP', media1: redundant ? t('ST 2110 red') : t('ST 2110 A'), media2: redundant ? t('ST 2110 blue') : t('ST 2110 B'), ndi: 'NDI' }[k] ?? k;
}

/** Le lien d'une interface ; en DPDK, le noyau ne la voit plus : « DPDK », neutre. */
function LinkState({ n }: { n: Nic }) {
  if (n.dpdk) return <State>DPDK</State>;
  if (n.up === false) return <State tone="bad">{t('No link')}</State>;
  return <State tone={n.up ? 'ok' : undefined}>{n.speed ? bits(n.speed * 1e6) : '—'}</State>;
}

/** Le bandeau des mises à jour qui attendent, vers leur page. */
function UpdateBanner({ info, apps }: { info: UpdatesInfo | null; apps: AppInfo[] }) {
  if (!info) return null;
  const n = updateCount(info);
  if (!n) return null;
  const c = info.checked;
  const list = [
    c.core?.newer && c.core.latest && `Core ${c.core.latest}`,
    ...apps.filter((a) => c.apps?.[a.id]?.newer).map((a) => `${plainName(a.name)} ${c.apps[a.id].latest ?? ''}`.trim()),
    !!info.system && t('System'),
  ]
    .filter(Boolean)
    .join(' · ');
  return (
    <Banner
      tone="info"
      detail={list}
      action={
        <a
          className="rf-a"
          href="/reglages/mises-a-jour"
          onClick={(e) => {
            e.preventDefault();
            navigate('/reglages/mises-a-jour');
          }}
        >
          {t('Updates')}
          <ChevronRight size={14} />
        </a>
      }
    >
      {tn(n, '{n} update available', '{n} updates available')}
    </Banner>
  );
}

/** Le réseau : une interface par ligne. */
function NetworkTile({ r, hw }: { r: Res; hw: Snapshot | null }) {
  const nics = (hw?.nics ?? []).filter((n) => n.kind !== 'virtual');
  // Une interface en DPDK : le noyau ne la compte plus ; MTL la mesure (Mb/s).
  const cap = usePoll<Capacity>(nics.some((n) => n.dpdk) ? '/api/hardware/ports' : null, 3000);
  // Celles que voit le noyau : leurs compteurs (bits/s).
  const traffic = usePoll<Record<string, { rx: number; tx: number }>>('/api/hardware/traffic', 2000);
  const now = r.now!;
  const cfg = hw?.config;
  const redundant = cfg?.network.mediaMode !== 'separate';
  const roles = (name: string) =>
    cfg ? (['management', 'media1', 'media2', 'ptp', 'ndi'] as const).filter((k) => (cfg.network as Record<string, unknown>)[k] === name).map((k) => roleLabel(redundant, k)) : [];
  const rows = nics.map((n) => {
    const k = now.nets?.find((x) => x.name === n.name);
    const port = n.dpdk ? cap?.ports.find((p) => p.iface === n.name) : undefined;
    const m = port?.measured;
    const tr = traffic?.[n.name];
    const rx = tr?.rx ?? k?.rx ?? (m ? m.rx * 1e6 : 0);
    const tx = tr?.tx ?? k?.tx ?? (m ? m.tx * 1e6 : 0);
    const speed = n.speed ?? port?.speed ?? k?.speed ?? 0;
    const addr = n.ipv4[0]?.split('/')[0] ?? hw?.media?.ports.find((p) => p.iface === n.name)?.address ?? '—';
    return { n, rx, tx, cap: speed * 1e6, addr, roles: roles(n.name), hist: r.history.map((p) => p.nets?.[n.name] ?? [0, 0]) };
  });
  const rx = rows.reduce((a, x) => a + x.rx, 0);
  const tx = rows.reduce((a, x) => a + x.tx, 0);
  return (
    <LinkTile to="/reglages/reseau" icon={<Network size={15} />} title={t('Network')} span={4} flush right={<span className="rf-fig">↓ {bits(rx)} · ↑ {bits(tx)}</span>}>
      <Table className="rf-net">
        <thead>
          <tr>
            <th>{t('Interface')}</th>
            <th>{t('Roles')}</th>
            <th className="rf-hide-m">{t('Link')}</th>
            <th className="num">↓ {t('Received')}</th>
            <th className="num rf-hide-m">↑ {t('Sent')}</th>
            <th className="rf-hide-m" />
          </tr>
        </thead>
        <tbody>
          {rows.map(({ n, rx, tx, cap, addr, roles, hist }) => (
            <tr key={n.name}>
              <td>
                <span className="rf-nic">
                  <b className="st-mono">{n.name}</b>
                  <small className="rf-hide-m">
                    {n.model || (n.onboard ? t('Motherboard') : '—')} · {addr}
                  </small>
                  <span className="rf-show-m">
                    <LinkState n={n} />
                  </span>
                </span>
              </td>
              <td>
                <span className="st-tags">{roles.length ? roles.map((x) => <Tag key={x}>{x}</Tag>) : <span className="st-muted">—</span>}</span>
              </td>
              <td className="rf-hide-m">
                <LinkState n={n} />
              </td>
              <td className="num">
                <span className="core-use">
                  <Meter mini value={cap ? (rx / cap) * 100 : 0} />
                  <span className="st-num">{rx ? bits(rx) : '—'}</span>
                </span>
                {tx > 0 && <small className="rf-show-m">↑ {bits(tx)}</small>}
              </td>
              <td className="num rf-hide-m">
                <span className="core-use">
                  <Meter mini value={cap ? (tx / cap) * 100 : 0} />
                  <span className="st-num">{tx ? bits(tx) : '—'}</span>
                </span>
              </td>
              <td className="rf-spark rf-hide-m">
                {hist.some(([a, b]) => a || b) && (
                  <Spark
                    series={[
                      { color: 'var(--text-2)', values: hist.map((p) => p[0]) },
                      { color: 'var(--line-input)', values: hist.map((p) => p[1]) },
                    ]}
                  />
                )}
              </td>
            </tr>
          ))}
          {!rows.length && (
            <tr>
              <td colSpan={6} className="st-muted">
                —
              </td>
            </tr>
          )}
        </tbody>
      </Table>
    </LinkTile>
  );
}

/** La synchro : PTP (son décalage, son état, le grand maître) ou NTP. */
function ClockTile({ hw }: { hw: Snapshot | null }) {
  const c = usePoll<ClockStatus>('/api/hardware/clock', 3000);
  const ptp = hw ? hw.config.clock.source === 'ptp' : !!c?.ptp.running;
  const hist = usePoll<{ samples: { offsetNs?: number | null }[] }>(ptp ? '/api/hardware/ptp/history' : null, 3000);
  const by = { mtl: 'MTL', ptp4l: 'ptp4l', kvm: 'ptp_kvm' } as Record<string, string>;
  if (!c)
    return (
      <Block to="/reglages/horloge" icon={<Clock size={15} />} title={t('Synchro')} value="—" lines={[]} spark={null} />
    );
  if (ptp) {
    const p = c.ptp;
    const iface = [c.files.ptpInterface, p.by && by[p.by]].filter(Boolean).join(' · ');
    return (
      <Block
        to="/reglages/horloge"
        icon={<Clock size={15} />}
        title={t('Synchro')}
        value={p.offsetNs != null ? offset(p.offsetNs) : '—'}
        of="PTP"
        lines={[
          [t('State'), p.locked ? <State tone="ok">{t('Locked')}</State> : <State tone="warn">{p.portState ?? t('Not locked')}</State>],
          [t('Grandmaster'), <span className="st-mono">{p.grandmaster ?? '—'}</span>],
          [t('Domain'), String(p.domain)],
          ...(iface ? [[t('Interface'), <span className="st-mono">{iface}</span>] as [string, ReactNode]] : []),
        ]}
        spark={spark((hist?.samples ?? []).map((s) => Math.abs(s.offsetNs ?? 0)))}
      />
    );
  }
  const n = c.ntp;
  return (
    <Block
      to="/reglages/horloge"
      icon={<Clock size={15} />}
      title={t('Synchro')}
      value={n.offsetMs != null ? offset(n.offsetMs * 1e6) : '—'}
      of="NTP"
      lines={[
        [t('State'), n.synced ? <State tone="ok">{t('Synchronised')}</State> : <State tone="warn">{t('Not synchronised')}</State>],
        [t('Source'), <span className="st-mono">{n.source ?? '—'}</span>],
      ]}
      spark={null}
    />
  );
}

/** Les alertes en cours, chacune vers la page de sa cause. */
function AlertsTile() {
  const list = useResource<{ active: ActiveAlert[] }>('/api/health/alerts', 'alerts', { quiet: true }).data?.active ?? [];
  return (
    <LinkTile to="/reglages/journal/alertes" icon={<BellRing size={15} />} title={t('Alerts')} span={2} flush right={list.length > 0 && <Tag>{list.length}</Tag>}>
      <div className="rf-alerts">
        {list.map((a) => (
          <div
            key={a.key}
            className="rf-alert"
            role="link"
            tabIndex={0}
            onClick={(e) => {
              e.stopPropagation();
              navigate(alertLink(a.key) ?? '/reglages/journal/alertes');
            }}
            onKeyDown={(e) => {
              if (e.key !== 'Enter') return;
              e.stopPropagation();
              navigate(alertLink(a.key) ?? '/reglages/journal/alertes');
            }}
          >
            <span className={`st-dot ${a.level === 'error' ? 'bad' : 'warn'}`} />
            <span className="rf-alert-t">
              <b>{a.text}</b>
              <small>{timeAgo(a.since)}</small>
            </span>
            <ChevronRight size={14} />
          </div>
        ))}
        {!list.length && <div className="rf-alert st-muted">{t('Nothing to report')}</div>}
      </div>
    </LinkTile>
  );
}

/** Ce serveur : sa machine, son nom, le HTTPS, la version du Core (la nouvelle : vers Mises à jour). */
function ServerTile({ updates }: { updates: UpdatesInfo | null }) {
  const { info } = useServer();
  const next = updates?.checked.core?.newer ? updates.checked.core.latest : undefined;
  const line = (k: ReactNode, v: ReactNode, mono = false) => (
    <div className="core-line">
      <span>{k}</span>
      <span className={`st-muted${mono ? ' st-mono' : ''}`}>{v}</span>
    </div>
  );
  return (
    <LinkTile to="/reglages/adresses" icon={<ServerIcon size={15} />} title={t('This server')}>
      {info && (
        <div className="core-lines">
          {line(t('Machine'), info.hostname, true)}
          {line(t('DNS name'), info.dnsName, true)}
          <div className="core-line">
            <span>HTTPS</span>
            {httpsLine(info.https)}
          </div>
          <div className="core-line">
            <span>Core</span>
            <span className="core-sys-vers">
              <span className="st-muted st-mono">{info.version}</span>
              {next && (
                <button
                  type="button"
                  className="core-sys-ver next rf-ver-link"
                  data-tip={t('Updates')}
                  onClick={(e) => {
                    e.stopPropagation();
                    navigate('/reglages/mises-a-jour');
                  }}
                >
                  {next}
                </button>
              )}
            </span>
          </div>
          {line(t('Running for'), formatDuration(info.uptimeSecs))}
        </div>
      )}
    </LinkTile>
  );
}

/** Ce que prend chaque programme : chaque plugin (son logo ; arrêté : grisé), le Core, le système. */
function UsageTile({ r, apps }: { r: Res; apps: AppInfo[] }) {
  const now = r.now!;
  const total = r.machine.cores;
  const app = (id: string) => apps.find((a) => a.id === id);
  const name = (id: string) => (id === 'core' ? 'Strata Core' : id === 'system' ? t('System') : plainName(app(id)?.name ?? r.names[id] ?? id));
  const logo = (id: string) => {
    if (id === 'core') return <ServerIcon size={16} />;
    if (id === 'system') return <Cpu size={16} />;
    const I = appIcon(app(id)?.icon ?? '');
    return <I size={18} />;
  };
  const stopped = (a: AppInfo) => !a.active || a.run.service === 'inactive';
  const zero: Omit<Use, 'id'> = { cores: 0, memory: 0, read: 0, write: 0, gpu: null };
  const rows = [...now.uses].sort((a, b) => b.cores - a.cores || b.memory - a.memory);
  // Les plugins qui ne tournent pas : leur ligne aussi, vide et grisée.
  for (const a of apps) if (!rows.some((u) => u.id === a.id)) rows.push({ id: a.id, ...zero });
  rows.push(now.system);
  return (
    <LinkTile to="/reglages/bibliotheque" icon={<Activity size={15} />} title={t('Usage')} span={4} flush>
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
          {rows.map((u) => {
            const a = app(u.id);
            const off = !!a && stopped(a);
            return (
              <tr key={u.id} className={off ? 'rf-off' : undefined}>
                <td>
                  <span className="core-sys-name rf-prog">
                    <span className="rf-logo">{logo(u.id)}</span>
                    {name(u.id)}
                    {off && <State>{tc('plugin', 'Stopped')}</State>}
                  </span>
                </td>
                <td className="num">
                  <span className="core-use">
                    <Meter mini value={total ? (u.cores / total) * 100 : 0} warn={101} bad={101} />
                    <span className="st-num">{u.cores ? cores(u.cores) : '—'}</span>
                  </span>
                </td>
                <td className="num">
                  <span className="core-use">
                    <Meter mini value={now.memTotal ? (u.memory / now.memTotal) * 100 : 0} warn={101} bad={101} />
                    <span className="st-num">{u.memory ? formatBytes(u.memory) : '—'}</span>
                  </span>
                </td>
                <td className="num st-num rf-hide-m">{gpuText(u.gpu)}</td>
                <td className="num st-num rf-hide-m">{codecText(u.gpu)}</td>
                <td className="num st-num rf-hide-m">{io(u.read, u.write)}</td>
              </tr>
            );
          })}
        </tbody>
      </Table>
    </LinkTile>
  );
}

/** La vue d'ensemble. `apps` : les plugins installés (leur nom, leur logo, s'ils tournent). */
export function OverviewPage({ apps }: { apps: AppInfo[] | null }) {
  const r = usePoll<Res>('/api/health/resources', 2000);
  const hw = useResource<Snapshot>('/api/hardware', 'hardware', { quiet: true }).data;
  const { info: updates, setInfo } = useUpdates();
  // À l'ouverture : une recherche des mises à jour si la dernière date de plus de 10 minutes.
  useEffect(() => {
    api<UpdatesInfo>('POST', '/api/updates/check?maxAge=600&background=true')
      .then(setInfo)
      .catch(() => {});
  }, [setInfo]);
  const hero = <PageHero title={t('Overview')} />;
  const list = apps ?? [];
  if (!r?.now)
    return (
      <>
        {hero}
        <UpdateBanner info={updates} apps={list} />
      </>
    );
  const { now, machine, history } = r;
  const of = (v: string) => t('max|of {total}', { total: v });
  const gpu = (r.gpus ?? [])[0];
  const data = now.disks.find((d) => d.data) ?? now.disks[0];
  const root = now.disks.find((d) => d.mount === '/');
  return (
    <>
      {hero}
      <UpdateBanner info={updates} apps={list} />
      <Bento>
        <Block
          to="/reglages/tests"
          icon={<Cpu size={15} />}
          title={t('Processors')}
          value={pct(now.cpu)}
          of={of(t('{n} cores', { n: machine.cores }))}
          use={now.cpu}
          lines={[
            [t('cores|Used'), cores((machine.cores * now.cpu) / 100)],
            [t('cores|Free'), cores(Math.max(0, machine.cores * (1 - now.cpu / 100)))],
            [t('Load'), now.load.map((l) => num(l, 1, true)).join(' · ')],
          ]}
          spark={spark(
            history.map((p) => p.cpu),
            100,
          )}
        />
        <Block
          to="/reglages/tests"
          icon={<MemoryStick size={15} />}
          title={t('Memory')}
          value={formatBytes(now.memUsed)}
          of={of(formatBytes(now.memTotal))}
          use={now.memTotal ? (now.memUsed / now.memTotal) * 100 : 0}
          lines={[
            [t('Available'), formatBytes(now.memAvailable)],
            ...(now.memHuge ? [[t('Hugepages'), formatBytes(now.memHuge)] as [string, string]] : [[t('Cache'), formatBytes(now.memCache)] as [string, string]]),
            [t('Swap'), now.swapTotal ? `${formatBytes(now.swapUsed)} / ${formatBytes(now.swapTotal)}` : '—'],
          ]}
          spark={spark(
            history.map((p) => p.mem),
            100,
          )}
        />
        {gpu?.usage && (
          <Block
            to="/reglages/gpu"
            icon={<GpuIcon size={15} />}
            title="GPU"
            value={pct(gpu.usage.gpu)}
            of={gpu.name.replace(/^NVIDIA\s+/, '')}
            use={gpu.usage.gpu}
            lines={[
              [t('Encoder'), pct(gpu.usage.encoder)],
              [t('Decoder'), pct(gpu.usage.decoder)],
              [t('Memory'), gpu.memoryMb ? `${formatBytes(gpu.usage.memoryUsedMb * 1048576)} / ${formatBytes(gpu.memoryMb * 1048576)}` : formatBytes(gpu.usage.memoryUsedMb * 1048576)],
            ]}
            spark={spark(
              history.map((p) => p.gpu ?? 0),
              100,
            )}
          />
        )}
        <Block
          to="/reglages/stockage"
          icon={<Database size={15} />}
          title={t('Local storage')}
          value={data ? formatBytes(data.total - data.free) : '—'}
          of={data ? of(formatBytes(data.total)) : undefined}
          use={data?.total ? ((data.total - data.free) / data.total) * 100 : 0}
          lines={[
            [t('Data'), data ? t('{free} free', { free: formatBytes(data.free) }) : '—'],
            [t('System'), root && root !== data ? t('{free} free', { free: formatBytes(root.free) }) : t('Same disk')],
            [t('I/O'), io(now.read, now.write)],
          ]}
          spark={spark(history.map((p) => p.read + p.write))}
        />
        <NetworkTile r={r} hw={hw} />
        <ClockTile hw={hw} />
        <AlertsTile />
        <ServerTile updates={updates} />
        <UsageTile r={r} apps={list} />
      </Bento>
    </>
  );
}
