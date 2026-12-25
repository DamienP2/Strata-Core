// Réglages › Surveillance › Journal (deux onglets) et Alertes (une page à part, même adresse) :
// - Direct : le journal du Core et des plugins en temps réel (chaque ligne poussée par le serveur,
//   /api/health/live), en pause si besoin, filtré, et les lignes plus anciennes (30 jours) ;
// - Actions : qui a fait quoi, d'où, avec l'avant → après d'un réglage (audit.rs) ;
// - Alertes : en cours et finies, avec les arrêts inattendus du Core et des plugins (alerts.rs) ;
//   un clic mène au réglage en cause (nav.ts, `alertLink`).
// Purger (administrateurs, confirmé) et Exporter dans l'en-tête.
import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ArrowRight, Download, Pause, Play, ScrollText, Search, Trash2, X } from 'lucide-react';
import { Dropdown, Segmented, Status, Tabs, formatDate, formatDuration, formatTime, t, tc, tn, toast, type DropOption, Table, useLang } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { plainName } from '../../icons';
import { navigate } from '../../router';
import { useRevs, useResource } from '../../resource';
import { Avatar } from '../../presence';
import { pageLabel } from '../../pages';
import { PageHero } from '../PageHero';
import { alertLink } from '../nav';
import { mergeLines, pushedOut } from './merge';

export type JournalTab = 'direct' | 'actions' | 'alertes';

interface Line {
  at: number;
  level: string;
  cat: string;
  target: string;
  msg: string;
  fields?: string;
}

interface Change {
  what: string[];
  before?: unknown;
  after?: unknown;
}

interface Action {
  at: number;
  user: string;
  name: string;
  ip: string;
  page: string;
  domain: string;
  action: string;
  object: string;
  detail?: string;
  changes: Change[];
  more?: number;
}

interface AlertItem {
  key: string;
  level: 'error' | 'warn';
  event: string;
  kind?: 'panic' | 'stop' | 'app';
  app?: string;
  text: string;
  detail?: string;
  since: number;
  end: number | null;
}

const CATS: Record<string, string> = { server: 'Server', hardware: 'Hardware', apps: 'Plugins', users: 'People', updates: 'Updates', app: 'Plugin' };

/** Les parties du Core, pour une action sans page. */
const DOMAINS: Record<string, string> = {
  users: 'People',
  groups: 'People',
  directory: 'Directory',
  rooms: 'Control rooms',
  servers: 'Servers',
  apps: 'Plugins',
  hardware: 'Hardware',
  sources: 'Sources',
  features: 'Features',
  server: 'Server',
  alerts: 'Alert sending',
  snmp: 'SNMP',
  mos: 'MOS',
  profiles: 'Profiles',
  storage: 'Storage',
  backups: 'Backups',
  streams: 'Flows',
  patterns: 'Test patterns',
  updates: 'Updates',
  disks: 'Storage',
  health: 'Journal',
  auth: 'Sign-in',
};

/** « 14:05:12 » aujourd'hui, « Hier 22:03 », sinon la date. */
function stamp(at: number): string {
  const d = new Date(at);
  const today = new Date();
  const day = (x: Date) => x.toDateString();
  if (day(d) === day(today)) return formatTime(at);
  const y = new Date(today);
  y.setDate(today.getDate() - 1);
  if (day(d) === day(y)) return `${t('Yesterday')} ${formatTime(at).slice(0, 5)}`;
  return `${formatDate(at)} ${formatTime(at).slice(0, 5)}`;
}

/** Le niveau d'une ligne ou d'une alerte : un point et un mot. */
function LevelBadge({ level }: { level: string }) {
  const l = level.toUpperCase();
  if (l === 'CRASH' || l === 'ERROR') return <Status tone="err">{l === 'CRASH' ? t('Crash') : tc('lvl', 'Error')}</Status>;
  if (l === 'WARN') return <Status tone="warn">{tc('lvl', 'Warning')}</Status>;
  return <Status>{t('Info')}</Status>;
}

/** Les noms des plugins (pour « où »). */
function useAppNames(): Record<string, string> {
  const res = useResource<{ apps: { id: string; name: string }[] }>('/api/apps', 'apps', { quiet: true });
  return useMemo(() => Object.fromEntries((res.data?.apps ?? []).map((a) => [a.id, plainName(a.name)])), [res.data]);
}

