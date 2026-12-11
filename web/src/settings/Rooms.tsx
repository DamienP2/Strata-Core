// Réglages › Production › Régies : chaque régie en onglet ; une carte par plugin (ce qu'elle s'y
// réserve : players, recorders, sorties…) et ses postes de travail, chacun avec les plugins
// auxquels il y a accès. Le Core ne garde que les postes : chaque plugin décrit ses choix par régie
// dans un champ `sets` d'une section `place: "newsroom/rooms"` (docs/APPLIS.md) ; la page les
// réunit par nom de régie et renvoie à chacun sa part (PUT /api/apps/<id>/settings), toutes les
// régies dans chacun.
//
// Sur un maître, les plugins des membres joignables en apportent aussi (GET /api/cluster/rooms) :
// leurs éléments ont une clé préfixée par le serveur (ceux de ce serveur : sans préfixe), et leur
// part s'enregistre chez eux (PUT /api/cluster/members/<id>/apps/<plugin>/settings). Les postes
// restent ceux de ce serveur.
import { useEffect, useMemo, useState } from 'react';
import { Check, Clapperboard, Ellipsis, Monitor, Plus, Trash2, X } from 'lucide-react';
import { Empty, SaveBar, confirmDialog, formatDateTime, locale, openContextMenu, promptDialog, t, toast, type MenuEntry } from '@strata/ui';
import { useRevs } from '../resource';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { usePoll } from '../poll';
import type { SettingField, SettingsDoc } from './AppSettings';
import type { AppInfo } from './Library';
import { PageHero } from './PageHero';
import { fill } from './Bento';

interface MosChannel {
  id: string;
  name: string;
  kind?: string;
}
interface MosApp {
  id: string;
  name: string;
  icon?: string;
  kind: string | null;
  channels: MosChannel[];
}
interface MosState {
  apps: MosApp[];
  settingsOf?: string[];
  runningOrders?: { id: string; slug: string; room: string; updated: number }[];
}

/** Ce qu'un serveur apporte : ses plugins MOS et leurs réglages. `server` : '' pour celui-ci. */
interface Source {
  server: string;
  name: string;
  mos: MosApp[];
  docs: Record<string, SettingsDoc>;
}

interface ClusterRooms {
  name: string;
  servers: { server: { id: string; name: string }; mos: MosState; docs: Record<string, SettingsDoc>; apps?: { id: string; name: string; icon: string }[] }[];
}

type Cat = 'play' | 'rec' | 'gfx' | 'out';

