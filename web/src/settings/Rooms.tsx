// Réglages › Production › Régies : chaque régie et ce qu'elle se réserve chez les plugins (players,
// recorders, sorties). Le Core ne garde rien : chaque plugin décrit ses choix par régie dans un champ
// `sets` d'une section `place: "newsroom/rooms"` (docs/APPLIS.md) ; la page les réunit par nom de
// régie et renvoie à chacun sa part (PUT /api/apps/<id>/settings), toutes les régies dans chacun.
import { useEffect, useMemo, useState } from 'react';
import { Check, CircleDot, Monitor, MonitorPlay, Play, Plus, Trash2, X } from 'lucide-react';
import { Empty, PageHead, SaveBar, confirmDialog, openContextMenu, promptDialog, t, toast, type MenuEntry } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { usePoll } from '../poll';
import type { SettingField, SettingsDoc } from './AppSettings';

interface MosChannel {
  id: string;
  name: string;
  kind?: string;
}
interface MosApp {
  id: string;
  name: string;
  kind: string | null;
  channels: MosChannel[];
}
interface MosState {
  apps: MosApp[];
  settingsOf?: string[];
}

type Cat = 'play' | 'rec' | 'gfx' | 'out';

/** Un choix d'un plugin : `app` règle le champ `field`, qui coche `value`. */
interface Item {
  key: string;
  app: string;
  field: string;
  value: string;
  name: string;
  tag: string;
  /** Le titre de son groupe dans « Ajouter ». */
  group: string;
  cat: Cat;
}

interface Room {
  name: string;
  items: string[];
  /** Ses postes (identifiants). */
  stations: string[];
}

interface Station {
  id: string;
  name: string;
  rooms: string[];
  lastSeen: number | null;
}

/** Un champ `sets` d'un plugin, et sa valeur reçue. */
interface SetsField {
  app: string;
  key: string;
  value: Room[];
}

const keyOf = (app: string, field: string, value: string) => `${app}\u0001${field}\u0001${value}`;

const TAGS: Record<string, string> = { 'ST 2110': '2110', Graphics: 'GFX', Restream: 'STR', LiveCut: 'LC', Newsroom: 'NR' };

/** L'étiquette courte d'un choix : « Air », « SDI », « GFX ». */
const tagOf = (s: string) => TAGS[s] ?? (s.length <= 4 ? s : s.slice(0, 3).toUpperCase());

function catOf(kind: string): Cat {
  if (kind === 'player' || kind === 'video' || kind === 'playout') return 'play';
  if (kind === 'recorder' || kind === 'record') return 'rec';
  if (kind === 'graphics' || kind === 'cg') return 'gfx';
  return 'out';
}