export function JournalPage({ tab }: { tab: JournalTab }) {
  const names = useAppNames();
  // Les alertes : la liste de l'onglet, et le nombre de celles en cours (aussi dans l'onglet).
  const alerts = useResource<{ items: AlertItem[] }>('/api/health/alerts/list', 'alerts', { ms: 10_000 });
  const ongoing = alerts.data?.items.filter((i) => i.end == null).length ?? 0;
  const [purging, setPurging] = useState(false);
  const [who, setWho] = useState('all');
  const [aq, setAq] = useState('');
  const exportHref =
    tab === 'actions' ? `/api/health/actions/export?${new URLSearchParams({ ...(who !== 'all' ? { user: who } : {}), ...(aq.trim() ? { q: aq.trim() } : {}) })}` : '/api/health/export';
  return (
    <div className="mon-jpage">
      <PageHero
        icon={<ScrollText size={26} />}
        title={tab === 'alertes' ? t('Alerts') : t('Journal')}
        actions={
          <>
            <button type="button" className="st-btn danger" onClick={() => setPurging(true)}>
              <Trash2 size={14} /> {t('Purge…')}
            </button>
            <a className="st-btn primary" href={exportHref} download>
              <Download size={14} /> {t('Export')}
            </a>
          </>
        }
        figs={tab === 'alertes' && ongoing ? [{ value: ongoing, label: t('Ongoing') }] : undefined}
        tabs={
          tab === 'alertes'
            ? undefined
            : [
                { id: 'direct', label: t('Live') },
                { id: 'actions', label: t('Actions') },
              ]
        }
        value={tab}
        onTab={(id) => navigate(`/reglages/journal/${id}`)}
      />
      <div className="mon-jbody">
        {tab === 'direct' && <Live names={names} />}
        {tab === 'actions' && <Actions names={names} who={who} setWho={setWho} q={aq} setQ={setAq} />}
        {tab === 'alertes' && <Alerts names={names} items={alerts.data?.items ?? null} />}
      </div>
      {purging && <PurgeDialog tab={tab} onClose={() => setPurging(false)} />}
    </div>
  );
}

// ---------- Direct ----------

type Level = 'all' | 'error' | 'warn' | 'info';
const LEVELS: Record<Level, string[] | null> = { all: null, error: ['CRASH', 'ERROR'], warn: ['WARN'], info: ['INFO'] };

interface Shown extends Line {
  id: number;
  fresh?: boolean;
}

let nextId = 0;

const lineKey = (l: Line) => `${l.at}|${l.level}|${l.target}|${l.msg}|${l.fields ?? ''}`;
const settled = (l: Shown) => (l.fresh ? { ...l, fresh: false } : l);

/** Une ligne : redessinée seulement quand elle change (`mark` : la langue et le jour). */
const LineRow = memo(function LineRow({ l, where }: { l: Shown; where: string; mark: string }) {
  return (
    <tr className={l.fresh ? 'mon-new' : undefined}>
      <td className="mon-tm">{stamp(l.at)}</td>
      <td className="mon-lv">
        <LevelBadge level={l.level} />
      </td>
      <td className="mon-wh">{where}</td>
      <td>
        {l.msg}
        {l.fields && <span className="st-mono mon-fields"> {l.fields}</span>}
      </td>
    </tr>
  );
});

