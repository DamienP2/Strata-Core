// Réglages › Système › Tests : ce que coûte une unité de chaque élément (un flux du Core, une unité
// déclarée par un plugin) sur chaque ressource, mesuré par les tests ; la répartition (une réserve par
// élément, appliquée ou non), les capacités du serveur et les tests passés.
import { useEffect, useRef, useState, type ComponentType } from 'react';
import { Cast, Cpu, EthernetPort, Gauge, Globe, HardDrive, MemoryStick, MonitorPlay, Play, Radio, Square } from 'lucide-react';
import { Dot, Segmented, Switch, confirmDialog, formatDateTime, t, tc, toast, Table } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { recall, remember } from '../remember';
import { useResource } from '../resource';
import { PageHero } from './PageHero';

type How = '' | 'measured' | 'partial' | 'simulated' | 'none';

interface Elem {
  id: string;
  group: 'core' | 'plugins';
  app?: string;
  name: string;
  detail: string;
  icon: string;
  how: How;
  cost: Record<string, number>;
  maxAlone: number | null;
  reserved: number | null;
  used: number;
}

interface Past {
  at: number;
  mode: string;
  secs: number;
  outcome: 'ok' | 'gap' | 'stopped' | 'failed';
  delta: number | null;
  deltaOn: string | null;
  error: string | null;
}

interface View {
  margin: number;
  last: { at: number; mode: string } | null;
  run: { mode: string; step: string; index: number; steps: number; progress: number } | null;
  onAir: number;
  busy: number;
  apply: boolean;
  resources: string[];
  elements: Elem[];
  machine: {
    cores: number;
    cpu: string;
    free: number | null;
    memory: number;
    memoryBw: number | null;
    mxlCores: number | null;
    huge: number;
    gpus: string[];
    diskWrite: number | null;
    diskRead: number | null;
    diskMount: string;
    nets: [string, number][];
    sdi: number;
    sdiModels: string[];
  };
  history: Past[];
}

const CORE_ICONS: Record<string, ComponentType<{ size?: number }>> = { 'ethernet-port': EthernetPort, globe: Globe, cast: Cast, 'monitor-play': MonitorPlay, radio: Radio };
const iconOf = (e: Elem) => (e.group === 'core' ? (CORE_ICONS[e.icon] ?? Gauge) : appIcon(e.icon));

const resLabel = (r: string) =>
  r === 'cpu' ? 'CPU'
  : r === 'mem' ? t('Memory')
  : r === 'enc' ? t('Encoder')
  : r === 'dec' ? t('Decoder')
  : r === 'disk' ? t('Disk')
  : r === 'net' ? t('Network')
  : t('Media {n}', { n: r.slice(3) });

const fmt = (v: number) => (v < 10 ? v.toFixed(1) : String(Math.round(v))).replace('.', ',');
const tone = (p: number, margin: number) => (p > 100 ? 'bad' : p > margin ? 'warn' : 'ok');
const STEPS: Record<string, string> = { cpu: 'Processor', memory: 'Memory', disk: 'Disk', gpu: 'GPU', network: 'Network', sdi: 'SDI', plugins: 'Plugins' };
const modeLabel = (m: string) => (m === 'full' ? t('Full') : t('Quick'));

