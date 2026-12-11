// Les droits et l'accès d'une appli. Tout s'applique aussitôt (montré tout de suite, remis comme
// avant si refusé) et suit les changements faits ailleurs.
// - Droits : les groupes du Core à gauche, avec l'accès à l'appli à côté de leur nom ; les droits du
//   groupe choisi à droite (ceux que l'appli déclare, par rubrique ; l'accès d'une rubrique est son
//   interrupteur, ou implicite quand il n'y en a qu'une).
// - Accès : pour toute l'appli, les sources qu'elle voit (les mêmes pour tous ceux qui y ont accès)
//   et ses limites, les destinations du Core qu'elle pilote, les serveurs de stockage où elle envoie.
import { plainName } from '../icons';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Cable, Cast, Copy, HardDrive, Lock, Radio, Search, Users, Waves } from 'lucide-react';
import { Card, Dropdown, Empty, NumberField, Switch, t, tc, toast } from '@strata/ui';
import { api, revOf } from '../api';
import { friendly } from '../errors';
import { useResource } from '../resource';
import { navigate } from '../router';
import { SourceLogo } from './SourceIdentity';
import type { AppConf, ConfView, RightDecl } from './AppSettings';

type Reload = () => Promise<ConfView | void>;

/** Le type d'une source, pour sa colonne et les onglets du bas. */
function sourceType(kind: string, key: string): string {
  if (key.startsWith('aes67/')) return t('Sound');
  return ({ sdi: 'SDI', '2110': 'ST 2110', ndi: 'NDI', stream: tc('kind', 'Stream'), pattern: t('Test pattern'), audio: t('Sound'), mxl: 'MXL' } as Record<string, string>)[kind] ?? kind;
}
const typeRank = (label: string) => {
  const i = ['SDI', 'ST 2110', 'NDI', tc('kind', 'Stream'), t('Test pattern'), t('Sound'), 'MXL'].indexOf(label);
  return i < 0 ? 99 : i;
};

/**
 * Les réglages de l'appli, changés aussitôt : relus, changés, envoyés. Le changement se voit tout de
 * suite ; les interrupteurs sont bloqués pendant l'envoi ; refusé, tout revient comme avant.
 */
function useConfApply(id: string, view: ConfView, reload: Reload) {
  const [over, setOver] = useState<AppConf | null>(null);
  const [busy, setBusy] = useState(false);
  const conf = over ?? view.conf;
  const apply = async (fn: (c: AppConf) => AppConf) => {
    setOver(fn(structuredClone(conf)));
    setBusy(true);
    try {
      const fresh = await reload();
      const base = fresh ? fresh.conf : view.conf;
      await api('PUT', `/api/apps/${id}/conf`, fn(structuredClone(base)), { rev: revOf(`/api/apps/${id}/conf`) });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
      await reload();
    }
    setOver(null);
    setBusy(false);
  };
  return { conf, busy, apply };
}

/** Qui voit l'appli : tous les groupes (liste vide, sans `restricted`), ou ceux de `visible`. */
function seesOf(conf: AppConf) {
  return (g: string) => (!conf.restricted && conf.visible.length === 0) || conf.visible.includes(g);
}
function withSees(c: AppConf, groups: string[], g: string, on: boolean): AppConf {
  const cur = !c.restricted && c.visible.length === 0 ? groups : c.visible;
  const next = on ? [...new Set([...cur, g])] : cur.filter((x) => x !== g);
  // Tous les groupes : tout le monde (les comptes sans groupe aussi). Sinon l'accès est limité à
  // ceux cochés, même aucun : les administrateurs seuls.
  const { restricted: _, ...rest } = c;
  return next.length === groups.length ? { ...rest, visible: [] } : { ...rest, visible: next, restricted: true };
}