function Live({ names }: { names: Record<string, string> }) {
  const [lines, setLines] = useState<Shown[]>([]);
  const [more, setMore] = useState(false);
  const [paused, setPaused] = useState(false);
  const [level, setLevel] = useState<Level>('all');
  const [cat, setCat] = useState('all');
  const [q, setQ] = useState('');
  const [loading, setLoading] = useState(false);
  // Trop de lignes d'un coup pour le direct : tout est relu.
  const [again, setAgain] = useState(0);
  const [sum, setSum] = useState<{ crashes: number; errors: number; warnings: number } | null>(null);
  // Les lignes arrivées pendant la pause : montrées à la reprise.
  const held = useRef<Shown[]>([]);
  // Les lignes reçues depuis le départ de la lecture en cours (elle peut ne pas les avoir), et celles
  // qui attendent d'être montrées, par paquets.
  const arrived = useRef<Shown[] | null>(null);
  const queue = useRef<Shown[]>([]);
  // À relire à la reprise.
  const stale = useRef(false);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;
  // Le journal purgé (ici ou ailleurs) : relu.
  const purged = useRevs('journal');

  const keep = (l: Line) => {
    const lv = LEVELS[level];
    if (lv && !lv.includes(l.level)) return false;
    if (cat !== 'all') {
      if (cat.startsWith('app:') ? !(l.cat === 'app' && l.target === cat.slice(4)) : l.cat !== cat) return false;
    }
    const n = q.trim().toLowerCase();
    return !n || l.msg.toLowerCase().includes(n) || (l.fields ?? '').toLowerCase().includes(n) || l.target.includes(n);
  };
  const keepRef = useRef(keep);
  keepRef.current = keep;

  const query = (before?: number) => {
    const p = new URLSearchParams({ days: '30', limit: '200' });
    const lv = LEVELS[level];
    if (lv) p.set('levels', lv.join(','));
    if (cat !== 'all') p.set('cat', cat);
    if (q.trim()) p.set('q', q.trim());
    if (before) p.set('before', String(before));
    return `/api/health/journal?${p}`;
  };
  // Le numéro de la lecture qui compte : une réponse d'un filtre précédent est ignorée.
  const seq = useRef(0);
  useEffect(() => {
    const mine = ++seq.current;
    held.current = [];
    queue.current = [];
    arrived.current = [];
    const id = setTimeout(() => {
      api<{ lines: Line[]; more: boolean }>('GET', query())
        .then((r) => {
          if (mine !== seq.current) return;
          const got = arrived.current ?? [];
          arrived.current = null;
          queue.current = [];
          setLines(mergeLines<Shown>(r.lines.map((l) => ({ ...l, id: ++nextId })), got, lineKey));
          setMore(r.more);
        })
        .catch((e) => {
          if (mine !== seq.current) return;
          arrived.current = null;
          toast(friendly(e), 'error');
        });
    }, 200);
    return () => {
      clearTimeout(id);
      seq.current++;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [level, cat, q, purged, again]);

  // Les compteurs : au chargement, toutes les 30 s, et peu après une erreur ou une alerte.
  const sumSoon = useRef<() => void>(() => {});
  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = () =>
      void api<{ crashes: number; errors: number; warnings: number; unseenCrash?: boolean }>('GET', '/api/health/summary')
        .then((s) => {
          if (gone) return;
          setSum(s);
          if (s.unseenCrash) void api('POST', '/api/health/seen').catch(() => {});
        })
        .catch(() => {});
    read();
    const id = setInterval(read, 30_000);
    sumSoon.current = () => {
      clearTimeout(timer);
      timer = setTimeout(read, 3000);
    };
    return () => {
      gone = true;
      clearInterval(id);
      clearTimeout(timer);
    };
  }, [purged]);

  // Tout relire ; en pause, à la reprise.
  const reread = useCallback(() => {
    if (pausedRef.current) stale.current = true;
    else setAgain((n) => n + 1);
  }, []);

  // Le direct : les nouvelles lignes, en tête, quatre fois par seconde au plus.
  useEffect(() => {
    if (typeof EventSource === 'undefined') return;
    const es = new EventSource('/api/health/live', { withCredentials: true });
    let timer: ReturnType<typeof setTimeout> | undefined;
    const flush = () => {
      timer = undefined;
      const got = queue.current;
      queue.current = [];
      if (got.length) setLines((ls) => mergeLines(ls.map(settled), got, lineKey).slice(0, 2000));
    };
    es.onmessage = (e) => {
      let l: Line;
      try {
        l = JSON.parse(e.data) as Line;
      } catch {
        return;
      }
      if (l.level === 'ERROR' || l.level === 'WARN' || l.level === 'CRASH') sumSoon.current();
      if (!keepRef.current(l)) return;
      const s: Shown = { ...l, id: ++nextId, fresh: true };
      if (pausedRef.current) {
        held.current.unshift(s);
        return;
      }
      arrived.current?.unshift(s);
      queue.current.unshift(s);
      timer ??= setTimeout(flush, 250);
    };
    // Trop de lignes d'un coup, ou la connexion revenue après une coupure : tout relu.
    es.addEventListener('lagged', reread);
    let opened = false;
    es.onopen = () => {
      if (opened) reread();
      opened = true;
    };
    return () => {
      es.close();
      clearTimeout(timer);
    };
  }, [reread]);

  const resume = () => {
    const h = held.current;
    held.current = [];
    setLines((ls) => mergeLines(ls.map(settled), h, lineKey).slice(0, 2000));
    pausedRef.current = false;
    setPaused(false);
    if (stale.current) {
      stale.current = false;
      reread();
    }
  };

  const loadMore = async () => {
    const last = lines[lines.length - 1];
    if (!last || loading) return;
    const mine = seq.current;
    setLoading(true);
    try {
      const r = await api<{ lines: Line[]; more: boolean }>('GET', query(last.at));
      if (mine !== seq.current) return;
      setLines((l) => [...l, ...r.lines.map((x) => ({ ...x, id: ++nextId }))]);
      setMore(r.more);
    } catch (e) {
      if (mine === seq.current) toast(friendly(e), 'error');
    } finally {
      setLoading(false);
    }
  };

  const catOptions: DropOption<string>[] = [
    { value: 'all', label: t('All parts') },
    ...['server', 'hardware', 'apps', 'users', 'updates'].map((c) => ({ value: c, label: t(CATS[c]) })),
    ...Object.entries(names).map(([id, name]) => ({ value: `app:${id}`, label: name })),
  ];
  const mark = `${useLang((s) => s.lang)}|${new Date().toDateString()}`;
  const where = (l: Line) => (l.cat === 'app' ? (names[l.target] ?? l.target) : t(CATS[l.cat] ?? l.cat));

  return (
    <>
      <div className="mon-jbar">
        <span className={`mon-live${paused ? ' off' : ''}`}>
          <i />
          {paused ? t('Paused') : t('Live')}
        </span>
        <button type="button" className="st-btn small" onClick={() => (paused ? resume() : setPaused(true))}>
          {paused ? <Play size={13} /> : <Pause size={13} />} {paused ? t('Resume') : t('Pause')}
        </button>
        <Dropdown className="mon-drop" value={cat} options={catOptions} onChange={setCat} />
        <label className="st-search mon-search">
          <Search size={14} />
          <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
        </label>
        {sum && (
          <span className="mon-kpis">
            <span>
              <b>{sum.crashes}</b>
              {tn(sum.crashes, 'stop (30 d)', 'stops (30 d)')}
            </span>
            <span>
              <b>{sum.errors}</b>
              {tn(sum.errors, 'error (24 h)', 'errors (24 h)')}
            </span>
            <span>
              <b>{sum.warnings}</b>
              {tn(sum.warnings, 'alert (24 h)', 'alerts (24 h)')}
            </span>
          </span>
        )}
      </div>
      <div className="mon-jwrap">
        <Table flat className="mon-jr">
          <thead>
            <tr>
              <th>{t('Time')}</th>
              <th>{t('Level')}</th>
              <th>{t('Where')}</th>
              <th>{t('Message')}</th>
            </tr>
          </thead>
          <tbody>
            {lines.map((l) => (
              <LineRow key={l.id} l={l} where={where(l)} mark={mark} />
            ))}
          </tbody>
        </Table>
        {lines.length === 0 && <div className="mon-none mon-pad">{t('No line')}</div>}
        {more && (
          <div className="mon-pad">
            <button type="button" className="st-btn small" disabled={loading} onClick={() => void loadMore()}>
              {t('Older lines')}
            </button>
          </div>
        )}
      </div>
      <Tabs<Level>
        pos="bottom"
        bar
        label={t('Level')}
        value={level}
        items={[
          { id: 'all', label: tc('fem', 'All') },
          { id: 'error', label: t('Errors') },
          { id: 'warn', label: tc('lvl', 'Warnings') },
          { id: 'info', label: t('Infos') },
        ]}
        onChange={setLevel}
      />
    </>
  );
}

