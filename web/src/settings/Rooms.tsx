// Réglages › Production › Régies : chaque régie, une section par plugin (ce qu'elle s'y réserve :
// players, recorders, sorties…) et ses postes de travail, chacun avec les plugins auxquels il y a
// accès. Le Core ne garde que les postes : chaque plugin décrit ses choix par régie dans un champ
// `sets` d'une section `place: "newsroom/rooms"` (docs/APPLIS.md) ; la page les réunit par nom de
// régie et renvoie à chacun sa part (PUT /api/apps/<id>/settings), toutes les régies dans chacun.
import { useEffect, useMemo, useState } from 'react';
import { Check, Ellipsis, Monitor, Package, Plus, Trash2, X } from 'lucide-react';
import { Empty, PageHead, SaveBar, confirmDialog, openContextMenu, promptDialog, t, toast, type MenuEntry } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { usePoll } from '../poll';
import type { SettingField, SettingsDoc } from './AppSettings';
import type { AppInfo } from './Library';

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
  /** Le plugin dont c'est la voie (sa section). */
  plugin: string;
  /** Ce qu'il amène avec lui dans une régie (la sortie d'un player). */
  with?: string[];
}

/** Un poste dans une régie, et les plugins auxquels il y a accès (`*` : tous). */
interface Seat {
  id: string;
  apps: string[];
}

interface Room {
  name: string;
  items: string[];
  stations: Seat[];
}

interface Station {
  id: string;
  name: string;
  rooms: { name: string; apps: string[] }[];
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

/** Les postes d'une régie, avec leurs plugins. */
const seatsIn = (stations: Station[], name: string): Seat[] =>
  stations.flatMap((st) => st.rooms.filter((r) => r.name === name).map((r) => ({ id: st.id, apps: r.apps })));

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
            const { kind, with: linked } = o as { kind?: string; with?: string[] };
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
              plugin: m ? m.id : app,
              with: linked?.map((v) => keyOf(app, f.key, v)),
            });
          }
          const value = (Array.isArray(f.value) ? f.value : []) as Room[];
          fields.push({ app, key: f.key, value });
          for (const r of value) {
            if (r.name && !names.includes(r.name)) names.push(r.name);
            for (const v of r.items ?? []) {
              const k = keyOf(app, f.key, v);
              if (!items.has(k)) items.set(k, { key: k, app, field: f.key, value: v, name: v, tag: '?', group: plainName(app), cat: 'out', plugin: app });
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
      items.set(k, { key: k, app: field.app, field: field.key, value, name: ch.name || ch.id, tag: tagOf(name), group: name, cat: catOf(ch.kind ?? m.kind ?? ''), plugin: m.id });
    }
  }
  // La copie chez Newsroom d'une voie gardée par son plugin : la même ligne.
  const alias = new Map<string, string>();
  if (nr) for (const [k, v] of twin) alias.set(keyOf(nr.app, nr.key, v), k);
  for (const k of alias.keys()) items.delete(k);
  const rooms: Room[] = names.map((name) => ({
    name,
    items: [...new Set(fields.flatMap((f) => (f.value.find((r) => r.name === name)?.items ?? []).map((v) => keyOf(f.app, f.key, v))).map((k) => alias.get(k) ?? k))],
    stations: seatsIn(stations, name),
  }));
  for (const st of stations)
    for (const { name } of st.rooms) if (!rooms.some((r) => r.name === name)) rooms.push({ name, items: [], stations: seatsIn(stations, name) });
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


const CAT_TITLE: Record<Cat, string> = { play: 'Players', rec: 'Recorders', gfx: 'Graphics', out: 'Outputs' };
const CATS: Cat[] = ['play', 'rec', 'gfx', 'out'];

