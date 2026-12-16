// Maquette : Réglages › Production › Régies rangée par plugin, quatre propositions à comparer.
// - Matrice : les canaux des plugins en lignes (rangés par plugin), les régies en colonnes, un clic
//   pour donner un canal à une régie (une seule à la fois) ; les postes en dessous.
// - Régies : une grande tuile par régie (une petite régie dessinée : un écran par canal, un poste par
//   poste), les logos de ses plugins avec leur nombre de canaux ; un logo ouvre le panneau de la régie.
// - Plugins : la liste des plugins à gauche, le plugin choisi à droite (ses canaux et leur régie, les
//   postes qui y ont accès dans chaque régie).
// - Glisser : les canaux libres à gauche, par plugin ; on les glisse dans les régies.
// Rien n'est écrit tout de suite : chaque changement attend l'« Enregistrer » du Core, en haut. Faite
// avec les vrais composants et le vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-regies.mjs en un seul fichier : docs/maquettes/regies.html.
import { Fragment, StrictMode, useEffect, useRef, useState, type DragEvent, type MouseEvent, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, ArrowRight, BellRing, BrainCircuit, Check, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, Ellipsis, EthernetPort, FileCog, Gauge, Globe, Gpu as GpuIcon,
  Grid3x3, Hand, HardDrive, KeyRound, Laptop, LayoutDashboard, LayoutGrid, LayoutPanelLeft, MonitorPlay, Moon, Network, Newspaper, PanelsTopLeft, Plus, RotateCcw, Save, ServerCog,
  Server as ServersIcon, Settings as SettingsIcon, ScrollText, ToggleRight, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import {
  ContextMenuHost, DialogHost, Modal, NavItem, NavSection, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, openContextMenu,
  promptDialog, setLang, setTheme, t, toast, type MenuEntry,
} from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type Cat = 'play' | 'rec' | 'gfx' | 'str';

/** Les plugins installés : leur nom, leur logo, s'ils tournent. */
const APPS = [
  { id: 'call', name: 'Call', icon: 'phone', on: true },
  { id: 'graphics', name: 'Graphics', icon: 'layers', on: true },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors', on: true },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid', on: true },
  { id: 'newsroom', name: 'Newsroom', icon: 'newspaper', on: true },
  { id: 'recplay', name: 'RecPlay', icon: 'recplay', on: true },
  { id: 'restream', name: 'Restream', icon: 'radio', on: false },
];
const ALL = APPS.map((a) => a.id);
const appOf = (id: string) => APPS.find((a) => a.id === id)!;

/** Les autres serveurs de la grappe (leur nom d'usage). */
const SERVERS: Record<string, string> = { s2: 'Strata 02' };

/** Les choix des plugins (`sets` de `newsroom/rooms`) : un canal, son plugin, son serveur. */
interface Item {
  key: string;
  plugin: string;
  server: string;
  name: string;
  tag?: string;
  cat: Cat;
}
const ITEMS: Item[] = [
  { key: 'graphics/pgm-a', plugin: 'graphics', server: '', name: 'PGM A', cat: 'gfx' },
  { key: 'graphics/pgm-b', plugin: 'graphics', server: '', name: 'PGM B', cat: 'gfx' },
  { key: 's2/graphics/pgm-a', plugin: 'graphics', server: 's2', name: 'PGM A', cat: 'gfx' },
  { key: 'livecut/in1', plugin: 'livecut', server: '', name: 'Ingest 1', cat: 'rec' },
  { key: 'livecut/in2', plugin: 'livecut', server: '', name: 'Ingest 2', cat: 'rec' },
  { key: 'recplay/p1', plugin: 'recplay', server: '', name: 'Player 1', tag: 'SDI', cat: 'play' },
  { key: 'recplay/p2', plugin: 'recplay', server: '', name: 'Player 2', tag: 'SDI', cat: 'play' },
  { key: 'recplay/p3', plugin: 'recplay', server: '', name: 'Player 3', tag: 'NDI', cat: 'play' },
  { key: 'recplay/r1', plugin: 'recplay', server: '', name: 'Rec 1', cat: 'rec' },
  { key: 'recplay/r2', plugin: 'recplay', server: '', name: 'Rec 2', cat: 'rec' },
  { key: 'restream/st1', plugin: 'restream', server: '', name: 'Stream 1', cat: 'str' },
  { key: 'restream/st2', plugin: 'restream', server: '', name: 'Stream 2', cat: 'str' },
];
/** Les plugins qui ont des canaux. */
const PLUGS = APPS.filter((a) => ITEMS.some((i) => i.plugin === a.id));
const itemsOf = (plugin: string) => ITEMS.filter((i) => i.plugin === plugin);
const label = (i: Item) => (i.server ? `${i.name} · ${SERVERS[i.server]}` : i.name);

/** Les postes déclarés. */
const STATIONS = [
  { id: 'st1', name: 'Poste 1', live: true, here: true },
  { id: 'st2', name: 'Réalisation', live: true, here: false },
  { id: 'st3', name: 'Graphiste', live: true, here: false },
  { id: 'st4', name: 'Son', live: false, here: false },
];
const stationOf = (id: string) => STATIONS.find((s) => s.id === id)!;