/** La liste des groupes (à gauche) : l'accès à côté du nom ; les administrateurs, toujours. */
function GroupList({ groups, sel, onSel, note, sees, setSees, busy }: {
  groups: { id: string; name: string }[];
  sel: string;
  onSel?: (id: string) => void;
  note: (id: string) => React.ReactNode;
  sees: (id: string) => boolean;
  setSees: (id: string, on: boolean) => void;
  busy: boolean;
}) {
  return (
    <nav className="acc-groups" aria-label={t('Groups')}>
      <div className="acc-group fixed" aria-disabled="true">
        <span className="acc-group-av">A</span>
        <span className="acc-group-txt">
          <b>{t('Administrators')}</b>
          <small>{t('Everything')}</small>
        </span>
        <span className="acc-group-always">{t('Always')}</span>
      </div>
      {groups.map((g) => {
        const on = sees(g.id);
        return (
          <div
            key={g.id}
            role={onSel ? 'button' : undefined}
            tabIndex={onSel ? 0 : undefined}
            className={`acc-group${g.id === sel ? ' on' : ''}${on ? '' : ' noacc'}${onSel ? '' : ' plain'}`}
            onClick={() => onSel?.(g.id)}
            onKeyDown={(e) => e.key === 'Enter' && onSel?.(g.id)}
          >
            <span className="acc-group-av">{g.name.slice(0, 1).toUpperCase()}</span>
            <span className="acc-group-txt">
              <b>{g.name}</b>
              <small>{on ? note(g.id) : t('No access')}</small>
            </span>
            <span onClick={(e) => e.stopPropagation()}>
              <Switch checked={on} disabled={busy} title={t('Access')} onChange={(v) => setSees(g.id, v)} />
            </span>
          </div>
        );
      })}
    </nav>
  );
}

function NoGroups() {
  return (
    <Card title={t('No group yet')}>
      <button type="button" className="st-btn small" onClick={() => navigate('/reglages/groupes')}>
        <Users size={13} /> {t('Groups')}
      </button>
    </Card>
  );
}

// ---------- Droits ----------

/** Le droit d'accès d'une rubrique : `<x>.access` (ou `access`), ou nommé « Accès » (comme le Core). */
export function isAccess(r: RightDecl): boolean {
  return r.id === 'access' || r.id.endsWith('.access') || ['accès', 'access'].includes(r.name.trim().toLowerCase());
}

/**
 * Les rubriques de l'appli, à l'écran. Une seule : ni en-tête ni droit d'accès (il suit l'accès du
 * groupe à l'appli, donné par le Core). Plusieurs : l'interrupteur de l'en-tête est l'accès à la
 * rubrique (sans droit d'accès : tous ses droits).
 */
export function rubricsOf(rights: RightDecl[]) {
  const out: { name: string; access?: RightDecl; list: RightDecl[] }[] = [];
  for (const r of rights) {
    const name = r.group ?? '';
    let g = out.find((x) => x.name === name);
    if (!g) out.push((g = { name, list: [] }));
    if (isAccess(r) && !g.access) g.access = r;
    else g.list.push(r);
  }
  return out;
}

