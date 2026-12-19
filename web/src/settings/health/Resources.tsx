// Réglages › Vue d'ensemble : les ressources de la machine (processeurs, mémoire, GPU, stockage
// local, réseau), rapportées à ce qu'elle a, avec leurs 10 dernières minutes ; puis ce que prend
// chaque programme, processus par processus. Relu toutes les 2 s.
import { Fragment, useState, type ReactElement, type ReactNode } from 'react';
import { Activity, ChevronDown, ChevronRight, Cpu, Database, Gpu as GpuIcon, MemoryStick, Network } from 'lucide-react';
import { formatBytes, locale, t, Table } from '@strata/ui';
import { usePoll } from '../../poll';
import { plainName } from '../../icons';
import type { Gpu } from '../hardware/Gpu';
import { Spark } from './Spark';
import { Bento, Tile } from '../Bento';

/** Ce qu'un processus prend des GPU NVIDIA (octets pour la mémoire). */
interface ProcGpu {
  gpu: number;
  encoder: number;
  decoder: number;
  memory: number;
}

interface Proc {
  name: string;
  task: boolean;
  count: number;
  cores: number;
  memory: number;
  read: number;
  write: number;
  gpu?: ProcGpu | null;
}

interface Use extends Omit<Proc, 'name' | 'task' | 'count'> {
  id: string;
  processes: number;
  procs: Proc[];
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

/** Série 1 et 2 de la palette catégorielle (sombre). */
/** Reçu, envoyé : des courbes neutres (la couleur ne dit qu'un état). */
const SERIES = ['var(--text-2)', 'var(--line-input)'];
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

/** Les liens montés : « 2 × 25 Gb/s + 1 Gb/s ». */
function cards(speeds: number[]): string {
  const n = new Map<number, number>();
  for (const s of speeds) n.set(s, (n.get(s) ?? 0) + 1);
  return [...n].map(([s, k]) => `${k > 1 ? `${k} × ` : ''}${bits(s * 1e6)}`).join(' + ') || '—';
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

/** Ce qu'un programme ou un processus prend des GPU : « 12 % · 2,4 Go ». */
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

/** Une barre de remplissage (couleur d'état seulement au-delà des seuils, avec le texte à côté). */
export function Meter({ value, warn = 80, bad = 95, mini }: { value: number; warn?: number; bad?: number; mini?: boolean }) {
  const tone = value >= bad ? 'bad' : value >= warn ? 'warn' : '';
  return (
    <span className={`core-meter ${tone} ${mini ? 'mini' : ''}`}>
      <i style={{ width: `${Math.min(100, Math.max(0, value))}%` }} />
    </span>
  );
}

/** Un bloc du haut : la valeur rapportée au maximum, sa barre, trois lignes, sa courbe. */
function Block({ icon, title, value, of, use, lines, spark, span }: { icon: ReactNode; title: string; value: string; of?: string; use: number; lines: [string, string][]; spark: ReactNode; span?: number }) {
  return (
    <Tile icon={icon} title={title} className="core-ov-block" span={span}>
      <div className="core-ov-big">
        {value} {of && <small title={of}>{of}</small>}
      </div>
      <span className="core-ov-meter">
        <Meter value={use} />
      </span>
      {lines.map(([k, v]) => (
        <div key={k} className="core-ov-kv">
          <span>{k}</span>
          <b title={v}>{v}</b>
        </div>
      ))}
      {spark}
    </Tile>
  );
}

/** La vue d'ensemble en bento : les ressources, `middle` (mises à jour, plugins, ce serveur), puis l'utilisation. */
export function ResourcesPage({ middle = [] }: { middle?: ReactElement[] }) {
  const r = usePoll<Res>('/api/health/resources', 2000);
  const [open, setOpen] = useState<string[]>([]);
  if (!r?.now) return <Bento>{middle}</Bento>;
  const { now, machine, history } = r;
  const of = (v: string) => t('max|of {total}', { total: v });
  const gpu = (r.gpus ?? [])[0];
  const data = now.disks.find((d) => d.data) ?? now.disks[0];
  const root = now.disks.find((d) => d.mount === '/');
  const total = now.net.rx + now.net.tx;
  // Plusieurs cartes physiques au lien monté : une tuile chacune.
  const cardsUp = (now.nets ?? []).filter((n) => n.card && n.speed);
  const name = (id: string) => (id === 'core' ? 'Strata Core' : id === 'system' ? t('System') : plainName(r.names[id] ?? id));
  const rows = [...now.uses].sort((a, b) => b.cores - a.cores || b.memory - a.memory);
  rows.push(now.system);
  const toggle = (id: string) => setOpen((o) => (o.includes(id) ? o.filter((x) => x !== id) : [...o, id]));
  const spark = (values: number[], max?: number) => <Spark max={max} series={[{ color: ACCENT, values }]} />;
  return (
    <Bento>
      <Block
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
        icon={<MemoryStick size={15} />}
        title={t('Memory')}
        value={formatBytes(now.memUsed)}
        of={of(formatBytes(now.memTotal))}
        use={now.memTotal ? (now.memUsed / now.memTotal) * 100 : 0}
        lines={[
          [t('Available'), formatBytes(now.memAvailable)],
          [t('Cache'), formatBytes(now.memCache)],
          ...(now.memHuge ? [[t('Hugepages'), formatBytes(now.memHuge)] as [string, string]] : []),
          [t('Swap'), now.swapTotal ? `${formatBytes(now.swapUsed)} / ${formatBytes(now.swapTotal)}` : '—'],
        ]}
        spark={spark(
          history.map((p) => p.mem),
          100,
        )}
      />
      {gpu?.usage && (
        <Block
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
      {cardsUp.length > 1 ? (
        cardsUp.map((c) => (
          <Block
            key={c.name}
            icon={<Network size={15} />}
            title={c.name}
            value={bits(c.rx + c.tx)}
            of={c.speed ? of(bits(c.speed * 1e6)) : undefined}
            use={c.speed ? ((c.rx + c.tx) / (c.speed * 1e6)) * 100 : 0}
            lines={[
              [`↓ ${t('Received')}`, bits(c.rx)],
              [`↑ ${t('Sent')}`, bits(c.tx)],
            ]}
            spark={
              <Spark
                series={[
                  { color: SERIES[0], values: history.map((p) => p.nets?.[c.name]?.[0] ?? 0) },
                  { color: SERIES[1], values: history.map((p) => p.nets?.[c.name]?.[1] ?? 0) },
                ]}
              />
            }
          />
        ))
      ) : (
        <Block
          icon={<Network size={15} />}
          title={t('Network')}
          value={bits(total)}
          of={now.net.cap ? of(bits(now.net.cap)) : undefined}
          use={now.net.cap ? (total / now.net.cap) * 100 : 0}
          lines={[
            [`↓ ${t('Received')}`, bits(now.net.rx)],
            [`↑ ${t('Sent')}`, bits(now.net.tx)],
            [t('Cards'), cards(now.net.cards)],
          ]}
          spark={
            <Spark
              series={[
                { color: SERIES[0], values: history.map((p) => p.rx) },
                { color: SERIES[1], values: history.map((p) => p.tx) },
              ]}
            />
          }
        />
      )}
      <Block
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
      {middle}
      <Tile icon={<Activity size={15} />} title={t('Usage')} span={4}>
        <Table className="core-table core-ov-use">
          <thead>
            <tr>
              <th>{t('Program')}</th>
              <th className="num">{t('Processors')}</th>
              <th className="num">{t('Memory')}</th>
              <th className="num">GPU</th>
              <th className="num">{t('Enc. · Dec.')}</th>
              <th className="num">{t('Disk')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((u) => {
              const on = open.includes(u.id);
              return (
                <Fragment key={u.id}>
                  <tr className="core-ov-prog" onClick={() => toggle(u.id)}>
                    <td>
                      <button type="button" className="core-ov-chev" aria-expanded={on} aria-label={name(u.id)}>
                        {on ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                      </button>
                      {name(u.id)}
                    </td>
                    <td className="num">
                      <span className="core-use">
                        <Meter mini value={(u.cores / machine.cores) * 100} warn={101} bad={101} />
                        <span className="st-num">{cores(u.cores)}</span>
                      </span>
                    </td>
                    <td className="num">
                      <span className="core-use">
                        <Meter mini value={now.memTotal ? (u.memory / now.memTotal) * 100 : 0} warn={101} bad={101} />
                        <span className="st-num">{formatBytes(u.memory)}</span>
                      </span>
                    </td>
                    <td className="num st-num">{gpuText(u.gpu)}</td>
                    <td className="num st-num">{codecText(u.gpu)}</td>
                    <td className="num st-num">{io(u.read, u.write)}</td>
                  </tr>
                  {on &&
                    u.procs.map((p) => (
                      <tr key={`${p.task}${p.name}`} className="core-ov-proc">
                        <td>{!p.task && p.count > 1 ? `${p.name} × ${p.count}` : p.name}</td>
                        <td className="num st-num">{cores(p.cores)}</td>
                        <td className="num st-num">{formatBytes(p.memory)}</td>
                        <td className="num st-num">{gpuText(p.gpu)}</td>
                        <td className="num st-num">{codecText(p.gpu)}</td>
                        <td className="num st-num">{io(p.read, p.write)}</td>
                      </tr>
                    ))}
                </Fragment>
              );
            })}
          </tbody>
        </Table>
      </Tile>
    </Bento>
  );
}