/** Les choix de tous les plugins, leurs champs `sets` et les régies qu'ils nomment. */
function gather(docs: Record<string, SettingsDoc>, mos: MosApp[], stations: Station[]) {
  const items = new Map<string, Item>();
  const fields: SetsField[] = [];
  const names: string[] = [];
  // Newsroom d'abord : ses régies sont celles des conducteurs.
  const apps = Object.keys(docs).sort((a, b) => Number(b === 'newsroom') - Number(a === 'newsroom') || a.localeCompare(b));
  for (const app of apps) {
    for (const s of docs[app].sections.filter((x) => x.place === 'newsroom/rooms')) {
      for (const c of s.cards) {
        for (const f of c.fields.filter((x): x is SettingField => x.type === 'sets')) {
          for (const o of f.options ?? []) {
            const kind = (o as { kind?: string }).kind;
            const [conn, ch] = o.value.split('/');
            const m = ch !== undefined ? mos.find((x) => x.id === conn) : undefined;
            const channel = m?.channels.find((x) => x.id === ch);
            const cat = catOf(kind ?? channel?.kind ?? m?.kind ?? '');
            const group = m ? plainName(m.name) : o.group || plainName(app);
            items.set(keyOf(app, f.key, o.value), {
              key: keyOf(app, f.key, o.value),
              app,
              field: f.key,
              value: o.value,
              name: o.label || o.value,
              tag: tagOf(m ? plainName(m.name) : o.group || app),
              group,
              cat,
            });
          }
          const value = (Array.isArray(f.value) ? f.value : []) as Room[];
          fields.push({ app, key: f.key, value });
          for (const r of value) {
            if (r.name && !names.includes(r.name)) names.push(r.name);
            for (const v of r.items ?? []) {
              const k = keyOf(app, f.key, v);
              if (!items.has(k)) items.set(k, { key: k, app, field: f.key, value: v, name: v, tag: '?', group: plainName(app), cat: 'out' });
            }
          }
        }
      }
    }
  }
  // Les voies MOS de chaque plugin (players, recorders…) : gardées dans le champ du plugin s'il en a
  // un, sinon dans celui de Newsroom (`<plugin>/<voie>`) ; Newsroom reçoit aussi une copie des
  // premières (`twin`), pour envoyer ses conducteurs aux régies.
  const nr = fields.find((f) => f.app === 'newsroom');
  const twin = new Map<string, string>();
  for (const m of mos) {
    const own = fields.find((f) => f.app === m.id);
    for (const ch of m.channels ?? []) {
      const [field, value] = own ? [own, ch.id] : nr ? [nr, `${m.id}/${ch.id}`] : [null, ''];
      if (!field) continue;
      const k = keyOf(field.app, field.key, value);
      if (own && nr) twin.set(k, `${m.id}/${ch.id}`);
      const had = items.get(k);
      if (had && had.tag !== '?') {
        if (had.cat === 'out') had.cat = catOf(ch.kind ?? m.kind ?? '');
        continue;
      }
      const name = plainName(m.name);
      items.set(k, { key: k, app: field.app, field: field.key, value, name: ch.name || ch.id, tag: tagOf(name), group: name, cat: catOf(ch.kind ?? m.kind ?? '') });
    }
  }
  // La copie chez Newsroom d'une voie gardée par son plugin : la même ligne.
  const alias = new Map<string, string>();
  if (nr) for (const [k, v] of twin) alias.set(keyOf(nr.app, nr.key, v), k);
  for (const k of alias.keys()) items.delete(k);
  const rooms: Room[] = names.map((name) => ({
    name,
    items: [...new Set(fields.flatMap((f) => (f.value.find((r) => r.name === name)?.items ?? []).map((v) => keyOf(f.app, f.key, v))).map((k) => alias.get(k) ?? k))],
    stations: stations.filter((st) => st.rooms.includes(name)).map((st) => st.id),
  }));
  for (const st of stations)
    for (const name of st.rooms)
      if (!rooms.some((r) => r.name === name)) rooms.push({ name, items: [], stations: stations.filter((x) => x.rooms.includes(name)).map((x) => x.id) });
  return { items, fields, rooms, twin };
}

/** La valeur d'un champ pour ces régies : toutes, avec leurs choix de ce champ (Newsroom : avec la
 * copie des voies gardées par leur plugin). */
const valueFor = (f: SetsField, rooms: Room[], items: Map<string, Item>, twin: Map<string, string>) =>
  rooms.map((r) => ({
    name: r.name.trim(),
    items: [
      ...new Set([
        ...r.items
          .map((k) => items.get(k))
          .filter((i): i is Item => !!i && i.app === f.app && i.field === f.key)
          .map((i) => i.value),
        ...(f.app === 'newsroom' ? r.items.map((k) => twin.get(k)).filter((v): v is string => !!v) : []),
      ]),
    ],
  }));

const COLS: { cat: Cat[]; title: string; icon: typeof Play }[] = [
  { cat: ['play'], title: 'Players', icon: Play },
  { cat: ['rec'], title: 'Recorders', icon: CircleDot },
  { cat: ['gfx', 'out'], title: 'Outputs', icon: MonitorPlay },
];