export function RightsPage({ id, view, reload }: { id: string; appName: string; view: ConfView; reload: Reload }) {
  const { conf, busy, apply } = useConfApply(id, view, reload);
  const rights = view.manifest.rights ?? [];
  const defaults = rights.filter((r) => r.default).map((r) => r.id);
  const [sel, setSel] = useState(view.groups[0]?.id ?? '');
  const sees = seesOf(conf);
  const setSees = (g: string, on: boolean) => void apply((c) => withSees(c, view.groups.map((x) => x.id), g, on));
  const given = (g: string) => conf.rights[g] ?? defaults;
  const setGiven = (g: string, list: string[]) => void apply((c) => ({ ...c, rights: { ...c.rights, [g]: [...new Set(list)] } }));
  const rubrics = useMemo(() => rubricsOf(rights), [rights]);
  const single = rubrics.length === 1;
  // Ceux réglés ici (une seule rubrique : sans son accès).
  const shown = single ? rubrics[0].list : rights;
  if (view.groups.length === 0) return <NoGroups />;
  const list = (onSel?: (g: string) => void, selId = '') => (
    <GroupList
      groups={view.groups}
      sel={selId}
      onSel={onSel}
      busy={busy}
      sees={sees}
      setSees={setSees}
      note={(g) => (shown.length ? `${given(g).filter((r) => shown.some((x) => x.id === r)).length} / ${shown.length}` : '')}
    />
  );
  // Sans droits réglables : l'accès seul.
  if (shown.length === 0) return <div className="acc acc-solo">{list()}</div>;
  const group = view.groups.find((g) => g.id === sel) ?? view.groups[0];
  const mine = given(group.id);
  const others = view.groups.filter((g) => g.id !== group.id);
  const off = !sees(group.id) || busy;
  const line = (r: RightDecl, closed = false) => (
    <label key={r.id} className={`acc-line${closed ? ' off' : ''}`}>
      <span>{r.name}</span>
      <Switch checked={mine.includes(r.id)} disabled={off || closed} onChange={(on) => setGiven(group.id, on ? [...mine, r.id] : mine.filter((x) => x !== r.id))} />
    </label>
  );
  return (
    <div className="acc">
      {list(setSel, group.id)}
      <section className="acc-detail">
        <header className="acc-head">
          <h2>{group.name}</h2>
          <span className="st-spacer" />
          <button type="button" className="st-btn small" disabled={off} onClick={() => setGiven(group.id, rights.map((r) => r.id))}>
            {t('All')}
          </button>
          <button type="button" className="st-btn small" disabled={off} onClick={() => setGiven(group.id, [])}>
            {t('None')}
          </button>
          {others.length > 0 && (
            <Dropdown<string>
              className="acc-copy"
              value=""
              disabled={off}
              placeholder={t('Copy from…')}
              options={others.map((g) => ({ value: g.id, label: g.name, icon: <Copy size={13} /> }))}
              onChange={(from) => setGiven(group.id, given(from))}
            />
          )}
        </header>
        <div className={`acc-rubrics${sees(group.id) ? '' : ' dim'}`}>
          {single ? (
            <div className="acc-rubric">{shown.map((r) => line(r))}</div>
          ) : (
            rubrics.map((rb) => {
              const acc = rb.access;
              const open = !acc || mine.includes(acc.id);
              const all = rb.list.every((r) => mine.includes(r.id));
              return (
                <div key={rb.name || '-'} className="acc-rubric">
                  <div className="acc-rubric-head">
                    <b>{rb.name || t('Rights')}</b>
                    <span className="st-spacer" />
                    {acc ? (
                      <Switch checked={open} disabled={off} title={t('Access')} onChange={(on) => setGiven(group.id, on ? [...mine, acc.id] : mine.filter((x) => x !== acc.id))} />
                    ) : (
                      <Switch
                        checked={all}
                        disabled={off}
                        title={t('All')}
                        onChange={(on) => setGiven(group.id, on ? [...mine, ...rb.list.map((r) => r.id)] : mine.filter((x) => !rb.list.some((r) => r.id === x)))}
                      />
                    )}
                  </div>
                  {rb.list.map((r) => line(r, !open))}
                </div>
              );
            })
          )}
        </div>
      </section>
    </div>
  );
}

// ---------- Accès ----------

interface Quota {
  /** Les sources permises ; vide : toutes ; `['-']` : aucune. */
  allowed: string[];
  maxSources: number;
  maxCores: number;
}
const NONE = '-';
const noQuota: Quota = { allowed: [], maxSources: 0, maxCores: 0 };

/** Les onglets du bas : « Toutes » puis les types présents, avec leur nombre. */
function BottomTabs({ items, value, onChange }: { items: { id: string; label: string; n: number }[]; value: string; onChange: (v: string) => void }) {
  return (
    <nav className="core-bottom-tabs" aria-label={t('Filter')}>
      {items.map((x) => (
        <button key={x.id} type="button" className={value === x.id ? 'on' : undefined} aria-pressed={value === x.id} onClick={() => onChange(x.id)}>
          {x.label}
          <small>{x.n}</small>
        </button>
      ))}
    </nav>
  );
}