export function TestsPage() {
  const [tab, setTab] = useState(() => recall('tests.tab', 'plan'));
  const [mode, setMode] = useState<'quick' | 'full'>(() => (recall('tests.mode', 'quick') === 'full' ? 'full' : 'quick'));
  const [running, setRunning] = useState(false);
  const r = useResource<View>('/api/tests', 'tests', { ms: running ? 1000 : 5000 });
  const v = r.data;
  useEffect(() => setRunning(!!v?.run), [v?.run]);
  useEffect(() => remember('tests.tab', tab), [tab]);
  useEffect(() => remember('tests.mode', mode), [mode]);
  // Les réserves tapées : montrées aussitôt, enregistrées un instant après.
  const [typed, setTyped] = useState<Record<string, number | null>>({});
  const pending = useRef<Record<string, number | null>>({});
  const timer = useRef<number | undefined>(undefined);
  const send = (body: unknown) =>
    api<View>(body ? 'PUT' : 'POST', body ? '/api/tests/plan' : '/api/tests/advise', body ?? undefined)
      .then((x) => r.set(x))
      .catch((e) => toast(friendly(e), 'error'));
  const setReserve = (id: string, n: number | null) => {
    setTyped((x) => ({ ...x, [id]: n }));
    pending.current[id] = n;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      const reserve = pending.current;
      pending.current = {};
      void send({ reserve }).then(() => setTyped({}));
    }, 500);
  };

  const hero = (actions?: React.ReactNode) => <PageHero icon={<Gauge size={26} />} title={t('Capacities')} actions={actions} />;
  if (!v) return hero();

  const reserved = (e: Elem) => (e.id in typed ? typed[e.id] : e.reserved);
  const qty = (e: Elem) => reserved(e) ?? e.used;
  const total = (res: string, used?: boolean) => v.elements.reduce((s, e) => s + (e.cost[res] ?? 0) * (used ? e.used : qty(e)), 0);
  const start = async () => {
    const force = v.busy > 0;
    if (force) {
      const go = await confirmDialog({
        title: t('Run the tests?'),
        message: t('{n} flows are running: the tests may disturb them.', { n: v.busy }),
        confirm: t('Run'),
        danger: true,
      });
      if (!go) return;
    }
    api<View>('POST', '/api/tests/run', { mode, force })
      .then((x) => r.set(x))
      .catch((e) => toast(friendly(e), 'error'));
  };
  const stop = () => {
    api('POST', '/api/tests/stop').catch((e) => toast(friendly(e), 'error'));
  };
  const blocked = v.onAir > 0 ? t('{n} outputs on air', { n: v.onAir }) : undefined;
  const actions = (
    <div className="ts-hr">
      {v.last && <span className="lbl">{formatDateTime(v.last.at)}</span>}
      <Segmented<'quick' | 'full'> value={mode} onChange={setMode} options={[{ value: 'quick', label: t('Quick') }, { value: 'full', label: t('Full') }]} />
      {blocked && !v.run && <span className="lbl">{blocked}</span>}
      <button type="button" className="st-btn primary" disabled={!!v.run || !!blocked} onClick={() => void start()}>
        <Play size={14} /> {t('Run')}
      </button>
    </div>
  );
  const groups: [string, Elem[]][] = [
    ['Core', v.elements.filter((e) => e.group === 'core')],
    [t('Plugins'), v.elements.filter((e) => e.group === 'plugins')],
  ];
  const name = (e: Elem) => (
    <span className="ts-plug">
      <span className="ic">{(() => { const I = iconOf(e); return <I size={13} />; })()}</span>
      {e.group === 'core' ? t(e.name) : plainName(e.name)}
      <small>{e.detail}</small>
      {(e.how === 'none' || e.how === '') && <small>{t('not measured')}</small>}
      {e.how === 'simulated' && <small>{tc('tests', 'simulated')}</small>}
      {e.how === 'partial' && <small>{t('partly measured')}</small>}
    </span>
  );
  const cell = (e: Elem, res: string, q: number) => {
    const c = (e.cost[res] ?? 0) * q;
    return (
      <td key={res} className="n">
        {c ? fmt(c) : <span className="ts-mute">—</span>}
      </td>
    );
  };
  const M = v.margin;

  const plan = (
    <>
      <div className="ts-tiles">
        {v.resources.map((res) => {
          const p = total(res);
          const u = total(res, true);
          return (
            <div key={res} className="ts-tile">
              <div className="k">{resLabel(res)}</div>
              <div className="v">
                {fmt(p)}
                <small>%</small>
              </div>
              <div className="ts-g">
                <i className="u" style={{ width: `${Math.min(100, u)}%` }} />
                <i className="p" style={{ width: `${Math.min(100, p)}%` }} />
                <b style={{ left: `${M}%` }} />
              </div>
              <div className="s">
                <span className="ts-st">
                  <Dot tone={tone(p, M)} />
                  {t('{n} % used', { n: fmt(u) })}
                </span>
              </div>
            </div>
          );
        })}
      </div>
      <div className="ts-wrap">
        <Table className="ts-t">
          <thead>
            <tr>
              <th>{t('Element')}</th>
              <th className="n">{tc('tests', 'Reserved')}</th>
              <th className="n">{t('In use')}</th>
              {v.resources.map((res) => (
                <th key={res} className="n">
                  {resLabel(res)} %
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {groups.map(([g, rows]) =>
              rows.length === 0 ? null : (
                <Group key={g} title={g} span={3 + v.resources.length}>
                  {rows.map((e) => (
                    <tr key={e.id}>
                      <td>{name(e)}</td>
                      <td className="n">
                        <input
                          className="st-input ts-lim"
                          type="number"
                          min={0}
                          value={reserved(e) ?? ''}
                          placeholder="—"
                          aria-label={tc('tests', 'Reserved')}
                          onChange={(x) => setReserve(e.id, x.target.value === '' ? null : Math.max(0, Math.floor(Number(x.target.value) || 0)))}
                        />
                      </td>
                      <td className="n">{e.used}</td>
                      {v.resources.map((res) => cell(e, res, qty(e)))}
                    </tr>
                  ))}
                </Group>
              ),
            )}
            <tr className="ts-tot">
              <td>{t('Total')}</td>
              <td />
              <td />
              {v.resources.map((res) => {
                const p = total(res);
                return (
                  <td key={res} className="n">
                    <span className="ts-st">
                      <Dot tone={tone(p, M)} />
                      {fmt(p)}
                    </span>
                  </td>
                );
              })}
            </tr>
          </tbody>
        </Table>
      </div>
    </>
  );

  const m = v.machine;
  const gb = (b: number) => fmt(b / 1e9);
  const nets = m.nets.filter(([, s]) => s > 0);
  const same = nets.length > 1 && nets.every(([, s]) => s === nets[0][1]);
  const tiles: [ComponentType<{ size?: number }>, string, string, string, string][] = [
    [Cpu, t('Processor'), m.cores ? String(m.cores) : '—', m.cores ? t('cores') : '', [m.cpu, m.free !== null ? t('{n} % free', { n: m.free }) : ''].filter(Boolean).join(' · ')],
    [MemoryStick, t('Memory'), m.memory ? String(Math.round(m.memory / 2 ** 30)) : '—', m.memory ? t('GB') : '', [m.memoryBw ? `${gb(m.memoryBw)} ${t('GB/s')}` : '', m.mxlCores && m.cores ? `MXL 1080p50 ${fmt((m.mxlCores / m.cores) * 100)} % CPU` : '', m.huge ? `hugepages ${Math.round(m.huge / 2 ** 30)} ${t('GB')}` : ''].filter(Boolean).join(' · ')],
    [Gauge, 'GPU', String(m.gpus.length), '', m.gpus.join(' · ') || '—'],
    [HardDrive, t('Disk'), m.diskWrite ? gb(m.diskWrite) : '—', m.diskWrite ? t('GB/s') : '', [m.diskMount, m.diskRead ? `${t('read')} ${gb(m.diskRead)} ${t('GB/s')}` : ''].filter(Boolean).join(' · ')],
    [EthernetPort, t('Network'), nets.length === 0 ? '—' : same ? `${nets.length} × ${fmt(nets[0][1] / 1000)}` : fmt(nets.reduce((s, [, x]) => s + x, 0) / 1000), nets.length ? 'Gb/s' : '', m.nets.map(([n]) => n).join(' · ')],
    [MonitorPlay, 'SDI', String(m.sdi), m.sdi ? t('I/O') : '', m.sdiModels.join(' · ') || '—'],
  ];
  const caps = (
    <>
      <div className="ts-tiles">
        {tiles.map(([I, k, val, unit, sub]) => (
          <div key={k} className="ts-tile">
            <div className="k">
              <I size={13} />
              {k}
            </div>
            <div className="v">
              {val}
              {unit && <small>{unit}</small>}
            </div>
            <div className="s" title={sub}>
              {sub}
            </div>
          </div>
        ))}
      </div>
      <div className="ts-wrap">
        <Table className="ts-t">
          <thead>
            <tr>
              <th>{t('Cost of one unit')}</th>
              {v.resources.map((res) => (
                <th key={res} className="n">
                  {resLabel(res)} %
                </th>
              ))}
              <th className="n">{t('Max alone')}</th>
            </tr>
          </thead>
          <tbody>
            {groups.map(([g, rows]) =>
              rows.length === 0 ? null : (
                <Group key={g} title={g} span={2 + v.resources.length}>
                  {rows.map((e) => (
                    <tr key={e.id}>
                      <td>{name(e)}</td>
                      {v.resources.map((res) => cell(e, res, 1))}
                      <td className="n">{e.maxAlone ?? <span className="ts-mute">—</span>}</td>
                    </tr>
                  ))}
                </Group>
              ),
            )}
          </tbody>
        </Table>
      </div>
    </>
  );

  const outcome = (p: Past) =>
    p.outcome === 'ok' ? <><Dot tone="ok" />OK</>
    : p.outcome === 'gap' ? <><Dot tone="warn" />{t('Gap')}</>
    : p.outcome === 'stopped' ? <><Dot />{tc('tests', 'Stopped')}</>
    : <span title={p.error ? friendly(p.error) : undefined} className="ts-st"><Dot tone="bad" />{tc('tests', 'Failed')}</span>;
  const hist = (
    <div className="ts-wrap">
      <Table className="ts-t">
        <thead>
          <tr>
            <th>{t('Date')}</th>
            <th>{t('Type')}</th>
            <th>{t('Duration')}</th>
            <th>{t('Result')}</th>
            <th>{t('Gap')}</th>
          </tr>
        </thead>
        <tbody>
          {v.history.map((p) => (
            <tr key={p.at}>
              <td>{formatDateTime(p.at)}</td>
              <td>{modeLabel(p.mode)}</td>
              <td>{p.secs < 90 ? `${p.secs} s` : `${Math.round(p.secs / 60)} min`}</td>
              <td>
                <span className="ts-st">{outcome(p)}</span>
              </td>
              <td className="ts-delta">{p.delta !== null && Math.abs(p.delta) >= 1 ? `${p.delta > 0 ? '+' : '−'}${fmt(Math.abs(p.delta))} %${p.deltaOn ? ` ${p.deltaOn === 'cpu' ? 'CPU' : resLabel(p.deltaOn).toLowerCase()}` : ''}` : '—'}</td>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );

  return (
    <>
      {hero(actions)}
      {tab === 'plan' && (
        <div className="ts-bar2">
          <Switch checked={v.apply} onChange={(on) => void send({ apply: on })} label={t('Apply the allocation')} />
          <span className="sp" />
          <span className="ts-leg">
            <i className="u" />
            {t('In use')}
          </span>
          <span className="ts-leg">
            <i className="p" />
            {tc('tests', 'Reserved')}
          </span>
          <span className="ts-leg">
            <b />
            {t('Margin {n} %', { n: M })}
          </span>
          <button type="button" className="st-btn small" onClick={() => void send(null)}>
            {t('Advise')}
          </button>
        </div>
      )}
      {v.run && (
        <div className="ts-run">
          <Dot tone="ok" />
          <b>{modeLabel(v.run.mode)}</b>
          <span>{t(STEPS[v.run.step] ?? v.run.step)}</span>
          <span className="ts-bar">
            <i style={{ width: `${v.run.progress}%` }} />
          </span>
          <span>{Math.round(v.run.progress)} %</span>
          <span className="sp" />
          <button type="button" className="st-btn small" onClick={stop}>
            <Square size={12} /> {t('Stop')}
          </button>
        </div>
      )}
      {tab === 'caps' ? caps : tab === 'hist' ? hist : plan}
      <div style={{ flex: 1 }} />
      <nav className="st-ltabs bottom bar" aria-label={t('Tests')}>
        {[
          ['plan', t('Allocation')],
          ['caps', t('Capacities')],
          ['hist', t('History')],
        ].map(([id, l]) => (
          <button key={id} type="button" className={tab === id ? 'on' : undefined} aria-pressed={tab === id} onClick={() => setTab(id)}>
            {l}
            {id === 'hist' && v.history.length > 0 && <small>{v.history.length}</small>}
          </button>
        ))}
      </nav>
    </>
  );
}

function Group({ title, span, children }: { title: string; span: number; children: React.ReactNode }) {
  return (
    <>
      <tr className="ts-grp">
        <td colSpan={span}>{title}</td>
      </tr>
      {children}
    </>
  );
}