interface Room {
  id: string;
  name: string;
}
/** Ce que la page règle : les régies, la régie de chaque canal, les postes de chaque régie
 * (`<régie>|<poste>` → ses plugins ; absent : pas dans la régie). */
interface Model {
  rooms: Room[];
  owner: Record<string, string | null>;
  seats: Record<string, string[]>;
}
const sk = (room: string, st: string) => `${room}|${st}`;

const SAVED: Model = {
  rooms: [
    { id: 'a', name: 'Régie A' },
    { id: 'b', name: 'Régie B' },
    { id: 'c', name: 'Régie C' },
  ],
  owner: {
    'recplay/p1': 'a', 'recplay/r1': 'a', 'graphics/pgm-a': 'a', 'graphics/pgm-b': 'a', 'livecut/in1': 'a', 'restream/st1': 'a',
    'recplay/p2': 'b', 'recplay/r2': 'b', 's2/graphics/pgm-a': 'b', 'livecut/in2': 'b',
    'recplay/p3': 'c',
  },
  seats: {
    [sk('a', 'st1')]: ALL,
    [sk('a', 'st2')]: ALL,
    [sk('a', 'st3')]: ['graphics', 'newsroom'],
    [sk('b', 'st4')]: ALL,
    [sk('b', 'st1')]: ['recplay', 'newsroom', 'call'],
  },
};

// ---------- Les changements en attente ----------
const ownerOf = (m: Model, k: string) => m.owner[k] ?? null;
const roomName = (m: Model, id: string | null) => (id ? (m.rooms.find((r) => r.id === id)?.name ?? '—') : '—');

/** Une ligne du récapitulatif, et comment la retirer. */
interface Line {
  id: string;
  path: string[];
  field: string;
  from?: string;
  to: string;
  revert: (m: Model) => Model;
}

function linesOf(s: Model, c: Model): Line[] {
  const out: Line[] = [];
  const gone = s.rooms.filter((r) => !c.rooms.some((x) => x.id === r.id));
  const added = c.rooms.filter((r) => !s.rooms.some((x) => x.id === r.id));
  const isGone = (id: string | null) => !!id && gone.some((r) => r.id === id);
  const isNew = (id: string) => added.some((r) => r.id === id);
  const P = t('Control rooms');
  const seatLine = (r: Room, st: string, to: string, back?: string[]): Line => {
    const k = sk(r.id, st);
    return {
      id: `seat-${k}`,
      path: [P, r.name],
      field: stationOf(st).name,
      to,
      revert: (m) => {
        const seats = { ...m.seats };
        if (back) seats[k] = back;
        else delete seats[k];
        return { ...m, seats };
      },
    };
  };
  for (const r of added)
    out.push({
      id: `room+${r.id}`,
      path: [P],
      field: r.name,
      to: 'Ajoutée',
      revert: (m) => ({
        rooms: m.rooms.filter((x) => x.id !== r.id),
        owner: Object.fromEntries(Object.entries(m.owner).map(([k, v]) => [k, v === r.id ? ownerOf(s, k) : v])),
        seats: Object.fromEntries(Object.entries(m.seats).filter(([k]) => !k.startsWith(`${r.id}|`))),
      }),
    });
  for (const r of gone)
    out.push({
      id: `room-${r.id}`,
      path: [P],
      field: r.name,
      to: 'Supprimée',
      revert: (m) => {
        const at = s.rooms.findIndex((x) => x.id === r.id);
        const rooms = [...m.rooms];
        rooms.splice(Math.min(at, rooms.length), 0, r);
        const owner = { ...m.owner };
        for (const [k, v] of Object.entries(s.owner)) if (v === r.id && !owner[k]) owner[k] = v;
        const seats = { ...m.seats };
        for (const [k, v] of Object.entries(s.seats)) if (k.startsWith(`${r.id}|`)) seats[k] = v;
        return { rooms, owner, seats };
      },
    });
  for (const r of c.rooms) {
    const was = s.rooms.find((x) => x.id === r.id);
    if (was && was.name !== r.name)
      out.push({ id: `name-${r.id}`, path: [P, was.name], field: t('Name'), from: was.name, to: r.name, revert: (m) => ({ ...m, rooms: m.rooms.map((x) => (x.id === r.id ? { ...x, name: was.name } : x)) }) });
  }
  for (const i of ITEMS) {
    const a = ownerOf(s, i.key);
    const b = ownerOf(c, i.key);
    if (a === b || (isGone(a) && !b)) continue;
    out.push({
      id: `own-${i.key}`,
      path: [P, appOf(i.plugin).name],
      field: label(i),
      from: roomName(s, a),
      to: roomName(c, b),
      revert: (m) => ({ ...m, owner: { ...m.owner, [i.key]: isGone(a) ? b : a } }),
    });
  }
  for (const r of c.rooms) {
    if (isNew(r.id)) {
      for (const st of STATIONS) if (c.seats[sk(r.id, st.id)]) out.push(seatLine(r, st.id, 'Ajouté'));
      continue;
    }
    for (const st of STATIONS) {
      const k = sk(r.id, st.id);
      const a = s.seats[k];
      const b = c.seats[k];
      if (!a && !b) continue;
      if (!a || !b) {
        out.push(seatLine(r, st.id, b ? 'Ajouté' : 'Retiré', a));
        continue;
      }
      for (const app of APPS) {
        const was = a.includes(app.id);
        if (was === b.includes(app.id)) continue;
        out.push({
          id: `acc-${k}-${app.id}`,
          path: [P, r.name, stationOf(st.id).name],
          field: app.name,
          from: was ? 'Activé' : 'Désactivé',
          to: was ? 'Désactivé' : 'Activé',
          revert: (m) => {
            const cur = m.seats[k] ?? [];
            return { ...m, seats: { ...m.seats, [k]: was ? [...cur, app.id] : cur.filter((x) => x !== app.id) } };
          },
        });
      }
    }
  }
  return out;
}