/** Un choix d'un plugin : `app` (sur `server`) règle le champ `field`, qui coche `value`. */
interface Item {
  key: string;
  server: string;
  app: string;
  field: string;
  value: string;
  name: string;
  /** Le groupe que l'option dit (« SDI », « NDI ») ; absent d'une valeur gardée inconnue (`known`). */
  group?: string;
  known: boolean;
  cat: Cat;
  /** Le plugin dont c'est la voie (sa carte). */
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

/** Un champ `sets` d'un plugin d'un serveur, et sa valeur reçue. */
interface SetsField {
  server: string;
  app: string;
  key: string;
  value: Room[];
}

/** La clé d'un choix : celle d'un autre serveur commence par son identifiant. */
const keyOf = (server: string, app: string, field: string, value: string) => `${server ? `${server}\u0002` : ''}${app}\u0001${field}\u0001${value}`;
const fieldId = (f: { server: string; app: string; key: string }) => `${f.server}\u0001${f.app}\u0001${f.key}`;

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

/** Les choix des plugins de tous les serveurs, leurs champs `sets` et les régies qu'ils nomment. */
function gather(sources: Source[], stations: Station[]) {
  const items = new Map<string, Item>();
  const fields: SetsField[] = [];
  const names: string[] = [];
  for (const src of sources) {
    const { server, mos, docs } = src;
    // Newsroom d'abord : ses régies sont celles des conducteurs.
    const apps = Object.keys(docs).sort((a, b) => Number(b === 'newsroom') - Number(a === 'newsroom') || a.localeCompare(b));
    for (const app of apps) {
      for (const s of (docs[app].sections ?? []).filter((x) => x.place === 'newsroom/rooms')) {
        for (const c of s.cards) {
          for (const f of c.fields.filter((x): x is SettingField => x.type === 'sets')) {
            for (const o of f.options ?? []) {
              const { kind, with: linked } = o as { kind?: string; with?: string[] };
              const [conn, ch] = o.value.split('/');
              const m = ch !== undefined ? mos.find((x) => x.id === conn) : undefined;
              const channel = m?.channels.find((x) => x.id === ch);
              const k = keyOf(server, app, f.key, o.value);
              items.set(k, {
                key: k,
                server,
                app,
                field: f.key,
                value: o.value,
                name: o.label || o.value,
                group: m ? undefined : o.group || undefined,
                known: true,
                cat: catOf(kind ?? channel?.kind ?? m?.kind ?? ''),
                plugin: m ? m.id : app,
                with: linked?.map((v) => keyOf(server, app, f.key, v)),
              });
            }
            const value = (Array.isArray(f.value) ? f.value : []) as Room[];
            fields.push({ server, app, key: f.key, value });
            for (const r of value) {
              if (r.name && !names.includes(r.name)) names.push(r.name);
              for (const v of r.items ?? []) {
                const k = keyOf(server, app, f.key, v);
                if (!items.has(k)) items.set(k, { key: k, server, app, field: f.key, value: v, name: v, known: false, cat: 'out', plugin: app });
              }
            }
          }
        }
      }
    }
  }
  // Les voies MOS de chaque plugin (players, recorders…) : gardées dans le champ du plugin s'il en a
  // un, sinon dans celui de la Newsroom de son serveur (`<plugin>/<voie>`) ; Newsroom reçoit aussi une
  // copie des premières (`twin`), pour envoyer ses conducteurs aux régies (celle de ce serveur pour
  // un membre qui n'en a pas).
  const twin = new Map<string, { field: string; value: string }>();
  const alias = new Map<string, string>();
  const local = fields.find((f) => !f.server && f.app === 'newsroom');
  for (const { server, mos } of sources) {
    const nr = fields.find((f) => f.server === server && f.app === 'newsroom');
    for (const m of mos) {
      const own = fields.find((f) => f.server === server && f.app === m.id);
      for (const ch of m.channels ?? []) {
        const [field, value] = own ? [own, ch.id] : nr ? [nr, `${m.id}/${ch.id}`] : [null, ''];
        if (!field) continue;
        const k = keyOf(server, field.app, field.key, value);
        const copy = own ? (nr ?? local) : undefined;
        if (copy) {
          const v = `${m.id}/${ch.id}`;
          twin.set(k, { field: fieldId(copy), value: v });
          // Deux serveurs qui donnent la même voie à la même Newsroom : la copie ne dit plus laquelle.
          const ck = keyOf(copy.server, copy.app, copy.key, v);
          alias.set(ck, alias.has(ck) && alias.get(ck) !== k ? '' : k);
        }
        const had = items.get(k);
        if (had?.known) {
          if (had.cat === 'out') had.cat = catOf(ch.kind ?? m.kind ?? '');
          continue;
        }
        items.set(k, { key: k, server, app: field.app, field: field.key, value, name: ch.name || ch.id, known: true, cat: catOf(ch.kind ?? m.kind ?? ''), plugin: m.id });
      }
    }
  }
  // La copie chez Newsroom d'une voie gardée par son plugin : la même ligne.
  for (const k of alias.keys()) items.delete(k);
  const rooms: Room[] = names.map((name) => ({
    name,
    items: [
      ...new Set(
        fields
          .flatMap((f) => (f.value.find((r) => r.name === name)?.items ?? []).map((v) => keyOf(f.server, f.app, f.key, v)))
          .map((k) => alias.get(k) ?? k)
          .filter((k) => items.has(k)),
      ),
    ],
    stations: seatsIn(stations, name),
  }));
  for (const st of stations)
    for (const { name } of st.rooms) if (!rooms.some((r) => r.name === name)) rooms.push({ name, items: [], stations: seatsIn(stations, name) });
  return { items, fields, rooms, twin };
}

/** La valeur d'un champ pour ces régies : toutes, avec leurs choix de ce champ (Newsroom : avec la
 * copie des voies gardées par leur plugin). */
const valueFor = (f: SetsField, rooms: Room[], items: Map<string, Item>, twin: Map<string, { field: string; value: string }>) =>
  rooms.map((r) => ({
    name: r.name.trim(),
    items: [
      ...new Set([
        ...r.items
          .map((k) => items.get(k))
          .filter((i): i is Item => !!i && i.server === f.server && i.app === f.app && i.field === f.key)
          .map((i) => i.value),
        ...r.items.map((k) => twin.get(k)).flatMap((x) => (x && x.field === fieldId(f) ? [x.value] : [])),
      ]),
    ],
  }));

/** L'heure d'une mise à jour : « 13:00 » aujourd'hui, la date sinon. */
function when(ms: number): string {
  const d = new Date(ms);
  if (d.toDateString() !== new Date().toDateString()) return formatDateTime(ms);
  return d.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
}

const CAT_TITLE: Record<Cat, string> = { play: 'Players', rec: 'Recorders', gfx: 'Graphics', out: 'Outputs' };
const CATS: Cat[] = ['play', 'rec', 'gfx', 'out'];

/** Le logo d'un plugin. */
function Logo({ icon }: { icon?: string }) {
  const Icon = appIcon(icon ?? '');
  return (
    <span className="core-room-logo">
      <Icon size={18} />
    </span>
  );
}

export function RoomsPage({ apps }: { apps: AppInfo[] | null }) {
  const st = usePoll<MosState>('/api/mos', 10000);
  const ids = (st?.settingsOf ?? []).join(',');
  const ready = !!st;
  const [docs, setDocs] = useState<Record<string, SettingsDoc> | null>(null);
  const [cluster, setCluster] = useState<ClusterRooms | null>(null);
  const [rooms, setRooms] = useState<Room[] | null>(null);
  const [sel, setSel] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Les régies telles qu'elles étaient au premier changement : changées ailleurs depuis, conflit.
  const [base, setBase] = useState<string | null>(null);
  const [sts, setSts] = useState<{ stations: Station[]; here: string | null } | null>(null);
  const loadStations = () =>
    api<{ stations: Station[]; here: string | null }>('GET', '/api/stations')
      .then(setSts)
      .catch(() => setSts({ stations: [], here: null }));
  const loadCluster = () =>
    api<ClusterRooms>('GET', '/api/cluster/rooms')
      .then(setCluster)
      .catch(() => setCluster({ name: '', servers: [] }));
  // Au chargement, et dès que les postes, les serveurs ou les réglages des plugins changent ailleurs.
  const revs = useRevs(['rooms', 'servers', 'apps']);
  useEffect(() => {
    void loadStations();
    void loadCluster();
  }, [revs]);
  const appsRev = useRevs('apps');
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
  }, [ids, ready, appsRev]);
  const sources = useMemo<Source[] | null>(
    () =>
      docs && cluster
        ? [
            { server: '', name: cluster.name, mos: st?.apps ?? [], docs },
            ...cluster.servers.map((x) => ({ server: x.server.id, name: x.server.name, mos: x.mos?.apps ?? [], docs: x.docs ?? {} })),
          ]
        : null,
    [docs, cluster, st?.apps],
  );
  const g = useMemo(() => (sources && sts ? gather(sources, sts.stations) : null), [sources, sts]);
  if (!g || !sources) return <PageHero icon={<Clapperboard size={26} />} title={t('Control rooms')} />;
  const many = sources.length > 1;
  const serverName = (id: string) => sources.find((x) => x.server === id)?.name ?? id;
  const list = rooms ?? g.rooms;
  const dirty = !!rooms && JSON.stringify(rooms) !== JSON.stringify(g.rooms);
  const cur = list[Math.min(sel, list.length - 1)] ?? null;
  const at = cur ? list.indexOf(cur) : -1;
  const edit = (next: Room[]) => {
    if (!rooms) setBase(JSON.stringify(g.rooms));
    setRooms(next);
    setError(null);
  };
  const conflict = dirty && base !== null && base !== JSON.stringify(g.rooms);
  const discard = () => {
    setRooms(null);
    setBase(null);
    setError(null);
  };
  const owner = (k: string) => list.find((r) => r.items.includes(k));
  // Les plugins : leur nom et leur logo, d'où qu'ils viennent.
  const metaOf = (id: string) => {
    const a = apps?.find((x) => x.id === id) ?? sources.flatMap((x) => x.mos).find((x) => x.id === id) ?? cluster?.servers.flatMap((x) => x.apps ?? []).find((x) => x.id === id);
    return { name: a ? plainName(a.name) : id, icon: a?.icon };
  };
  const nameOf = (id: string) => metaOf(id).name;
  const all = [...g.items.values()].filter((i) => i.known);
  /** L'étiquette du groupe d'un élément, quand ce n'est pas son plugin. */
  const tagIn = (i: Item) => (i.group && plainName(i.group) !== nameOf(i.plugin) ? tagOf(i.group) : undefined);
  const plugins = [...new Set(all.map((i) => i.plugin))].sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
  const access = (apps ?? []).map((a) => a.id).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
  /** Les serveurs, celui-ci d'abord. */
  const order = (ids: string[]) => sources.map((x) => x.server).filter((s) => ids.includes(s));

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
  /** « + » d'une sorte d'une carte : ses éléments, par serveur. */
  const pick = (e: React.MouseEvent, plugin: string, cat: Cat) => {
    if (!cur) return;
    const mine = all.filter((i) => i.plugin === plugin && i.cat === cat);
    const entries: MenuEntry[] = [];
    for (const s of order([...new Set(mine.map((i) => i.server))])) {
      if (many) {
        if (entries.length) entries.push('sep');
        entries.push({ note: s ? serverName(s) : t('{name} · this server', { name: serverName('') }) });
      }
      for (const i of mine.filter((x) => x.server === s)) {
        const o = owner(i.key);
        const here = o === cur;
        entries.push({
          label: i.name,
          icon: here ? <Check size={14} /> : <span style={{ width: 14 }} />,
          side: o && !here ? o.name : tagIn(i),
          disabled: !!o && !here,
          onClick: () => toggle(i.key),
        });
      }
    }
    if (!entries.length) entries.push({ note: t('None') });
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu({ clientX: r.left, clientY: r.bottom + 4 }, entries);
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
      setError(t('Each control room needs its own name'));
      return;
    }
    if (conflict) return;
    setSaving(true);
    setError(null);
    try {
      // La part de chaque plugin de chaque serveur, enregistrée chez lui.
      const byApp = new Map<string, { server: string; app: string; values: Record<string, unknown> }>();
      for (const f of g.fields) {
        const v = valueFor(f, list, g.items, g.twin);
        if (JSON.stringify(v) === JSON.stringify(valueFor(f, g.rooms, g.items, g.twin))) continue;
        const id = `${f.server}\u0001${f.app}`;
        const had = byApp.get(id) ?? { server: f.server, app: f.app, values: {} };
        byApp.set(id, { ...had, values: { ...had.values, [f.key]: v } });
      }
      const next = { ...docs };
      let remote = false;
      for (const { server, app, values } of byApp.values()) {
        if (server) {
          await api('PUT', `/api/cluster/members/${encodeURIComponent(server)}/apps/${encodeURIComponent(app)}/settings`, { values });
          remote = true;
        } else next[app] = await api<SettingsDoc>('PUT', `/api/apps/${app}/settings`, { values });
      }
      for (const x of sts?.stations ?? []) {
        const want = list.flatMap((r) => r.stations.filter((y) => y.id === x.id).map((y) => ({ name: r.name.trim(), apps: y.apps })));
        if (JSON.stringify(want) !== JSON.stringify(x.rooms)) await api('PUT', `/api/stations/${x.id}`, { rooms: want });
      }
      await Promise.all([loadStations(), remote ? loadCluster() : null]);
      setDocs(next);
      setRooms(null);
      setBase(null);
    } catch (err) {
      setError(friendly(err));
    }
    setSaving(false);
  };

  const hero = (tabs: boolean) => (
    <PageHero
      icon={<Clapperboard size={26} />}
      title={t('Control rooms')}
      actions={
        tabs && (
          <button type="button" className="st-btn primary" onClick={add}>
            <Plus size={14} /> {t('New control room')}
          </button>
        )
      }
      tabs={tabs ? list.map((r, i) => ({ id: String(i), label: r.name || '—' })) : undefined}
      value={String(at)}
      onTab={(v) => setSel(Number(v))}
      tabsLabel={t('Control rooms')}
    />
  );

  if (!g.fields.length && !g.rooms.length)
    return (
      <>
        {hero(false)}
        <Empty text={t('None')} />
      </>
    );
  // Les cartes du haut : la régie, une par plugin, les conducteurs ; chacune sa largeur, la dernière
  // d'une rangée allongée pour la finir.
  const ros = (st?.runningOrders ?? []).filter((r) => cur && r.room === cur.name);
  const newsroom = !!apps?.some((a) => a.id === 'newsroom');
  const cards: { key: string; span: number; node: React.ReactNode }[] = [];
  const conductors = (
    <div>
      <div className="st-field-label core-room-sec">{t('Running orders')}</div>
      {ros.map((r) => (
        <div key={r.id} className="core-room-ro">
          <span>{r.slug}</span>
          <span>{when(r.updated)}</span>
        </div>
      ))}
    </div>
  );
  if (cur) {
    cards.push({
      key: 'room',
      span: 1,
      node: (
        <>
          <header>
            <Clapperboard size={15} />
            <h2>{t('Control room')}</h2>
          </header>
          <div className="core-room-body">
            <label className="st-field">
              <span className="st-field-label">{t('Name')}</span>
              <input value={cur.name} onChange={(e) => setCur({ name: e.target.value })} />
            </label>
            <div className="core-room-foot">
              <button type="button" className="st-btn small ghost" onClick={() => void remove()}>
                <Trash2 size={13} /> {t('Delete the control room')}
              </button>
            </div>
          </div>
        </>
      ),
    });
    for (const p of plugins) {
      const mine = all.filter((i) => i.plugin === p);
      const rows = cur.items.map((k) => g.items.get(k)).filter((i): i is Item => !!i && i.plugin === p);
      const cats = CATS.filter((c) => mine.some((i) => i.cat === c) || rows.some((i) => i.cat === c));
      const meta = metaOf(p);
      cards.push({
        key: p,
        span: cats.length > 1 || mine.length > 6 ? 2 : 1,
        node: (
          <>
            <header>
              <Logo icon={meta.icon} />
              <h2>{meta.name}</h2>
              <div className="st-spacer" />
              {many && <span className="core-room-servers">{order([...new Set(mine.map((i) => i.server))]).map(serverName).join(' · ')}</span>}
              <span className="st-badge">{rows.length}</span>
            </header>
            <div className="core-room-body">
              {cats.map((c) => (
                <div key={c}>
                  <div className="st-field-label core-room-sec">{t(CAT_TITLE[c])}</div>
                  <div className="core-chips">
                    {rows
                      .filter((i) => i.cat === c)
                      .map((i) => (
                        <span key={i.key} className="core-chip">
                          {tagIn(i) && <span className="core-chip-tag">{tagIn(i)}</span>}
                          {i.name}
                          {i.server && <i>{serverName(i.server)}</i>}
                          <button type="button" title={t('Remove')} onClick={() => toggle(i.key)}>
                            <X size={12} />
                          </button>
                        </span>
                      ))}
                    <button type="button" className="core-chip add" title={t('Add')} onClick={(e) => pick(e, p, c)}>
                      <Plus size={13} />
                    </button>
                  </div>
                </div>
              ))}
              {p === 'newsroom' && conductors}
            </div>
          </>
        ),
      });
    }
    if (newsroom && !plugins.includes('newsroom')) {
      const meta = metaOf('newsroom');
      cards.push({
        key: 'newsroom',
        span: 1,
        node: (
          <>
            <header>
              <Logo icon={meta.icon} />
              <h2>{meta.name}</h2>
              <div className="st-spacer" />
              <span className="st-badge">{ros.length}</span>
            </header>
            <div className="core-room-body">{conductors}</div>
          </>
        ),
      });
    }
  }
  const spans = fill(cards.map((c) => c.span));
  return (
    <>
      {hero(true)}
      {!cur && <Empty text={t('No control room')} />}
      {cur && (
        <div className="core-bento">
          {cards.map((c, i) => (
            <section key={c.key} className="st-card core-room-card" style={{ gridColumn: `span ${spans[i]}` }}>
              {c.node}
            </section>
          ))}
          <section className="st-card core-room-card wide">
            <header>
              <Monitor size={15} />
              <h2>{t('Stations')}</h2>
              <div className="st-spacer" />
              <button type="button" className="st-btn small ghost" onClick={pickStation}>
                <Plus size={13} /> {t('Add')}
              </button>
            </header>
            <div className="core-room-body">
              {!cur.stations.length ? (
                <div className="core-room-empty">{t('None')}</div>
              ) : (
                <table className="core-seats">
                  <thead>
                    <tr>
                      <th>{t('Station')}</th>
                      {access.map((a) => (
                        <th key={a} className="c">
                          <span className="core-seat-app">
                            <Logo icon={metaOf(a).icon} />
                            {nameOf(a)}
                          </span>
                        </th>
                      ))}
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {cur.stations.map((seat) => {
                      const x = stationOf(seat.id);
                      if (!x) return null;
                      const live = x.lastSeen != null && Date.now() - x.lastSeen < 120000;
                      const on = allowed(seat);
                      return (
                        <tr key={seat.id} onContextMenu={(e) => stationMenu(e, x)}>
                          <td>
                            <span className="core-seat-name">
                              <span className={`core-room-dot${live ? ' on' : ''}`} />
                              {x.name}
                              {x.id === sts?.here && <span className="st-badge">{t('This computer')}</span>}
                            </span>
                          </td>
                          {access.map((a) => (
                            <td key={a} className="c">
                              <button
                                type="button"
                                role="checkbox"
                                aria-checked={on.includes(a)}
                                aria-label={nameOf(a)}
                                className={`core-chk${on.includes(a) ? ' on' : ''}`}
                                onClick={() => flip(seat.id, a)}
                              >
                                {on.includes(a) && <Check size={11} />}
                              </button>
                            </td>
                          ))}
                          <td className="r">
                            <button type="button" className="st-icon-btn ghost small" title={t('More')} onClick={(e) => stationMenu(e, x)}>
                              <Ellipsis size={14} />
                            </button>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              )}
            </div>
          </section>
        </div>
      )}
      <SaveBar dirty={dirty} saving={saving} error={error} conflict={conflict} onSave={() => void save()} onDiscard={discard} onReload={discard} />
    </>
  );
}