// ---------- Actions ----------

function value(v: unknown): string {
  if (v === undefined || v === null || v === '') return '—';
  if (v === true) return t('yes');
  if (v === false) return t('no');
  return String(v);
}

/** La ligne avant → après d'une valeur changée. */
function ChangeText({ c }: { c: Change }) {
  if (c.before === 'present' && c.after === undefined) return <b>{t('removed')}</b>;
  if (c.before === undefined && c.after === 'present') return <b>{t('added')}</b>;
  return (
    <>
      {value(c.before)} → <b>{value(c.after)}</b>
    </>
  );
}

const PURGED: Record<string, string> = { journal: 'Journal', actions: 'Actions', alerts: 'Ended alerts' };

function Actions({ names, who, setWho, q, setQ }: { names: Record<string, string>; who: string; setWho: (v: string) => void; q: string; setQ: (v: string) => void }) {
  const [typed, setTyped] = useState(q);
  useEffect(() => {
    const id = setTimeout(() => setQ(typed), 250);
    return () => clearTimeout(id);
  }, [typed]); // eslint-disable-line react-hooks/exhaustive-deps
  const params = new URLSearchParams({ limit: '200' });
  if (who !== 'all') params.set('user', who);
  if (q.trim()) params.set('q', q.trim());
  // Relue à chaque action (révision `actions`), d'où qu'elle vienne.
  const res = useResource<{ entries: Action[]; more: boolean; people: { id: string; name: string }[] }>(`/api/health/actions?${params}`, 'actions');
  const [older, setOlder] = useState<Action[]>([]);
  /** La première page, telle que lue en dernier. */
  const page = useRef<Action[]>([]);
  const [moreOld, setMoreOld] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    setOlder([]);
    setMoreOld(null);
    page.current = [];
  }, [who, q]);
  // Les actions arrivées depuis la première lecture : en surbrillance.
  const seen = useRef<Set<string> | null>(null);
  const keyOf = (a: Action) => `${a.at}|${a.user}|${a.action}|${a.object}`;
  const entries = res.data?.entries ?? [];
  // De nouvelles actions en poussent d'autres hors de la première page : gardées, sinon elles
  // manqueraient entre elle et les plus anciennes.
  useEffect(() => {
    if (!res.data) return;
    const out = pushedOut(page.current, res.data.entries, keyOf);
    page.current = res.data.entries;
    // Rien après la première page (le reste a été purgé).
    if (!res.data.more) setOlder((o) => (o.length ? [] : o));
    else if (out.length) setOlder((o) => mergeLines(o, out, keyOf));
  }, [res.data]); // eslint-disable-line react-hooks/exhaustive-deps
  const fresh = new Set<string>();
  if (res.data) {
    if (seen.current) for (const a of entries) if (!seen.current.has(keyOf(a))) fresh.add(keyOf(a));
  }
  useEffect(() => {
    if (!res.data) return;
    const s = seen.current ?? new Set<string>();
    for (const a of res.data.entries) s.add(keyOf(a));
    seen.current = s;
  }, [res.data]);
  useEffect(() => {
    seen.current = null;
  }, [who, q]);
  const all = [...entries, ...older];
  const more = moreOld ?? res.data?.more ?? false;
  const loadMore = async () => {
    const last = all[all.length - 1];
    if (!last || loading) return;
    setLoading(true);
    try {
      const p = new URLSearchParams(params);
      p.set('before', String(last.at));
      const r = await api<{ entries: Action[]; more: boolean }>('GET', `/api/health/actions?${p}`);
      setOlder((o) => [...o, ...r.entries]);
      setMoreOld(r.more);
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setLoading(false);
    }
  };
  const people = res.data?.people ?? [];
  const where = (a: Action) => (a.domain === 'auth' ? t('Sign-in') : a.page ? pageLabel(a.page, names) : t(DOMAINS[a.domain] ?? a.domain));
  /** Les lignes de l'action, et de l'avant → après en face. */
  const rows = (a: Action): [React.ReactNode, React.ReactNode][] => {
    if (a.action === 'Purged') {
      const what = a.object
        .split(',')
        .map((x) => t(PURGED[x] ?? x))
        .join(', ');
      const period = a.detail === 'all' || !a.detail ? t('everything') : t('older than {n} d', { n: a.detail });
      return [[`${t('Purged')} : ${what} (${period})`, null]];
    }
    if (a.domain === 'auth') return [[`${t(a.action)}${a.object ? ` (${a.object})` : ''}${a.ip ? ` ${t('from {ip}', { ip: a.ip })}` : ''}`, null]];
    const head = `${t(a.action)}${a.object ? ` ${a.object}` : ''}`;
    const lines: [React.ReactNode, React.ReactNode][] = a.changes.map((c) => [[...(a.action === 'Changed' && a.object ? [a.object] : []), ...c.what].join(' › ') || a.object, <ChangeText c={c} />]);
    if (a.more) lines.push([`+${a.more}`, null]);
    // Une modification : ses valeurs suffisent ; autre chose : ce qui a été fait d'abord.
    return a.action === 'Changed' && lines.length ? lines : [[head, null], ...lines];
  };
  const peopleOptions = [{ value: 'all', label: t('All') }, ...people.map((p) => ({ value: p.id, label: p.name }))];
  return (
    <>
      <div className="mon-jbar">
        {people.length > 5 && <Dropdown className="mon-drop" value={who} options={peopleOptions} onChange={setWho} />}
        <label className="st-search mon-search">
          <Search size={14} />
          <input value={typed} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setTyped(e.target.value)} />
        </label>
      </div>
      <div className="mon-jwrap">
        <Table flat className="mon-jr">
          <thead>
            <tr>
              <th>{t('Time')}</th>
              <th>{t('Who')}</th>
              <th>{t('Where')}</th>
              <th>{t('Action')}</th>
              <th>{t('Before → after')}</th>
            </tr>
          </thead>
          <tbody>
            {all.map((a, i) => {
              const r = rows(a);
              return (
                <tr key={`${keyOf(a)}|${i}`} className={fresh.has(keyOf(a)) ? 'mon-new' : undefined}>
                  <td className="mon-tm">{stamp(a.at)}</td>
                  <td className="mon-who">
                    <span className="mon-who-c">
                      <Avatar id={a.user} name={a.name} size={20} />
                      {a.name}
                    </span>
                  </td>
                  <td className="mon-wh">{where(a)}</td>
                  <td>
                    {r.map(([x], k) => (
                      <div key={k} className="mon-chl">
                        {x}
                      </div>
                    ))}
                  </td>
                  <td className="mon-chg">
                    {r.map(([, y], k) => (
                      <div key={k} className="mon-chl">
                        {y}
                      </div>
                    ))}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
        {res.data && all.length === 0 && <div className="mon-none mon-pad">{t('No action')}</div>}
        {more && (
          <div className="mon-pad">
            <button type="button" className="st-btn small" disabled={loading} onClick={() => void loadMore()}>
              {t('Older lines')}
            </button>
          </div>
        )}
      </div>
      {people.length > 0 && people.length <= 5 && <Tabs<string> pos="bottom" bar label={t('Who')} value={who} items={peopleOptions.map((p) => ({ id: p.value, label: p.label }))} onChange={setWho} />}
    </>
  );
}

// ---------- Alertes ----------

/** Où : la partie concernée, d'après le genre d'alerte. */
function alertWhere(i: AlertItem, names: Record<string, string>): string {
  if (i.event === 'crash') return i.app ? (names[i.app] ?? i.app) : 'Core';
  const [kind, id] = i.key.split(':');
  if (i.event === 'app' || i.event === 'apps') return names[id] ?? id ?? t('Plugins');
  if (i.event === 'restart') return 'Core';
  if (i.event === 'clock') return t('Synchro');
  if (i.event === 'system') return /^(disk|store|space|limit|full-|rec-stop)/.test(kind) ? t('Storage') : t('Server');
  if (kind.startsWith('media')) return t('Network');
  if (kind.startsWith('stream')) return t('Flows');
  return 'SDI';
}

function alertText(i: AlertItem, names: Record<string, string>): string {
  if (i.event !== 'crash') return i.text;
  if (i.kind === 'stop') return t('The Core stopped unexpectedly (power cut, forced stop or crash)');
  if (i.kind === 'app') return t('{app} stopped by itself ({how})', { app: names[i.app ?? ''] ?? i.app ?? '', how: i.text });
  return t('The Core crashed: {message}', { message: i.text });
}

function Alerts({ names, items }: { names: Record<string, string>; items: AlertItem[] | null }) {
  const [state, setState] = useState<'all' | 'on' | 'off'>('all');
  // Les durées en cours avancent.
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 10_000);
    return () => clearInterval(id);
  }, []);
  const list = (items ?? []).filter((i) => state === 'all' || (state === 'on') === (i.end == null));
  const duration = (i: AlertItem) => {
    const end = i.end ?? Date.now();
    return end > i.since + 999 ? formatDuration((end - i.since) / 1000) : '—';
  };
  return (
    <>
      <div className="mon-jwrap">
        <Table flat className="mon-jr">
          <thead>
            <tr>
              <th>{t('Level')}</th>
              <th>{t('Where')}</th>
              <th>{t('Alert')}</th>
              <th>{t('Start')}</th>
              <th>{t('End')}</th>
              <th>{t('Duration')}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {list.map((i) => {
              const to = alertLink(i.key);
              return (
              <tr key={`${i.key}|${i.since}`} className={to ? 'click' : undefined} onClick={() => to && navigate(to)}>
                <td className="mon-lv">
                  <LevelBadge level={i.level === 'error' ? 'ERROR' : 'WARN'} />
                </td>
                <td className="mon-wh">{alertWhere(i, names)}</td>
                <td title={i.detail || undefined}>{alertText(i, names)}</td>
                <td className="mon-tm">{stamp(i.since)}</td>
                <td className="mon-tm">{i.end == null ? t('Ongoing') : stamp(i.end)}</td>
                <td className="mon-dur">{duration(i)}</td>
                <td className="act">
                  {to && i.end == null && (
                    <button type="button" className="st-btn small" onClick={(e) => (e.stopPropagation(), navigate(to))}>
                      {t('Adjust')} <ArrowRight size={13} />
                    </button>
                  )}
                </td>
              </tr>
              );
            })}
          </tbody>
        </Table>
        {items && list.length === 0 && <div className="mon-none mon-pad">{t('Nothing to report')}</div>}
      </div>
      <Tabs<'all' | 'on' | 'off'>
        pos="bottom"
        bar
        label={t('Filter')}
        value={state}
        items={[
          { id: 'all', label: tc('fem', 'All'), count: items?.length },
          { id: 'on', label: t('Ongoing'), count: items?.filter((i) => i.end == null).length },
          { id: 'off', label: t('Ended'), count: items?.filter((i) => i.end != null).length },
        ]}
        onChange={setState}
      />
    </>
  );
}