// ---------- Les petits morceaux ----------
function Logo({ id, size = 18, off, cls }: { id: string; size?: number; off?: boolean; cls?: string }) {
  const Icon = appIcon(appOf(id).icon);
  return (
    <span className={`core-room-logo${off ? ' off' : ''}${cls ? ` ${cls}` : ''}`}>
      <Icon size={size} />
    </span>
  );
}

function Tag({ i }: { i: Item }) {
  return (
    <>
      {i.tag && <span className="core-rg-tag">{i.tag}</span>}
      {i.server && <span className="core-rg-tag">{SERVERS[i.server]}</span>}
    </>
  );
}

function SeatName({ st }: { st: string }) {
  const x = stationOf(st);
  return (
    <span className="mq-seat-n">
      <span className={`core-room-dot${x.live ? ' on' : ''}`} />
      <span className="mq-ell">{x.name}</span>
      {x.here && (
        <span className="mq-here" data-tip={t('This computer')}>
          <Laptop size={13} />
        </span>
      )}
    </span>
  );
}

const Mk = ({ on }: { on: boolean }) => <span className={`mq-mk${on ? ' on' : ''}`} />;

/** Ce que les vues reçoivent : l'état, l'état enregistré et les changements. */
interface Ops {
  m: Model;
  s: Model;
  setOwner: (k: string, room: string | null) => void;
  setAccess: (room: string, st: string, app: string, on: boolean) => void;
  addSeat: (room: string, st: string) => void;
  dropSeat: (room: string, st: string) => void;
  roomMenu: (e: MouseEvent, r: Room) => void;
  access: (room: string, st: string) => void;
}
const changedItem = (o: Ops, k: string) => ownerOf(o.s, k) !== ownerOf(o.m, k);
const changedSeat = (o: Ops, room: string, st: string) => {
  const a = o.s.seats[sk(room, st)];
  const b = o.m.seats[sk(room, st)];
  return !!a !== !!b || (!!a && !!b && (a.length !== b.length || a.some((x) => !b.includes(x))));
};
const changedRoom = (o: Ops, r: Room) => o.s.rooms.find((x) => x.id === r.id)?.name !== r.name;

/** Les régies en pastilles (renommer, supprimer). */
function RoomStrip(o: Ops) {
  return (
    <div className="mq-strip">
      {o.m.rooms.map((r) => (
        <button key={r.id} type="button" className="mq-rchip" onClick={(e) => o.roomMenu(e, r)}>
          <Mk on={changedRoom(o, r)} />
          <Clapperboard size={14} />
          {r.name}
          <small>{ITEMS.filter((i) => ownerOf(o.m, i.key) === r.id).length}</small>
        </button>
      ))}
    </div>
  );
}

