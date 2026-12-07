// Réglages › Surveillance › Journal : plantages, erreurs et avertissements du dernier jour regroupés,
// le journal du Core et des plugins (30 jours), l'export pour le support.
import { plainName } from '../../icons';
import { useEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, CircleAlert, Download, ListTree, ScrollText, Search, Server, TriangleAlert, Zap } from 'lucide-react';
import { Badge, Dot, Dropdown, Segmented, formatDateTime, formatDuration, t, timeAgo, toast, type DropOption } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';

interface Crash {
  at: number;
  kind: 'panic' | 'stop' | 'app';
  app: string;
  version: string;
  message: string;
  location: string;
  backtrace: string;
  uptimeSecs: number;
  log?: string[];
}

interface Incident {
  level: 'CRASH' | 'ERROR' | 'WARN';
  cat: string;
  app: string;
  title: string;
  detail: string;
  first: number;
  last: number;
  count: number;
  crash?: Crash;
}

interface Summary {
  version: string;
  uptimeSecs: number;
  crashes: number;
  lastCrash?: number | null;
  unseenCrash: boolean;
  errors: number;
  warnings: number;
  incidents: Incident[];
}

interface Line {
  at: number;
  level: string;
  cat: string;
  target: string;
  msg: string;
  fields?: string;
}

const CATS: Record<string, string> = { server: 'Server', hardware: 'Hardware', apps: 'Plugins', users: 'People', updates: 'Updates', app: 'Plugin' };
const LEVEL_TONE: Record<string, 'bad' | 'warn' | undefined> = { CRASH: 'bad', ERROR: 'bad', WARN: 'warn' };
const LEVEL_TEXT: Record<string, string> = { CRASH: 'Crash', ERROR: 'Error', WARN: 'Warning', INFO: 'Info' };

function crashTitle(c: Crash, names: Record<string, string>) {
  if (c.kind === 'stop') return t('The Core stopped unexpectedly (power cut, forced stop or crash)');
  if (c.kind === 'app') return t('{app} stopped by itself ({how})', { app: names[c.app] ?? c.app, how: c.message });
  return t('The Core crashed: {message}', { message: c.message });
}

/** Le niveau d'une ligne : sa pastille et son nom. */
function Level({ level }: { level: string }) {
  return (
    <span className="mon-lvl">
      <Dot tone={LEVEL_TONE[level]} />
      {t(LEVEL_TEXT[level] ?? level)}
    </span>
  );
}

function IncidentRow({ i, names }: { i: Incident; names: Record<string, string> }) {
  const [open, setOpen] = useState(false);
  const where = i.cat === 'app' ? (names[i.app] ?? i.app) : t(CATS[i.cat] ?? i.cat);
  const title = i.crash ? crashTitle(i.crash, names) : i.title;
  const more = i.crash ? i.crash.backtrace || (i.crash.log ?? []).join('\n') : '';
  return (
    <div className="mon-inc">
      <button type="button" className="mon-inc-head" aria-expanded={more ? open : undefined} onClick={() => more && setOpen((o) => !o)}>
        <span className="mon-chev">{more && (open ? <ChevronDown size={14} /> : <ChevronRight size={14} />)}</span>
        <Level level={i.level} />
        <span className="mon-t">{title}</span>
        <span className="mon-where">{where}</span>
        <span className="mon-w">{i.count > 1 ? t('{n} times, last {when}', { n: i.count, when: timeAgo(i.last) }) : timeAgo(i.last)}</span>
      </button>
      {i.detail && <div className="st-mono mon-inc-more mon-detail">{i.detail}</div>}
      {open && more && <pre className="core-pre mon-inc-more">{more}</pre>}
    </div>
  );
}