// ---------- Purger ----------

function PurgeDialog({ tab, onClose }: { tab: JournalTab; onClose: () => void }) {
  const [what, setWhat] = useState<string[]>([tab === 'direct' ? 'journal' : tab === 'actions' ? 'actions' : 'alerts']);
  const [age, setAge] = useState<'7' | '30' | 'all'>('30');
  const [busy, setBusy] = useState(false);
  const toggle = (w: string) => setWhat((l) => (l.includes(w) ? l.filter((x) => x !== w) : [...l, w]));
  const go = async () => {
    if (!what.length || busy) return;
    setBusy(true);
    try {
      await api('POST', '/api/health/purge', { what, days: age === 'all' ? null : Number(age) });
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  const opt = (w: string, label: string) => (
    <button type="button" aria-pressed={what.includes(w)} className={what.includes(w) ? 'on' : ''} onClick={() => toggle(w)}>
      {label}
    </button>
  );
  return (
    <div className="st-modal-back st-dialog-back" onPointerDown={() => !busy && onClose()}>
      <form
        className="st-modal st-dialog danger"
        role="dialog"
        aria-labelledby="mon-purge-title"
        onPointerDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          void go();
        }}
      >
        <header>
          <h2 id="mon-purge-title">{t('Purge')}</h2>
          <button type="button" className="st-icon-btn ghost" title={t('Close')} onClick={onClose}>
            <X size={16} />
          </button>
        </header>
        <div className="st-modal-body mon-purge">
          <div className="st-segmented" role="group">
            {opt('journal', t('Journal'))}
            {opt('actions', t('Actions'))}
            {opt('alerts', t('Ended alerts'))}
          </div>
          <Segmented<'7' | '30' | 'all'>
            value={age}
            options={[
              { value: '7', label: t('Older than 7 d') },
              { value: '30', label: t('Older than 30 d') },
              { value: 'all', label: t('Everything') },
            ]}
            onChange={setAge}
          />
          <div className="st-dialog-message">{t('Permanent.')}</div>
        </div>
        <footer>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn confirm" disabled={!what.length || busy}>
            {t('Purge')}
          </button>
        </footer>
      </form>
    </div>
  );
}