export function RoomsPage() {
  const st = usePoll<MosState>('/api/mos', 10000);
  const ids = (st?.settingsOf ?? []).join(',');
  const ready = !!st;
  const [docs, setDocs] = useState<Record<string, SettingsDoc> | null>(null);
  const [rooms, setRooms] = useState<Room[] | null>(null);
  const [sel, setSel] = useState(0);
  const [saving, setSaving] = useState(false);
  const [sts, setSts] = useState<{ stations: Station[]; here: string | null } | null>(null);
  const loadStations = () =>
    api<{ stations: Station[]; here: string | null }>('GET', '/api/stations')
      .then(setSts)
      .catch(() => setSts({ stations: [], here: null }));
  useEffect(() => void loadStations(), []);
  useEffect(() => {
    if (!ready) return;
    let gone = false;
    void Promise.all(
      ids
        .split(',')
        .filter(Boolean)
        .map(async (id) => [id, await api<SettingsDoc>('GET', `/api/apps/${id}/settings`).catch(() => null)] as const),
    ).then((all) => {
      if (!gone) setDocs(Object.fromEntries(all.filter((x): x is readonly [string, SettingsDoc] => !!x[1])));
    });
    return () => {
      gone = true;
    };
  }, [ids, ready]);
  const g = useMemo(() => (docs && sts ? gather(docs, st?.apps ?? [], sts.stations) : null), [docs, st?.apps, sts]);
  if (!g) return <PageHead title={t('Control rooms')} />;
  const list = rooms ?? g.rooms;
  const dirty = !!rooms && JSON.stringify(rooms) !== JSON.stringify(g.rooms);
  const cur = list[Math.min(sel, list.length - 1)] ?? null;
  const at = cur ? list.indexOf(cur) : -1;
  const edit = (next: Room[]) => setRooms(next);
  const owner = (k: string) => list.find((r) => r.items.includes(k));
  const count = (r: Room, cats: Cat[]) => r.items.filter((k) => cats.includes(g.items.get(k)?.cat ?? 'out')).length;

  const add = () => {
    const base = t('Control room');
    let n = 0;
    let name = '';
    do name = `${base} ${String.fromCharCode(65 + n++)}`;
    while (list.some((r) => r.name === name));
    edit([...list, { name, items: [], stations: [] }]);
    setSel(list.length);
  };
  const remove = async () => {
    if (!cur) return;
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: cur.name }), confirm: t('Delete'), danger: true }))) return;
    edit(list.filter((r) => r !== cur));
    setSel(Math.max(0, at - 1));
  };
  const toggle = (k: string) => {
    if (!cur) return;
    const items = cur.items.includes(k) ? cur.items.filter((x) => x !== k) : [...cur.items, k];
    edit(list.map((r) => (r === cur ? { ...r, items } : r)));
  };
  const pick = (e: React.MouseEvent, cats: Cat[]) => {
    if (!cur) return;
    const all = [...g.items.values()].filter((i) => cats.includes(i.cat) && i.tag !== '?');
    const groups = [...new Set(all.map((i) => i.group))];
    const entries: MenuEntry[] = [];
    for (const gr of groups) {
      entries.push({ note: gr });
      for (const i of all.filter((x) => x.group === gr)) {
        const o = owner(i.key);
        const mine = o === cur;
        entries.push({
          label: i.name,
          icon: mine ? <Check size={14} /> : <span style={{ width: 14 }} />,
          side: o && !mine ? o.name : undefined,
          disabled: !!o && !mine,
          onClick: () => toggle(i.key),
        });
      }
    }
    if (!entries.length) entries.push({ note: t('None') });
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu({ clientX: r.right - 240, clientY: r.bottom + 4 }, entries);
  };

  // Les postes : cet ordinateur déclaré (tout de suite), mis dans la régie ou retiré (à enregistrer).
  const stationOf = (id: string) => sts?.stations.find((x) => x.id === id);
  const toggleStation = (id: string) => {
    if (!cur) return;
    const stations = cur.stations.includes(id) ? cur.stations.filter((x) => x !== id) : [...cur.stations, id];
    edit(list.map((r) => (r === cur ? { ...r, stations } : r)));
  };
  const declareHere = async () => {
    if (!cur) return;
    const name = await promptDialog({ title: t('Declare this computer'), label: t('Name'), placeholder: t('Station 1'), confirm: t('Declare') });
    if (!name?.trim()) return;
    try {
      const saved = g.rooms.some((r) => r.name === cur.name);
      const x = await api<Station>('POST', '/api/stations', { name: name.trim(), rooms: saved ? [cur.name] : [] });
      if (rooms) edit(list.map((r) => (r === cur ? { ...r, stations: [...r.stations, x.id] } : r)));
      else if (!saved) setRooms(list.map((r) => (r === cur ? { ...r, stations: [...r.stations, x.id] } : r)));
      await loadStations();
    } catch (err) {
      toast(friendly(err), 'error');
    }
  };
  const pickStation = (e: React.MouseEvent) => {
    if (!cur) return;
    const entries: MenuEntry[] = (sts?.stations ?? []).map((x) => ({
      label: x.name,
      icon: cur.stations.includes(x.id) ? <Check size={14} /> : <span style={{ width: 14 }} />,
      side: x.id === sts?.here ? t('This computer') : undefined,
      onClick: () => toggleStation(x.id),
    }));
    if (!sts?.here) {
      if (entries.length) entries.push('sep');
      entries.push({ label: t('Declare this computer…'), icon: <Plus size={14} />, onClick: () => void declareHere() });
    }
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu({ clientX: r.right - 240, clientY: r.bottom + 4 }, entries);
  };
  const stationMenu = (e: React.MouseEvent, x: Station) => {
    e.preventDefault();
    openContextMenu(e, [
      {
        label: t('Rename…'),
        onClick: async () => {
          const name = await promptDialog({ title: t('Rename'), label: t('Name'), value: x.name, confirm: t('Rename') });
          if (!name?.trim()) return;
          await api('PUT', `/api/stations/${x.id}`, { name: name.trim() }).catch((err) => toast(friendly(err), 'error'));
          await loadStations();
        },
      },
      {
        label: t('Delete the station'),
        danger: true,
        onClick: async () => {
          if (!(await confirmDialog({ title: t('Delete {name}?', { name: x.name }), confirm: t('Delete'), danger: true }))) return;
          await api('DELETE', `/api/stations/${x.id}`).catch((err) => toast(friendly(err), 'error'));
          if (rooms) edit(list.map((r) => ({ ...r, stations: r.stations.filter((y) => y !== x.id) })));
          await loadStations();
        },
      },
    ]);
  };

  const save = async () => {
    const names = list.map((r) => r.name.trim());
    if (names.some((n) => !n) || new Set(names).size !== names.length) {
      toast(t('Each control room needs its own name'), 'error');
      return;
    }
    setSaving(true);
    try {
      const byApp = new Map<string, Record<string, unknown>>();
      for (const f of g.fields) {
        const v = valueFor(f, list, g.items, g.twin);
        if (JSON.stringify(v) === JSON.stringify(valueFor(f, g.rooms, g.items, g.twin))) continue;
        byApp.set(f.app, { ...byApp.get(f.app), [f.key]: v });
      }
      const next = { ...docs };
      for (const [app, values] of byApp) next[app] = await api<SettingsDoc>('PUT', `/api/apps/${app}/settings`, { values });
      for (const x of sts?.stations ?? []) {
        const want = list.filter((r) => r.stations.includes(x.id)).map((r) => r.name.trim());
        if (JSON.stringify(want) !== JSON.stringify(x.rooms)) await api('PUT', `/api/stations/${x.id}`, { rooms: want });
      }
      await loadStations();
      setDocs(next);
      setRooms(null);
      toast(t('Settings saved'));
    } catch (err) {
      toast(friendly(err), 'error');
    }
    setSaving(false);
  };

  if (!g.fields.length && !g.rooms.length)
    return (
      <>
        <PageHead title={t('Control rooms')} />
        <Empty text={t('None')} />
      </>
    );
  return (
    <>
      <PageHead title={t('Control rooms')}>
        <button type="button" className="st-btn" onClick={add}>
          <Plus size={14} /> {t('Control room')}
        </button>
      </PageHead>
      <div className="core-rooms">
        <div className="core-rooms-list">
          {list.map((r, i) => (
            <button key={i} type="button" className={`core-room${r === cur ? ' on' : ''}`} onClick={() => setSel(i)}>
              <span className="core-room-ic">{(r.name.trim()[0] ?? '?').toUpperCase()}</span>
              <span className="core-room-txt">
                <b>{r.name || '—'}</b>
                <span className="core-room-n">
                  {COLS.map((c) => (
                    <span key={c.title} title={t(c.title)}>
                      <c.icon size={12} /> {count(r, c.cat)}
                    </span>
                  ))}
                  <span title={t('Stations')}>
                    <Monitor size={12} /> {r.stations.length}
                  </span>
                </span>
              </span>
            </button>
          ))}
        </div>
        <div className="core-room-main">
          {cur ? (
            <>
              <div className="core-room-head">
                <input aria-label={t('Name')} value={cur.name} onChange={(e) => edit(list.map((r) => (r === cur ? { ...r, name: e.target.value } : r)))} />
                <div className="st-spacer" />
                <button type="button" className="st-icon-btn ghost" title={t('Delete')} onClick={() => void remove()}>
                  <Trash2 size={15} />
                </button>
              </div>
              <div className="core-room-cols">
                {COLS.map((c) => {
                  const rows = cur.items.map((k) => g.items.get(k)).filter((i): i is Item => !!i && c.cat.includes(i.cat));
                  const secs = c.cat.length > 1 ? c.cat.map((k) => ({ k, rows: rows.filter((i) => i.cat === k) })).filter((s) => s.rows.length) : [{ k: c.cat[0], rows }];
                  return (
                    <section key={c.title} className="core-room-col">
                      <header>
                        <c.icon size={15} />
                        <b>{t(c.title)}</b>
                        <span className="core-room-count">{rows.length}</span>
                        <div className="st-spacer" />
                        <button type="button" className="st-btn small ghost" onClick={(e) => pick(e, c.cat)}>
                          <Plus size={13} /> {t('Add')}
                        </button>
                      </header>
                      {!rows.length && <div className="core-room-empty">{t('None')}</div>}
                      {rows.length > 0 &&
                        secs.map((s) => (
                          <div key={s.k}>
                            {secs.length > 1 && <div className="core-room-sec">{s.k === 'gfx' ? t('Graphics') : t('Others')}</div>}
                            {s.rows.map((i) => (
                              <div key={i.key} className="core-room-row">
                                <span className="core-room-tag">{i.tag}</span>
                                <span className="core-room-name">{i.name}</span>
                                <button type="button" className="st-icon-btn ghost small" title={t('Remove')} onClick={() => toggle(i.key)}>
                                  <X size={14} />
                                </button>
                              </div>
                            ))}
                          </div>
                        ))}
                    </section>
                  );
                })}
              </div>
              <section className="core-room-col">
                <header>
                  <Monitor size={15} />
                  <b>{t('Stations')}</b>
                  <span className="core-room-count">{cur.stations.length}</span>
                  <div className="st-spacer" />
                  <button type="button" className="st-btn small ghost" onClick={pickStation}>
                    <Plus size={13} /> {t('Add')}
                  </button>
                </header>
                {!cur.stations.length && <div className="core-room-empty">{t('None')}</div>}
                {cur.stations.map((id) => {
                  const x = stationOf(id);
                  if (!x) return null;
                  const live = x.lastSeen != null && Date.now() - x.lastSeen < 120000;
                  return (
                    <div key={id} className="core-room-row" onContextMenu={(e) => stationMenu(e, x)}>
                      <span className={`core-room-dot${live ? ' on' : ''}`} />
                      <span className="core-room-name">{x.name}</span>
                      {x.id === sts?.here && <span className="core-room-tag">{t('This computer')}</span>}
                      <button type="button" className="st-icon-btn ghost small" title={t('Remove')} onClick={() => toggleStation(id)}>
                        <X size={14} />
                      </button>
                    </div>
                  );
                })}
              </section>
            </>
          ) : (
            <div className="core-room-none">{t('No control room')}</div>
          )}
        </div>
      </div>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setRooms(null)} />
    </>
  );
}