function typeTabs<T>(rows: T[], typeOf: (r: T) => string, rank: (l: string) => number) {
  const n = new Map<string, number>();
  for (const r of rows) n.set(typeOf(r), (n.get(typeOf(r)) ?? 0) + 1);
  return [{ id: '', label: tc('fem', 'All'), n: rows.length }, ...[...n.keys()].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b)).map((k) => ({ id: k, label: k, n: n.get(k) ?? 0 }))];
}

function SearchBox({ q, setQ }: { q: string; setQ: (v: string) => void }) {
  return (
    <label className="st-search acc-find">
      <Search size={14} />
      <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
    </label>
  );
}

/** Les sources de l'appli (les mêmes pour tous ceux qui y ont accès) et ses limites. */
function SourcesPane({ id, appName, sources }: { id: string; appName: string; sources: ConfView['sources'] }) {
  const res = useResource<{ quotas: Record<string, Quota> }>('/api/sources/quotas', 'sources', { quiet: true });
  const [over, setOver] = useState<Quota | null>(null);
  const [busy, setBusy] = useState(false);
  const [q, setQ] = useState('');
  const [type, setType] = useState('');
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const base = res.data ? { ...noQuota, ...(res.data.quotas[id] ?? {}) } : null;
  const cur = over ?? base;
  if (!cur) return null;
  const write = async (fn: (x: Quota) => Quota) => {
    setOver(fn(cur));
    setBusy(true);
    try {
      const fresh = await res.reload();
      await api('PUT', '/api/sources/quotas', { app: id, ...fn({ ...noQuota, ...(fresh?.quotas[id] ?? {}) }) });
      await res.reload();
    } catch (e) {
      toast(friendly(e), 'error');
      await res.reload().catch(() => {});
    }
    setOver(null);
    setBusy(false);
  };
  // Les limites : montrées aussitôt, envoyées quand on s'arrête (molette, glisser).
  const setLimit = (patch: Partial<Quota>) => {
    setOver((o) => ({ ...(o ?? cur), ...patch }));
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void write((x) => ({ ...x, ...patch })), 600);
  };
  const all = cur.allowed.length === 0;
  const has = (k: string) => all || cur.allowed.includes(k);
  const toggle = (k: string, on: boolean) =>
    void write((x) => {
      const now = x.allowed.length === 0 ? sources.map((s) => s.key) : x.allowed.filter((y) => y !== NONE);
      const next = on ? [...new Set([...now, k])] : now.filter((y) => y !== k);
      return { ...x, allowed: sources.every((s) => next.includes(s.key)) ? [] : next.length ? next : [NONE] };
    });
  const typed = sources.map((s) => ({ ...s, type: sourceType(s.kind, s.key) }));
  const tabs = typeTabs(typed, (s) => s.type, typeRank);
  const kind = tabs.some((x) => x.id === type) ? type : '';
  const needle = q.trim().toLowerCase();
  const rows = typed.filter((s) => (!kind || s.type === kind) && (!needle || s.label.toLowerCase().includes(needle)));
  return (
    <>
      <div className="acc-bar">
        <SearchBox q={q} setQ={setQ} />
        <span className="st-spacer" />
        <span className="acc-lim">
          {t('Simultaneous max')}
          <NumberField value={cur.maxSources} min={0} max={1000} onChange={(v) => setLimit({ maxSources: Math.round(v) })} />
        </span>
        <span className="acc-lim">
          {t('Cores max')}
          <NumberField value={cur.maxCores} min={0} max={1024} step={0.5} precision={1} onChange={(v) => setLimit({ maxCores: v })} />
        </span>
      </div>
      {sources.length === 0 ? (
        <Empty text={t('No source on this server yet.')} />
      ) : (
        <div className="acc-wrap">
          <table className="acc-tbl">
            <thead>
              <tr>
                <th>{t('Source')}</th>
                <th className="l">{t('Type')}</th>
                <th>{appName}</th>
              </tr>
            </thead>
            <tbody>
              <tr className="all">
                <td>{tc('fem', 'All')}</td>
                <td />
                <td>
                  <Switch checked={all} disabled={busy} onChange={(on) => void write((x) => ({ ...x, allowed: on ? [] : [NONE] }))} />
                </td>
              </tr>
              {rows.map((s) => (
                <tr key={s.key}>
                  <td>
                    <span className="acc-srcname">
                      <SourceLogo s={{ label: s.label }} size={28} />
                      <b>{s.label}</b>
                    </span>
                  </td>
                  <td className="l acc-type">{s.type}</td>
                  <td>
                    <Switch checked={has(s.key)} disabled={busy} onChange={(on) => toggle(s.key, on)} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {sources.length > 0 && <BottomTabs items={tabs} value={kind} onChange={setType} />}
    </>
  );
}

const DEST_TYPES: { kind: string; label: () => string; icon: React.ReactNode }[] = [
  { kind: 'ndi', label: () => 'NDI', icon: <Radio size={15} /> },
  { kind: 'sdi', label: () => 'SDI', icon: <Cable size={15} /> },
  { kind: '2110', label: () => 'ST 2110', icon: <Waves size={15} /> },
  { kind: 'stream', label: () => tc('kind', 'Stream'), icon: <Cast size={15} /> },
];

/** Les destinations du Core qu'elle pilote ; une sortie matérielle tenue par une autre appli : grisée. */
function DestsPane({ id, appName, view, conf, busy, apply }: { id: string; appName: string; view: ConfView; conf: AppConf; busy: boolean; apply: (fn: (c: AppConf) => AppConf) => Promise<void> }) {
  const [q, setQ] = useState('');
  const [type, setType] = useState('');
  const list = view.outputs.map((o) => ({ ...o, kind: o.kind ?? 'stream' }));
  const label = (k: string) => DEST_TYPES.find((x) => x.kind === k)?.label() ?? k;
  const tabs = [
    { id: '', label: tc('fem', 'All'), n: list.length },
    ...DEST_TYPES.filter((x) => list.some((o) => o.kind === x.kind)).map((x) => ({ id: x.kind, label: x.label(), n: list.filter((o) => o.kind === x.kind).length })),
  ];
  const kind = tabs.some((x) => x.id === type) ? type : '';
  const needle = q.trim().toLowerCase();
  const rows = list.filter((o) => (!kind || o.kind === kind) && (!needle || o.name.toLowerCase().includes(needle) || o.url.toLowerCase().includes(needle)));
  const mine = conf.outputs ?? [];
  return (
    <>
      <div className="acc-bar">
        <SearchBox q={q} setQ={setQ} />
      </div>
      {list.length === 0 ? (
        <Empty icon={Cast} text={t('No destination')} />
      ) : (
        <div className="acc-wrap">
          <table className="acc-tbl">
            <thead>
              <tr>
                <th>{t('Destination')}</th>
                <th className="l">{t('Address')}</th>
                <th className="l">{t('Reserved')}</th>
                <th>{appName}</th>
              </tr>
            </thead>
            <tbody>
              {DEST_TYPES.filter((d) => rows.some((o) => o.kind === d.kind)).map((d) => [
                <tr key={`g-${d.kind}`} className="grp">
                  <td colSpan={4}>{label(d.kind)}</td>
                </tr>,
                ...rows
                  .filter((o) => o.kind === d.kind)
                  .map((o) => {
                    // Une sortie NDI, SDI ou ST 2110 n'est pilotée que par une appli.
                    const other = o.kind !== 'stream' ? (o.heldBy ?? []).filter((h) => h.id !== id) : [];
                    return (
                      <tr key={o.id}>
                        <td>
                          <span className="acc-srcname">
                            <span className="acc-ico">{d.icon}</span>
                            <b>{o.name}</b>
                          </span>
                        </td>
                        <td className="l st-mono st-muted acc-addr" title={o.url}>
                          {o.url}
                        </td>
                        <td className="l">
                          {other.length > 0 && (
                            <span className="acc-held">
                              <Lock size={12} /> {other.map((h) => plainName(h.name)).join(', ')}
                            </span>
                          )}
                        </td>
                        <td>
                          <Switch
                            checked={mine.includes(o.id)}
                            disabled={busy || other.length > 0}
                            onChange={(on) => void apply((c) => ({ ...c, outputs: on ? [...new Set([...(c.outputs ?? []), o.id])] : (c.outputs ?? []).filter((x) => x !== o.id) }))}
                          />
                        </td>
                      </tr>
                    );
                  }),
              ])}
            </tbody>
          </table>
        </div>
      )}
      {list.length > 0 && <BottomTabs items={tabs} value={kind} onChange={setType} />}
    </>
  );
}

/** Les serveurs de stockage où elle peut envoyer. */
function StorePane({ appName, view, conf, busy, apply }: { appName: string; view: ConfView; conf: AppConf; busy: boolean; apply: (fn: (c: AppConf) => AppConf) => Promise<void> }) {
  if (view.servers.length === 0) return <Empty icon={HardDrive} text={t('No storage server yet: add one in Storage servers.')} />;
  return (
    <div className="acc-wrap">
      <table className="acc-tbl">
        <thead>
          <tr>
            <th>{t('Server')}</th>
            <th className="l">{t('Address')}</th>
            <th>{appName}</th>
          </tr>
        </thead>
        <tbody>
          {view.servers.map((s) => (
            <tr key={s.id}>
              <td>
                <span className="acc-srcname">
                  <span className="acc-ico">
                    <HardDrive size={15} />
                  </span>
                  <b>{s.name}</b>
                </span>
              </td>
              <td className="l st-mono st-muted acc-addr" title={s.address}>
                {s.address}
              </td>
              <td>
                <Switch
                  checked={conf.sends.includes(s.id)}
                  disabled={busy}
                  onChange={(on) => void apply((c) => ({ ...c, sends: on ? [...new Set([...c.sends, s.id])] : c.sends.filter((x) => x !== s.id) }))}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Les sous-onglets de l'accès : ceux de ce que l'appli déclare. */
export function accessTabs(m: ConfView['manifest']): { id: 'sources' | 'dest' | 'store'; label: string }[] {
  return [
    ...(m.scopes?.sources || m.scopes?.app_sources ? [{ id: 'sources' as const, label: t('Sources') }] : []),
    ...(m.outputs ? [{ id: 'dest' as const, label: t('Destinations') }] : []),
    ...(m.sends ? [{ id: 'store' as const, label: t('Storage') }] : []),
  ];
}

export function AccessTab({ id, appName, view, reload }: { id: string; appName: string; view: ConfView; reload: Reload }) {
  const { conf, busy, apply } = useConfApply(id, view, reload);
  const subs = accessTabs(view.manifest);
  const [sub0, setSub] = useState<string>(subs[0]?.id ?? '');
  const sub = subs.some((x) => x.id === sub0) ? sub0 : subs[0]?.id;
  if (!sub) return null;
  return (
    <>
      {subs.length > 1 && (
        <div className="acc-subs">
          <div className="st-tabs st-subtabs" role="tablist">
            {subs.map((x) => (
              <button key={x.id} type="button" role="tab" aria-selected={x.id === sub} className={x.id === sub ? 'on' : ''} onClick={() => setSub(x.id)}>
                {x.label}
              </button>
            ))}
          </div>
        </div>
      )}
      {sub === 'sources' && <SourcesPane id={id} appName={appName} sources={view.sources} />}
      {sub === 'dest' && <DestsPane id={id} appName={appName} view={view} conf={conf} busy={busy} apply={apply} />}
      {sub === 'store' && <StorePane appName={appName} view={view} conf={conf} busy={busy} apply={apply} />}
    </>
  );
}