export function RoomsPage({ apps }: { apps: AppInfo[] | null }) {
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
  // Les plugins : ceux qui ont des voies (une section chacun), et ceux auxquels un poste peut avoir accès.
  const nameOf = (id: string) => {
    const a = apps?.find((x) => x.id === id) ?? st?.apps.find((x) => x.id === id);
    return a ? plainName(a.name) : id;
  };
  const all = [...g.items.values()].filter((i) => i.tag !== '?');
  const plugins = [...new Set(all.map((i) => i.plugin))].sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
  const access = (apps ?? []).map((a) => a.id).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
  const pluginsIn = (r: Room) => new Set(r.items.map((k) => g.items.get(k)?.plugin).filter(Boolean)).size;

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
  const setCur = (patch: Partial<Room>) => edit(list.map((r) => (r === cur ? { ...r, ...patch } : r)));
  const toggle = (k: string) => {
    if (!cur) return;
    // Un player amène sa sortie (si aucune autre régie ne l'a) et la remporte.
    const linked = g.items.get(k)?.with ?? [];
    if (cur.items.includes(k)) setCur({ items: cur.items.filter((x) => x !== k && !linked.includes(x)) });
    else setCur({ items: [...new Set([...cur.items, k, ...linked.filter((x) => !owner(x))])] });
  };
  /** « Ajouter » d'une section : les voies de ce plugin, par sorte. */
  const pick = (e: React.MouseEvent, plugin: string) => {
    if (!cur) return;
    const mine = all.filter((i) => i.plugin === plugin);
    const cats = CATS.filter((c) => mine.some((i) => i.cat === c));
    const entries: MenuEntry[] = [];
    for (const c of cats) {
      if (cats.length > 1) entries.push({ note: t(CAT_TITLE[c]) });
      for (const i of mine.filter((x) => x.cat === c)) {
        const o = owner(i.key);
        const here = o === cur;
        entries.push({
          label: i.name,
          icon: here ? <Check size={14} /> : <span style={{ width: 14 }} />,
          side: o && !here ? o.name : i.tag !== tagOf(nameOf(plugin)) ? i.tag : undefined,
          disabled: !!o && !here,
          onClick: () => toggle(i.key),
        });
      }
    }
    if (!entries.length) entries.push({ note: t('None') });
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu({ clientX: r.right - 240, clientY: r.bottom + 4 }, entries);
  };

  // Les postes : cet ordinateur déclaré (tout de suite), mis dans la régie ou retiré, ses plugins
  // cochés (à enregistrer).
  const stationOf = (id: string) => sts?.stations.find((x) => x.id === id);
  const toggleStation = (id: string) => {
    if (!cur) return;
    setCur({ stations: cur.stations.some((x) => x.id === id) ? cur.stations.filter((x) => x.id !== id) : [...cur.stations, { id, apps: ['*'] }] });
  };
  const allowed = (seat: Seat) => (seat.apps.includes('*') ? access : seat.apps);
  const flip = (id: string, app: string) => {
    if (!cur) return;
    setCur({
      stations: cur.stations.map((x) => {
        if (x.id !== id) return x;
        const had = allowed(x);
        const next = had.includes(app) ? had.filter((a) => a !== app) : [...had, app];
        return { id, apps: access.every((a) => next.includes(a)) ? ['*'] : next };
      }),
    });
  };
  const declareHere = async () => {
    if (!cur) return;
    const name = await promptDialog({ title: t('Declare this computer'), label: t('Name'), placeholder: t('Station 1'), confirm: t('Declare') });
    if (!name?.trim()) return;
    try {
      const saved = g.rooms.some((r) => r.name === cur.name);
      const x = await api<Station>('POST', '/api/stations', { name: name.trim(), rooms: saved ? [{ name: cur.name, apps: ['*'] }] : [] });
      const seat = { id: x.id, apps: ['*'] };
      if (rooms || !saved) setRooms(list.map((r) => (r === cur ? { ...r, stations: [...r.stations, seat] } : r)));
      await loadStations();
    } catch (err) {
      toast(friendly(err), 'error');
    }
  };
  const pickStation = (e: React.MouseEvent) => {
    if (!cur) return;
    const entries: MenuEntry[] = (sts?.stations ?? []).map((x) => ({
      label: x.name,
      icon: cur.stations.some((y) => y.id === x.id) ? <Check size={14} /> : <span style={{ width: 14 }} />,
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
      { label: t('Remove'), onClick: () => toggleStation(x.id) },
      'sep',
      {
        label: t('Delete the station'),
        danger: true,
        onClick: async () => {
          if (!(await confirmDialog({ title: t('Delete {name}?', { name: x.name }), confirm: t('Delete'), danger: true }))) return;
          await api('DELETE', `/api/stations/${x.id}`).catch((err) => toast(friendly(err), 'error'));
          if (rooms) edit(list.map((r) => ({ ...r, stations: r.stations.filter((y) => y.id !== x.id) })));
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
        const want = list.flatMap((r) => r.stations.filter((y) => y.id === x.id).map((y) => ({ name: r.name.trim(), apps: y.apps })));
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
        <button type="button" className="st-btn primary" onClick={add}>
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
                <span className="core-room-n">{t('{a} plugins · {b} stations', { a: pluginsIn(r), b: r.stations.length })}</span>
              </span>
            </button>
          ))}
        </div>
        <div className="core-room-main">
          {cur ? (
            <>
              <div className="core-room-head">
                <input aria-label={t('Name')} value={cur.name} onChange={(e) => setCur({ name: e.target.value })} />
                <div className="st-spacer" />
                <button type="button" className="st-icon-btn ghost" title={t('Delete')} onClick={() => void remove()}>
                  <Trash2 size={15} />
                </button>
              </div>
              <div className="core-room-cols">
                {plugins.map((p) => {
                  const rows = cur.items.map((k) => g.items.get(k)).filter((i): i is Item => !!i && i.plugin === p);
                  const cats = CATS.filter((c) => rows.some((i) => i.cat === c));
                  return (
                    <section key={p} className="core-room-col">
                      <header>
                        <Package size={15} />
                        <b>{nameOf(p)}</b>
                        <span className="core-room-count">{rows.length}</span>
                        <div className="st-spacer" />
                        <button type="button" className="st-btn small ghost" onClick={(e) => pick(e, p)}>
                          <Plus size={13} /> {t('Add')}
                        </button>
                      </header>
                      {!rows.length && <div className="core-room-empty">{t('None')}</div>}
                      {cats.map((c) => (
                        <div key={c}>
                          {cats.length > 1 && <div className="core-room-sec">{t(CAT_TITLE[c])}</div>}
                          {rows
                            .filter((i) => i.cat === c)
                            .map((i) => (
                              <div key={i.key} className="core-room-row">
                                {i.tag !== tagOf(nameOf(p)) && <span className="core-room-tag">{i.tag}</span>}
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
                {cur.stations.map((seat) => {
                  const x = stationOf(seat.id);
                  if (!x) return null;
                  const live = x.lastSeen != null && Date.now() - x.lastSeen < 120000;
                  const on = allowed(seat);
                  return (
                    <div key={seat.id} className="core-room-row core-seat" onContextMenu={(e) => stationMenu(e, x)}>
                      <span className={`core-room-dot${live ? ' on' : ''}`} />
                      <span className="core-seat-name">
                        {x.name}
                        {x.id === sts?.here && <span className="core-room-tag">{t('This computer')}</span>}
                      </span>
                      <span className="core-seat-apps">
                        {access.map((a) => (
                          <button key={a} type="button" className={`core-pill${on.includes(a) ? ' on' : ''}`} aria-pressed={on.includes(a)} onClick={() => flip(seat.id, a)}>
                            {nameOf(a)}
                          </button>
                        ))}
                      </span>
                      <button type="button" className="st-icon-btn ghost small" title={t('More')} onClick={(e) => stationMenu(e, x)}>
                        <Ellipsis size={14} />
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