// ---------- 1. Matrice ----------
function Matrix(o: Ops) {
  const { m } = o;
  const cols = m.rooms.length;
  return (
    <section className="st-card mq-mx">
      <div className="mq-mx-g" style={{ gridTemplateColumns: `minmax(118px, 1fr) repeat(${cols}, minmax(48px, 92px))` }}>
        <div className="mq-mx-h mq-mx-first" />
        {m.rooms.map((r) => (
          <button key={r.id} type="button" className="mq-mx-h mq-mx-room" onClick={(e) => o.roomMenu(e, r)}>
            <Mk on={changedRoom(o, r)} />
            <span className="mq-ell">{r.name}</span>
          </button>
        ))}
        {PLUGS.map((p) => {
          const list = itemsOf(p.id);
          return (
            <Fragment key={p.id}>
              <div className="mq-mx-grp mq-mx-first">
                <Logo id={p.id} off={!p.on} />
                <b>{p.name}</b>
                {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
              </div>
              {m.rooms.map((r) => {
                const n = list.filter((i) => ownerOf(m, i.key) === r.id).length;
                return (
                  <div key={r.id} className="mq-mx-grp mq-mx-n">
                    {n || ''}
                  </div>
                );
              })}
              {list.map((i) => (
                <Fragment key={i.key}>
                  <div className="mq-mx-name mq-mx-first">
                    <Mk on={changedItem(o, i.key)} />
                    <span className="mq-ell">{i.name}</span>
                    <Tag i={i} />
                  </div>
                  {m.rooms.map((r) => {
                    const on = ownerOf(m, i.key) === r.id;
                    return (
                      <div key={r.id} className="mq-mx-c">
                        <button type="button" className={`mq-pin${on ? ' on' : ''}`} aria-pressed={on} aria-label={`${i.name} · ${r.name}`} onClick={() => o.setOwner(i.key, on ? null : r.id)} />
                      </div>
                    );
                  })}
                </Fragment>
              ))}
            </Fragment>
          );
        })}
        <div className="mq-mx-grp mq-mx-first">
          <MonitorPlay size={16} />
          <b>{t('Stations')}</b>
        </div>
        {m.rooms.map((r) => (
          <div key={r.id} className="mq-mx-grp mq-mx-n">
            {STATIONS.filter((x) => m.seats[sk(r.id, x.id)]).length || ''}
          </div>
        ))}
        {STATIONS.map((x) => (
          <Fragment key={x.id}>
            <div className="mq-mx-name mq-mx-first">
              <Mk on={m.rooms.some((r) => changedSeat(o, r.id, x.id))} />
              <SeatName st={x.id} />
            </div>
            {m.rooms.map((r) => {
              const list = m.seats[sk(r.id, x.id)];
              return (
                <div key={r.id} className="mq-mx-c">
                  {list ? (
                    <button type="button" className="mq-acc-n" onClick={() => o.access(r.id, x.id)}>
                      {list.length}/{APPS.length}
                    </button>
                  ) : (
                    <button type="button" className="mq-pin" aria-label={`${x.name} · ${r.name}`} onClick={() => o.addSeat(r.id, x.id)} />
                  )}
                </div>
              );
            })}
          </Fragment>
        ))}
      </div>
    </section>
  );
}

// ---------- 2. Régies en tuiles ----------
/** Une petite régie : le mur d'écrans (un par canal, son logo ; au moins quatre), le pupitre et ses
 * postes (allumés en ligne). */
function Mini({ items, seats }: { items: Item[]; seats: { live: boolean; name: string }[] }) {
  const n = Math.max(4, items.length);
  return (
    <div className="mq-mini">
      <div className="mq-wall">
        {Array.from({ length: n }, (_, k) => {
          const i = items[k];
          return (
            <span key={k} className={`mq-mon${i ? ' on' : ''}`} data-tip={i ? label(i) : undefined}>
              {i && <Logo id={i.plugin} off={!appOf(i.plugin).on} />}
            </span>
          );
        })}
      </div>
      <div className="mq-desk">
        {seats.map((x, k) => (
          <span key={k} className={`mq-scr${x.live ? ' on' : ''}`} data-tip={x.name} />
        ))}
      </div>
    </div>
  );
}

function Board(o: Ops) {
  const { m } = o;
  const [open, setOpen] = useState<{ room: string; plugin?: string } | null>(null);
  const room = open && m.rooms.find((r) => r.id === open.room);
  return (
    <>
      <div className="mq-board">
        {m.rooms.map((r) => {
          const items = ITEMS.filter((i) => ownerOf(m, i.key) === r.id);
          const seats = STATIONS.filter((x) => m.seats[sk(r.id, x.id)]);
          const dirty = changedRoom(o, r) || ITEMS.some((i) => changedItem(o, i.key) && (ownerOf(m, i.key) === r.id || ownerOf(o.s, i.key) === r.id)) || STATIONS.some((x) => changedSeat(o, r.id, x.id));
          return (
            <section key={r.id} className={`st-card mq-tile${open?.room === r.id ? ' sel' : ''}`}>
              <button type="button" className="mq-tile-art" aria-label={r.name} onClick={() => setOpen({ room: r.id })}>
                <Mini items={items} seats={seats} />
              </button>
              <header className="mq-tile-h">
                <Mk on={dirty} />
                <h2>{r.name}</h2>
                <div className="st-spacer" />
                <button type="button" className="st-icon-btn ghost small" aria-label="Plus" onClick={(e) => o.roomMenu(e, r)}>
                  <Ellipsis size={15} />
                </button>
              </header>
              <div className="mq-badges">
                {PLUGS.filter((p) => items.some((i) => i.plugin === p.id)).map((p) => (
                  <button key={p.id} type="button" className="mq-badge" data-tip={p.name} onClick={() => setOpen({ room: r.id, plugin: p.id })}>
                    <Logo id={p.id} off={!p.on} />
                    <b>{items.filter((i) => i.plugin === p.id).length}</b>
                  </button>
                ))}
                <button type="button" className="mq-badge add" aria-label="Ajouter" onClick={() => setOpen({ room: r.id })}>
                  <Plus size={14} />
                </button>
              </div>
              <div className="mq-tile-seats">
                {seats.map((x) => (
                  <button key={x.id} type="button" className="mq-schip" onClick={() => o.access(r.id, x.id)}>
                    <span className={`core-room-dot${x.live ? ' on' : ''}`} />
                    {x.name}
                  </button>
                ))}
                <SeatAdd {...o} room={r.id} />
              </div>
            </section>
          );
        })}
      </div>
      {room && (
        <aside className="mq-drawer">
          <header className="mq-drawer-h">
            <Clapperboard size={16} />
            <h2>{room.name}</h2>
            <div className="st-spacer" />
            <button type="button" className="st-icon-btn ghost" aria-label="Fermer" onClick={() => setOpen(null)}>
              <X size={15} />
            </button>
          </header>
          <div className="mq-drawer-b">
            {PLUGS.map((p) => (
              <DrawerPlugin key={p.id} o={o} room={room.id} plugin={p.id} focus={open?.plugin === p.id} />
            ))}
          </div>
        </aside>
      )}
    </>
  );
}

function DrawerPlugin({ o, room, plugin, focus }: { o: Ops; room: string; plugin: string; focus: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (focus) ref.current?.scrollIntoView({ block: 'start', behavior: 'smooth' });
  }, [focus]);
  const p = appOf(plugin);
  return (
    <div ref={ref} className={`mq-dp${focus ? ' focus' : ''}`}>
      <div className="mq-dp-h">
        <Logo id={plugin} off={!p.on} />
        <b>{p.name}</b>
        {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
      </div>
      {itemsOf(plugin).map((i) => {
        const own = ownerOf(o.m, i.key);
        const other = own && own !== room;
        return (
          <div key={i.key} className={`mq-dp-l${other ? ' taken' : ''}`}>
            <Mk on={changedItem(o, i.key)} />
            <span className="mq-ell">{i.name}</span>
            <Tag i={i} />
            <div className="st-spacer" />
            {other && <span className="core-rg-other">{roomName(o.m, own)}</span>}
            <Switch checked={own === room} disabled={!!other} onChange={(v) => o.setOwner(i.key, v ? room : null)} />
          </div>
        );
      })}
    </div>
  );
}

function SeatAdd(o: Ops & { room: string }) {
  const out = STATIONS.filter((x) => !o.m.seats[sk(o.room, x.id)]);
  if (!out.length) return null;
  return (
    <button
      type="button"
      className="mq-schip add"
      aria-label={t('Station')}
      onClick={(e) => openContextMenu(e, out.map((x) => ({ label: x.name, side: x.here ? t('This computer') : undefined, onClick: () => o.addSeat(o.room, x.id) })))}
    >
      <Plus size={13} />
    </button>
  );
}

// ---------- 3. Plugins : liste et détail ----------
function Master(o: Ops) {
  const { m } = o;
  const [sel, setSel] = useState(PLUGS[0].id);
  const p = appOf(sel);
  const list = itemsOf(sel);
  const opts = [{ value: '', label: '—' }, ...m.rooms.map((r) => ({ value: r.id, label: r.name }))];
  return (
    <>
      <RoomStrip {...o} />
      <div className="mq-md">
        <nav className="st-card mq-md-list">
          {PLUGS.map((x) => {
            const all = itemsOf(x.id);
            const used = all.filter((i) => ownerOf(m, i.key)).length;
            return (
              <button key={x.id} type="button" className={`mq-md-i${x.id === sel ? ' on' : ''}`} onClick={() => setSel(x.id)}>
                <Logo id={x.id} size={26} cls="big" off={!x.on} />
                <span className="mq-md-t">
                  <b>
                    {x.name}
                    {all.some((i) => changedItem(o, i.key)) && <Mk on />}
                  </b>
                  <span className="mq-bar">
                    <i style={{ width: `${(used / all.length) * 100}%` }} />
                  </span>
                </span>
                <small>
                  {used}/{all.length}
                </small>
              </button>
            );
          })}
        </nav>
        <div className="mq-md-d">
          <section className="st-card">
            <header className="mq-pcard-h">
              <Logo id={sel} size={28} cls="big" off={!p.on} />
              <h2>{p.name}</h2>
              {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
            </header>
            <div className="mq-pcard-b">
              {list.map((i) => (
                <div key={i.key} className="mq-line">
                  <span className="mq-line-n">
                    <Mk on={changedItem(o, i.key)} />
                    <span className="mq-ell">{i.name}</span>
                    <Tag i={i} />
                  </span>
                  <Segmented className="mq-seg" value={ownerOf(m, i.key) ?? ''} options={opts} onChange={(v) => o.setOwner(i.key, v || null)} />
                </div>
              ))}
            </div>
          </section>
          <section className="st-card">
            <header className="mq-pcard-h">
              <MonitorPlay size={18} />
              <h2>{t('Stations')}</h2>
            </header>
            <div className="mq-acc-g" style={{ gridTemplateColumns: `minmax(118px, 1fr) repeat(${m.rooms.length}, minmax(48px, 84px))` }}>
              <span />
              {m.rooms.map((r) => (
                <span key={r.id} className="mq-acc-th mq-ell">
                  {r.name}
                </span>
              ))}
              {STATIONS.map((x) => (
                <Fragment key={x.id}>
                  <span className="mq-acc-st">
                    <Mk on={m.rooms.some((r) => (o.s.seats[sk(r.id, x.id)]?.includes(sel) ?? false) !== (m.seats[sk(r.id, x.id)]?.includes(sel) ?? false))} />
                    <SeatName st={x.id} />
                  </span>
                  {m.rooms.map((r) => (
                    <span key={r.id} className="mq-acc-c">
                      <Switch checked={!!m.seats[sk(r.id, x.id)]?.includes(sel)} title={`${x.name} · ${r.name}`} onChange={(v) => o.setAccess(r.id, x.id, sel, v)} />
                    </span>
                  ))}
                </Fragment>
              ))}
            </div>
          </section>
        </div>
      </div>
    </>
  );
}

// ---------- 4. Glisser ----------
function Drag(o: Ops) {
  const { m } = o;
  const [over, setOver] = useState<string | null>(null);
  const zone = (id: string) => ({
    onDragOver: (e: DragEvent) => {
      e.preventDefault();
      setOver(id);
    },
    onDragLeave: (e: DragEvent) => {
      if (!(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node)) setOver((x) => (x === id ? null : x));
    },
    onDrop: (e: DragEvent) => {
      e.preventDefault();
      setOver(null);
      const k = e.dataTransfer.getData('text/item');
      const st = e.dataTransfer.getData('text/station');
      if (k) o.setOwner(k, id === 'pool' ? null : id);
      if (st && id !== 'pool' && !m.seats[sk(id, st)]) o.addSeat(id, st);
    },
  });
  const moveMenu = (e: MouseEvent, i: Item) =>
    openContextMenu(e, [
      ...m.rooms.map((r) => ({ label: r.name, icon: ownerOf(m, i.key) === r.id ? <Check size={14} /> : <span style={{ width: 14 }} />, onClick: () => o.setOwner(i.key, r.id) })),
      'sep' as const,
      { label: 'Libre', icon: ownerOf(m, i.key) ? <span style={{ width: 14 }} /> : <Check size={14} />, onClick: () => o.setOwner(i.key, null) },
    ]);
  const chip = (i: Item) => (
    <button
      key={i.key}
      type="button"
      className={`mq-dchip${changedItem(o, i.key) ? ' mq-ch' : ''}`}
      draggable
      onDragStart={(e) => {
        e.dataTransfer.setData('text/item', i.key);
        e.dataTransfer.effectAllowed = 'move';
      }}
      onClick={(e) => moveMenu(e, i)}
    >
      {i.name}
      <Tag i={i} />
    </button>
  );
  const groups = (items: Item[]) =>
    PLUGS.filter((p) => items.some((i) => i.plugin === p.id)).map((p) => (
      <div key={p.id} className="mq-dgrp">
        <span className="mq-dgrp-h" data-tip={p.name}>
          <Logo id={p.id} off={!p.on} />
        </span>
        <span className="mq-chips">{items.filter((i) => i.plugin === p.id).map(chip)}</span>
      </div>
    ));
  const free = ITEMS.filter((i) => !ownerOf(m, i.key));
  return (
    <div className="mq-dd">
      <aside className="mq-dd-side">
        <section className={`st-card mq-pool${over === 'pool' ? ' over' : ''}`} {...zone('pool')}>
          <header className="mq-pool-h">
            Libres <small>{free.length}</small>
          </header>
          <div className="mq-pool-b">{free.length ? groups(free) : <div className="mq-none">—</div>}</div>
        </section>
        <section className="st-card mq-pool">
          <header className="mq-pool-h">{t('Stations')}</header>
          <div className="mq-pool-b mq-chips">
            {STATIONS.map((x) => (
              <span
                key={x.id}
                className="mq-dchip st"
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.setData('text/station', x.id);
                  e.dataTransfer.effectAllowed = 'copy';
                }}
              >
                <SeatName st={x.id} />
              </span>
            ))}
          </div>
        </section>
      </aside>
      <div className="mq-dd-rooms">
        {m.rooms.map((r) => {
          const items = ITEMS.filter((i) => ownerOf(m, i.key) === r.id);
          const seats = STATIONS.filter((x) => m.seats[sk(r.id, x.id)]);
          return (
            <section key={r.id} className={`st-card mq-drop${over === r.id ? ' over' : ''}`} {...zone(r.id)}>
              <header className="mq-room-h">
                <Mk on={changedRoom(o, r)} />
                <Clapperboard size={16} />
                <h2>{r.name}</h2>
                <small>{items.length}</small>
                <div className="st-spacer" />
                <button type="button" className="st-icon-btn ghost small" aria-label="Plus" onClick={(e) => o.roomMenu(e, r)}>
                  <Ellipsis size={15} />
                </button>
              </header>
              <div className="mq-drop-b">{items.length ? groups(items) : <div className="mq-drop-empty" />}</div>
              <div className="mq-tile-seats">
                {seats.map((x) => (
                  <button key={x.id} type="button" className={`mq-schip${changedSeat(o, r.id, x.id) ? ' mq-ch' : ''}`} onClick={() => o.access(r.id, x.id)}>
                    <span className={`core-room-dot${x.live ? ' on' : ''}`} />
                    {x.name}
                  </button>
                ))}
                <SeatAdd {...o} room={r.id} />
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
}

// ---------- Les fenêtres ----------
/** Les plugins auxquels un poste a accès dans une régie. */
function Access({ o, room, st, onClose }: { o: Ops; room: string; st: string; onClose: () => void }) {
  const list = o.m.seats[sk(room, st)] ?? [];
  const before = o.s.seats[sk(room, st)];
  return (
    <Modal
      title={
        <>
          {stationOf(st).name} <span className="core-recap-count">{roomName(o.m, room)}</span>
        </>
      }
      icon={<MonitorPlay size={16} />}
      onClose={onClose}
      onSubmit={onClose}
      footer={
        <>
          <button
            type="button"
            className="st-btn danger mq-left"
            onClick={() => {
              o.dropSeat(room, st);
              onClose();
            }}
          >
            Retirer
          </button>
          <button type="submit" className="st-btn primary">
            OK
          </button>
        </>
      }
    >
      <div className="mq-accl">
        {APPS.map((a) => (
          <label key={a.id} className="mq-accl-l">
            <Mk on={!!before && before.includes(a.id) !== list.includes(a.id)} />
            <Logo id={a.id} off={!a.on} />
            <span className="mq-ell">{a.name}</span>
            <div className="st-spacer" />
            <Switch checked={list.includes(a.id)} onChange={(v) => o.setAccess(room, st, a.id, v)} />
          </label>
        ))}
      </div>
    </Modal>
  );
}

/** La nouvelle régie : son nom, ses canaux libres (par plugin), ses postes. */
function Create({ m, onClose, onCreate }: { m: Model; onClose: () => void; onCreate: (name: string, items: string[], seats: string[]) => void }) {
  const next = () => {
    let n = 0;
    let name = '';
    do name = `Régie ${String.fromCharCode(65 + n++)}`;
    while (m.rooms.some((r) => r.name === name));
    return name;
  };
  const [name, setName] = useState(next);
  const [items, setItems] = useState<string[]>([]);
  const [seats, setSeats] = useState<string[]>([]);
  const tog = (l: string[], x: string) => (l.includes(x) ? l.filter((y) => y !== x) : [...l, x]);
  const submit = () => {
    const n = name.trim();
    if (!n || m.rooms.some((r) => r.name === n)) return toast('Chaque régie a son propre nom', 'error');
    onCreate(n, items, seats);
  };
  return (
    <Modal
      title={t('New control room')}
      icon={<Clapperboard size={16} />}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary">
            Créer
          </button>
        </>
      }
    >
      <div className="core-rg-form">
        <span>{t('Name')}</span>
        <input value={name} onChange={(e) => setName(e.target.value)} />
        <div className="core-rg-sep" />
        {PLUGS.map((p) => {
          const free = itemsOf(p.id).filter((i) => !ownerOf(m, i.key));
          if (!free.length) return null;
          return (
            <Fragment key={p.id}>
              <span className="mq-form-p">
                <Logo id={p.id} />
                {p.name}
              </span>
              <div className="core-rg-picks">
                {free.map((i) => {
                  const on = items.includes(i.key);
                  return (
                    <button key={i.key} type="button" className={`core-rg-pick${on ? ' on' : ''}`} aria-pressed={on} onClick={() => setItems(tog(items, i.key))}>
                      {on && <Check size={13} />}
                      {i.name}
                      <Tag i={i} />
                    </button>
                  );
                })}
              </div>
            </Fragment>
          );
        })}
        <div className="core-rg-sep" />
        <span>{t('Stations')}</span>
        <div className="core-rg-picks">
          {STATIONS.map((x) => {
            const on = seats.includes(x.id);
            return (
              <button key={x.id} type="button" className={`core-rg-pick${on ? ' on' : ''}`} aria-pressed={on} onClick={() => setSeats(tog(seats, x.id))}>
                {on && <Check size={13} />}
                {x.name}
              </button>
            );
          })}
        </div>
      </div>
    </Modal>
  );
}

function Recap({ lines, busy, onDrop, onSave, onClose }: { lines: Line[]; busy: boolean; onDrop: (l: Line) => void; onSave: () => void; onClose: () => void }) {
  const n = lines.length;
  return (
    <Modal
      wide
      title={
        <>
          {t('Changes')} <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && onSave()}
      footer={
        <button type="submit" className="st-btn primary" disabled={busy}>
          <Save size={14} /> Enregistrer {n} changement{n > 1 ? 's' : ''}
        </button>
      }
    >
      <div className="core-recap">
        {lines.map((l) => (
          <div key={l.id} className="core-recap-l">
            <span className="core-recap-path">
              {l.path.map((p, i) => (
                <Fragment key={i}>
                  <span>{p}</span>
                  <ChevronRight size={12} />
                </Fragment>
              ))}
              <b>{l.field}</b>
            </span>
            <span className="core-recap-v">
              {l.from !== undefined ? (
                <>
                  <span className="core-recap-old">{l.from}</span>
                  <ArrowRight size={13} />
                  <span className="core-recap-new">{l.to}</span>
                </>
              ) : (
                <span className="core-recap-new">{l.to}</span>
              )}
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(l)}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

// ---------- Le menu ----------
function Nav({ dirty }: { dirty: boolean }) {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} on status={(dirty ? 'mq' : undefined) as never} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} onClick={go} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label={t('AI')} onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

// ---------- L'appli ----------
type View = 'matrix' | 'board' | 'plugins' | 'drag';
const VIEWS: { value: View; icon: ReactNode; label: string }[] = [
  { value: 'matrix', icon: <Grid3x3 size={14} />, label: 'Matrice' },
  { value: 'board', icon: <PanelsTopLeft size={14} />, label: 'Régies' },
  { value: 'plugins', icon: <LayoutPanelLeft size={14} />, label: 'Plugins' },
  { value: 'drag', icon: <Hand size={14} />, label: 'Glisser' },
];

function App() {
  const [view, setView] = useState<View>(() => VIEWS.find((v) => `#${v.value}` === location.hash)?.value ?? 'matrix');
  const [saved, setSaved] = useState<Model>(SAVED);
  const [m, setM] = useState<Model>(SAVED);
  const [creating, setCreating] = useState(false);
  const [acc, setAcc] = useState<{ room: string; st: string } | null>(null);
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const lines = linesOf(saved, m);
  const n = lines.length;

  useEffect(() => {
    history.replaceState(null, '', `#${view}`);
  }, [view]);
  useEffect(() => {
    if (!n && !busy) setRecap(false);
  }, [n, busy]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setRecap(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [n]);

  const setOwner = (k: string, room: string | null) => setM((x) => ({ ...x, owner: { ...x.owner, [k]: room } }));
  // Un poste est dans une régie tant qu'il y a accès à au moins un plugin.
  const setAccess = (room: string, st: string, app: string, on: boolean) =>
    setM((x) => {
      const k = sk(room, st);
      const cur = (x.seats[k] ?? []).filter((a) => a !== app);
      const next = on ? ALL.filter((a) => a === app || cur.includes(a)) : cur;
      const seats = { ...x.seats };
      if (next.length) seats[k] = next;
      else delete seats[k];
      return { ...x, seats };
    });
  const addSeat = (room: string, st: string) => setM((x) => ({ ...x, seats: { ...x.seats, [sk(room, st)]: saved.seats[sk(room, st)] ?? ALL } }));
  const dropSeat = (room: string, st: string) =>
    setM((x) => {
      const seats = { ...x.seats };
      delete seats[sk(room, st)];
      return { ...x, seats };
    });
  const rename = async (r: Room) => {
    const name = (await promptDialog({ title: 'Renommer', label: t('Name'), value: r.name, confirm: 'Renommer' }))?.trim();
    if (!name || name === r.name) return;
    if (m.rooms.some((x) => x.id !== r.id && x.name === name)) return toast('Chaque régie a son propre nom', 'error');
    setM((x) => ({ ...x, rooms: x.rooms.map((y) => (y.id === r.id ? { ...y, name } : y)) }));
  };
  const remove = async (r: Room) => {
    if (!(await confirmDialog({ title: `Supprimer ${r.name} ?`, confirm: 'Supprimer', danger: true }))) return;
    setM((x) => ({
      rooms: x.rooms.filter((y) => y.id !== r.id),
      owner: Object.fromEntries(Object.entries(x.owner).map(([k, v]) => [k, v === r.id ? null : v])),
      seats: Object.fromEntries(Object.entries(x.seats).filter(([k]) => !k.startsWith(`${r.id}|`))),
    }));
  };
  const roomMenu = (e: MouseEvent, r: Room) =>
    openContextMenu(e, [
      { label: 'Renommer…', onClick: () => void rename(r) },
      'sep',
      { label: 'Supprimer', danger: true, onClick: () => void remove(r) },
    ] as MenuEntry[]);
  const create = (name: string, items: string[], seats: string[]) => {
    const id = `n${Date.now()}`;
    setM((x) => ({
      rooms: [...x.rooms, { id, name }],
      owner: { ...x.owner, ...Object.fromEntries(items.map((k) => [k, id])) },
      seats: { ...x.seats, ...Object.fromEntries(seats.map((st) => [sk(id, st), ALL])) },
    }));
    setCreating(false);
  };
  const discard = () =>
    void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((ok) => ok && setM(saved));
  const save = () => {
    setBusy(true);
    setTimeout(() => {
      setSaved(m);
      setBusy(false);
    }, 800);
  };

  const ops: Ops = { m, s: saved, setOwner, setAccess, addSeat, dropSeat, roomMenu, access: (room, st) => setAcc({ room, st }) };
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            {n > 0 && (
              <span className="core-save">
                <button type="button" className="st-btn" onClick={discard} aria-label="Annuler">
                  <RotateCcw size={14} /> <span className="mq-wide">Annuler</span>
                </button>
                <button type="button" className="st-btn primary" onClick={() => setRecap(true)}>
                  <Save size={14} /> <span className="mq-wide">Enregistrer</span> <span className="core-save-n">{n}</span>
                </button>
              </span>
            )}
            <span className="mq-wide">
              <ServerClock name="strata-01" tz="Europe/Paris" />
            </span>
            <button type="button" className="st-help" title={t('Theme')}>
              <Moon size={17} />
            </button>
            <button type="button" className="st-help mq-wide" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav dirty={n > 0} />}>
          <PageHero
            icon={<Clapperboard size={26} />}
            title={t('Control rooms')}
            actions={
              <div className="mq-acts">
                <Segmented
                  className="mq-view"
                  value={view}
                  options={VIEWS.map((v) => ({
                    value: v.value,
                    title: v.label,
                    label: (
                      <>
                        {v.icon} <span className="mq-wide">{v.label}</span>
                      </>
                    ),
                  }))}
                  onChange={setView}
                />
                <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
                  <Plus size={14} /> Régie
                </button>
              </div>
            }
          />
          {!m.rooms.length ? (
            <div className="mq-none big">—</div>
          ) : view === 'matrix' ? (
            <Matrix {...ops} />
          ) : view === 'board' ? (
            <Board {...ops} />
          ) : view === 'plugins' ? (
            <Master {...ops} />
          ) : (
            <Drag {...ops} />
          )}
        </SidePage>
      </div>
      {acc && m.rooms.some((r) => r.id === acc.room) && <Access o={ops} room={acc.room} st={acc.st} onClose={() => setAcc(null)} />}
      {creating && <Create m={m} onClose={() => setCreating(false)} onCreate={create} />}
      {recap && n > 0 && <Recap lines={lines} busy={busy} onDrop={(l) => setM((x) => l.revert(x))} onSave={save} onClose={() => setRecap(false)} />}
      <ContextMenuHost />
      <DialogHost />
      <Toasts />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