export function JournalPage() {
  const [sum, setSum] = useState<Summary | null>(null);
  const [names, setNames] = useState<Record<string, string>>({});
  const [lines, setLines] = useState<Line[]>([]);
  const [more, setMore] = useState(false);
  const [level, setLevel] = useState<'info' | 'warn' | 'error'>('warn');
  const [cat, setCat] = useState('all');
  const [days, setDays] = useState('1');
  const [q, setQ] = useState('');

  useEffect(() => {
    api<Summary>('GET', '/api/health/summary')
      .then((s) => {
        setSum(s);
        if (s.unseenCrash) void api('POST', '/api/health/seen').catch(() => {});
      })
      .catch(() => {});
    api<{ apps: { id: string; name: string }[] }>('GET', '/api/apps')
      .then((r) => setNames(Object.fromEntries(r.apps.map((a) => [a.id, plainName(a.name)]))))
      .catch(() => {});
  }, []);

  const query = (before?: number) => {
    const p = new URLSearchParams({ level, days, limit: '200' });
    if (cat !== 'all') p.set('cat', cat);
    if (q.trim()) p.set('q', q.trim());
    if (before) p.set('before', String(before));
    return `/api/health/journal?${p}`;
  };
  // Le numéro de la lecture qui compte : un autre filtre (ou la page quittée) l'augmente, et une
  // réponse arrivée trop tard (d'un filtre précédent) est ignorée.
  const seq = useRef(0);
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    const mine = ++seq.current;
    setLoading(false);
    const id = setTimeout(() => {
      api<{ lines: Line[]; more: boolean }>('GET', query())
        .then((r) => {
          if (mine !== seq.current) return;
          setLines(r.lines);
          setMore(r.more);
        })
        .catch(() => {});
    }, 250);
    return () => {
      clearTimeout(id);
      seq.current++;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [level, cat, days, q]);
  const loadMore = async () => {
    const last = lines[lines.length - 1];
    if (!last || loading) return;
    const mine = seq.current;
    setLoading(true);
    try {
      const r = await api<{ lines: Line[]; more: boolean }>('GET', query(last.at));
      if (mine !== seq.current) return;
      setLines((l) => [...l, ...r.lines]);
      setMore(r.more);
    } catch (e) {
      if (mine === seq.current) toast(friendly(e), 'error');
    } finally {
      if (mine === seq.current) setLoading(false);
    }
  };

  const catOptions: DropOption<string>[] = [
    { value: 'all', label: t('Everything') },
    ...['server', 'hardware', 'apps', 'users', 'updates'].map((c) => ({ value: c, label: t(CATS[c]) })),
    ...Object.entries(names).map(([id, name]) => ({ value: `app:${id}`, label: name })),
  ];
  const where = (l: Line) => (l.cat === 'app' ? (names[l.target] ?? l.target) : t(CATS[l.cat] ?? l.cat));

  const filters = (
    <div className="mon-filters">
      <Segmented<'info' | 'warn' | 'error'>
        value={level}
        options={[
          { value: 'error', label: t('Errors') },
          { value: 'warn', label: t('Warnings') },
          { value: 'info', label: t('Everything') },
        ]}
        onChange={setLevel}
      />
      <Dropdown className="mon-drop" value={cat} options={catOptions} onChange={setCat} />
      <Segmented<string>
        value={days}
        options={[
          { value: '1', label: t('24 h') },
          { value: '7', label: t('7 days') },
          { value: '30', label: t('30 days') },
        ]}
        onChange={setDays}
      />
      <label className="st-search mon-search">
        <Search size={14} />
        <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
      </label>
    </div>
  );

  return (
    <>
      <PageHero
        icon={<ScrollText size={26} />}
        title={t('Journal')}
        actions={
          <a className="st-btn primary" href="/api/health/export" download>
            <Download size={14} /> {t('Export for the support')}
          </a>
        }
      />
      <Bento>
        <Tile icon={<Zap size={15} />} title={t('Crashes')}>
          <div className="mon-kpi">{sum?.crashes ?? '—'}</div>
          <div className="mon-sub">
            {t('30 days')}
            {sum?.lastCrash ? ` · ${t('last {when}', { when: timeAgo(sum.lastCrash) })}` : ''}
          </div>
        </Tile>
        <Tile icon={<CircleAlert size={15} />} title={t('Errors')}>
          <div className="mon-kpi">{sum?.errors ?? '—'}</div>
          <div className="mon-sub">{t('24 h')}</div>
        </Tile>
        <Tile icon={<TriangleAlert size={15} />} title={t('Warnings')}>
          <div className="mon-kpi">{sum?.warnings ?? '—'}</div>
          <div className="mon-sub">{t('24 h')}</div>
        </Tile>
        <Tile icon={<Server size={15} />} title="Core">
          <div className="mon-kv">
            <span>{t('Version')}</span>
            <span className="st-mono">{sum?.version ?? '—'}</span>
          </div>
          <div className="mon-kv">
            <span>{t('Running for')}</span>
            <span>{sum ? formatDuration(sum.uptimeSecs) : '—'}</span>
          </div>
        </Tile>
        <Tile icon={<TriangleAlert size={15} />} title={t('Incidents')} span={4} right={<Badge>{sum?.incidents.length ?? 0}</Badge>}>
          {!sum || sum.incidents.length === 0 ? (
            <div className="mon-none">{t('Nothing to report')}</div>
          ) : (
            <div className="mon-incs">
              {sum.incidents.map((i, k) => (
                <IncidentRow key={k} i={i} names={names} />
              ))}
            </div>
          )}
        </Tile>
        <Tile icon={<ListTree size={15} />} title={t('Journal')} span={4} className="mon-jtile" right={filters}>
          {lines.length === 0 ? (
            <div className="mon-none">{t('No line')}</div>
          ) : (
            <div className="mon-journal">
              <table className="mon-jt">
                <tbody>
                  {lines.map((l, i) => (
                    <tr key={i}>
                      <td className="st-mono mon-tm">{formatDateTime(l.at)}</td>
                      <td className="mon-lv">
                        <Level level={l.level} />
                      </td>
                      <td className="mon-wh">{where(l)}</td>
                      <td>
                        {l.msg}
                        {l.fields && <span className="st-mono mon-fields"> {l.fields}</span>}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {more && (
            <div>
              <button type="button" className="st-btn small" disabled={loading} onClick={() => void loadMore()}>
                {t('Older lines')}
              </button>
            </div>
          )}
        </Tile>
      </Bento>
    </>
  );
}
