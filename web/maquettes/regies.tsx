// Maquette : Réglages › Production › Régies rangée par plugin, en deux vues. « Régies » : une carte par
// régie, ses ressources rangées par plugin (logo, nom, ses canaux), puis ses postes et les plugins
// auxquels chacun a accès (les logos). « Plugins » : une carte par plugin, chaque canal dit sa régie
// (une seule à la fois), puis les postes par régie. Rien n'est écrit tout de suite : chaque changement
// attend l'« Enregistrer » du Core, en haut. Faite avec les vrais composants et le vrai CSS du Core ;
// données fausses, sans serveur.
// Construite par docs/maquettes/build-regies.mjs en un seul fichier : docs/maquettes/regies.html.
import { Fragment, StrictMode, useEffect, useState, type MouseEvent } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, ArrowRight, BellRing, BrainCircuit, Check, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, Columns3, Ellipsis, EthernetPort, FileCog, Gauge, Globe,
  Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, MonitorPlay, Moon, Network, Newspaper, Plus, RotateCcw, Save, ServerCog, Server as ServersIcon, Settings as SettingsIcon, ScrollText,
  ToggleRight, Users, X, Blocks, Laptop,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import {
  ContextMenuHost, DialogHost, Modal, NavItem, NavSection, Segmented, ServerClock, SidePage, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, openContextMenu, promptDialog, setLang, setTheme, t, toast,
  type MenuEntry,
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
const CAT_NAME: Record<Cat, string> = { play: 'Players', rec: 'Recorders', gfx: 'Graphics', str: 'Streams' };
const CATS: Cat[] = ['play', 'rec', 'gfx', 'str'];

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
  { key: 'recplay/p1', plugin: 'recplay', server: '', name: 'Player 1', tag: 'SDI', cat: 'play' },
  { key: 'recplay/p2', plugin: 'recplay', server: '', name: 'Player 2', tag: 'SDI', cat: 'play' },
  { key: 'recplay/p3', plugin: 'recplay', server: '', name: 'Player 3', tag: 'NDI', cat: 'play' },
  { key: 'recplay/r1', plugin: 'recplay', server: '', name: 'Rec 1', cat: 'rec' },
  { key: 'recplay/r2', plugin: 'recplay', server: '', name: 'Rec 2', cat: 'rec' },
  { key: 'graphics/pgm-a', plugin: 'graphics', server: '', name: 'PGM A', cat: 'gfx' },
  { key: 'graphics/pgm-b', plugin: 'graphics', server: '', name: 'PGM B', cat: 'gfx' },
  { key: 's2/graphics/pgm-a', plugin: 'graphics', server: 's2', name: 'PGM A', cat: 'gfx' },
  { key: 'livecut/in1', plugin: 'livecut', server: '', name: 'Ingest 1', cat: 'rec' },
  { key: 'livecut/in2', plugin: 'livecut', server: '', name: 'Ingest 2', cat: 'rec' },
  { key: 'restream/st1', plugin: 'restream', server: '', name: 'Stream 1', cat: 'str' },
  { key: 'restream/st2', plugin: 'restream', server: '', name: 'Stream 2', cat: 'str' },
];
/** Les plugins qui ont des canaux, par nom. */
const PLUGS = APPS.filter((a) => ITEMS.some((i) => i.plugin === a.id));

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
 * (`<régie>|<poste>` → ses plugins). */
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
      field: i.server ? `${i.name} · ${SERVERS[i.server]}` : i.name,
      from: roomName(s, a),
      to: roomName(c, b),
      revert: (m) => ({ ...m, owner: { ...m.owner, [i.key]: isGone(a) ? b : a } }),
    });
  }
  for (const r of c.rooms) {
    if (isNew(r.id)) {
      for (const st of STATIONS)
        if (c.seats[sk(r.id, st.id)]) out.push(seatLine(r, st.id, 'Ajouté'));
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

  function seatLine(r: Room, st: string, to: string, back?: string[]): Line {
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
  }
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

const menuAt = (e: MouseEvent, entries: MenuEntry[]) => {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  openContextMenu({ clientX: r.left, clientY: r.bottom + 4 }, entries);
};

/** Les plugins auxquels un poste a accès dans une régie : un logo chacun, gris sans accès. */
function Access({ list, dirty, onFlip }: { list: string[]; dirty: (app: string) => boolean; onFlip: (app: string) => void }) {
  return (
    <span className="mq-acc">
      {APPS.map((a) => {
        const on = list.includes(a.id);
        return (
          <button key={a.id} type="button" className={`mq-acc-b${dirty(a.id) ? ' mq-ch' : ''}`} aria-pressed={on} data-tip={a.name} aria-label={a.name} onClick={() => onFlip(a.id)}>
            <Logo id={a.id} off={!on} />
          </button>
        );
      })}
    </span>
  );
}

function Seat({ st }: { st: string }) {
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

function Tag({ i }: { i: Item }) {
  return (
    <>
      {i.tag && <span className="core-rg-tag">{i.tag}</span>}
      {i.server && <span className="core-rg-tag">{SERVERS[i.server]}</span>}
    </>
  );
}

// ---------- La page ----------
interface Ops {
  m: Model;
  s: Model;
  setOwner: (k: string, room: string | null) => void;
  flip: (room: string, st: string, app: string) => void;
  addSeat: (room: string, st: string) => void;
  dropSeat: (room: string, st: string) => void;
  roomMenu: (e: MouseEvent, r: Room) => void;
}

/** Vue « Régies » : une carte par régie, ses canaux par plugin, ses postes. */
function ByRoom({ m, s, setOwner, flip, addSeat, dropSeat, roomMenu }: Ops) {
  const free = (plugin?: string) => ITEMS.filter((i) => (!plugin || i.plugin === plugin) && !ownerOf(m, i.key));
  const pickMenu = (e: MouseEvent, room: string, plugin?: string) => {
    const entries: MenuEntry[] = [];
    for (const p of plugin ? [appOf(plugin)] : PLUGS) {
      const all = ITEMS.filter((i) => i.plugin === p.id && ownerOf(m, i.key) !== room);
      if (!all.length) continue;
      if (!plugin) {
        if (entries.length) entries.push('sep');
        entries.push({ note: p.name });
      }
      for (const i of all) {
        const o = ownerOf(m, i.key);
        entries.push({ label: i.server ? `${i.name} · ${SERVERS[i.server]}` : i.name, disabled: !!o, side: o ? roomName(m, o) : undefined, onClick: () => setOwner(i.key, room) });
      }
    }
    if (!entries.length) entries.push({ note: '—' });
    menuAt(e, entries);
  };
  return (
    <div className="mq-rooms">
      {m.rooms.map((r) => {
        const items = ITEMS.filter((i) => ownerOf(m, i.key) === r.id);
        const plugs = PLUGS.filter((p) => items.some((i) => i.plugin === p.id));
        const seats = STATIONS.filter((x) => m.seats[sk(r.id, x.id)]);
        const was = s.rooms.find((x) => x.id === r.id);
        return (
          <section key={r.id} className="st-card mq-room">
            <header className="mq-room-h">
              <span className={`mq-mk${!was || was.name !== r.name ? ' on' : ''}`} />
              <Clapperboard size={16} />
              <h2>{r.name}</h2>
              <div className="st-spacer" />
              <button type="button" className="st-icon-btn ghost small" aria-label="Plus" onClick={(e) => roomMenu(e, r)}>
                <Ellipsis size={15} />
              </button>
            </header>
            <div className="mq-room-b">
              {plugs.map((p) => (
                <div key={p.id} className="mq-plug">
                  <span className="mq-plug-n">
                    <Logo id={p.id} off={!p.on} />
                    <span className="mq-ell">{p.name}</span>
                    {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
                  </span>
                  <span className="mq-chips">
                    {items
                      .filter((i) => i.plugin === p.id)
                      .map((i) => (
                        <span key={i.key} className={`mq-chip${ownerOf(s, i.key) !== r.id ? ' mq-ch' : ''}`}>
                          {i.name}
                          <Tag i={i} />
                          <button type="button" className="mq-chip-x" aria-label="Retirer" onClick={() => setOwner(i.key, null)}>
                            <X size={12} />
                          </button>
                        </span>
                      ))}
                    {free(p.id).length > 0 && (
                      <button type="button" className="mq-chip-add" aria-label="Ajouter" onClick={(e) => pickMenu(e, r.id, p.id)}>
                        <Plus size={13} />
                      </button>
                    )}
                  </span>
                </div>
              ))}
              {!plugs.length && <div className="mq-none">—</div>}
              <div className="mq-foot">
                <button type="button" className="st-btn small ghost" onClick={(e) => pickMenu(e, r.id)}>
                  <Plus size={13} /> Plugin
                </button>
              </div>
            </div>
            <div className="mq-sub-h">
              {t('Stations')} <small>{seats.length}</small>
            </div>
            <div className="mq-room-b">
              {seats.map((x) => {
                const k = sk(r.id, x.id);
                const list = m.seats[k];
                const before = s.seats[k];
                return (
                  <div key={x.id} className={`mq-seat${!before ? ' mq-ch' : ''}`}>
                    <Seat st={x.id} />
                    <Access list={list} dirty={(a) => !!before && before.includes(a) !== list.includes(a)} onFlip={(a) => flip(r.id, x.id, a)} />
                    <button type="button" className="st-icon-btn ghost small mq-seat-x" aria-label="Retirer" onClick={() => dropSeat(r.id, x.id)}>
                      <X size={13} />
                    </button>
                  </div>
                );
              })}
              <div className="mq-foot">
                <button
                  type="button"
                  className="st-btn small ghost"
                  onClick={(e) => {
                    const out = STATIONS.filter((x) => !m.seats[sk(r.id, x.id)]);
                    menuAt(e, out.length ? out.map((x) => ({ label: x.name, side: x.here ? t('This computer') : undefined, onClick: () => addSeat(r.id, x.id) })) : [{ note: '—' }]);
                  }}
                >
                  <Plus size={13} /> {t('Station')}
                </button>
              </div>
            </div>
          </section>
        );
      })}
    </div>
  );
}

/** Vue « Plugins » : une carte par plugin, la régie de chacun de ses canaux ; puis les postes. */
function ByPlugin({ m, s, setOwner, flip, addSeat, dropSeat, roomMenu }: Ops) {
  const opts = [{ value: '', label: '—' }, ...m.rooms.map((r) => ({ value: r.id, label: r.name }))];
  return (
    <>
      <div className="mq-strip">
        {m.rooms.map((r) => {
          const was = s.rooms.find((x) => x.id === r.id);
          return (
            <button key={r.id} type="button" className="mq-rchip" onClick={(e) => roomMenu(e, r)}>
              <span className={`mq-mk${!was || was.name !== r.name ? ' on' : ''}`} />
              <Clapperboard size={14} />
              {r.name}
              <small>{ITEMS.filter((i) => ownerOf(m, i.key) === r.id).length}</small>
            </button>
          );
        })}
      </div>
      <div className="mq-plugs">
        {PLUGS.map((p) => {
          const items = ITEMS.filter((i) => i.plugin === p.id);
          const cats = CATS.filter((c) => items.some((i) => i.cat === c));
          return (
            <section key={p.id} className="st-card mq-pcard">
              <header className="mq-pcard-h">
                <Logo id={p.id} size={28} cls="big" off={!p.on} />
                <h2>{p.name}</h2>
                {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
                <div className="st-spacer" />
                <small>
                  {items.filter((i) => ownerOf(m, i.key)).length}/{items.length}
                </small>
              </header>
              <div className="mq-pcard-b">
                {cats.map((c) => (
                  <Fragment key={c}>
                    {cats.length > 1 && <div className="mq-cat">{CAT_NAME[c]}</div>}
                    {items
                      .filter((i) => i.cat === c)
                      .map((i) => (
                        <div key={i.key} className={`mq-line${ownerOf(s, i.key) !== ownerOf(m, i.key) ? ' mq-ch' : ''}`}>
                          <span className="mq-line-n">
                            <span className="mq-mk" />
                            <span className="mq-ell">{i.name}</span>
                            <Tag i={i} />
                          </span>
                          <Segmented value={ownerOf(m, i.key) ?? ''} options={opts} onChange={(v) => setOwner(i.key, v || null)} />
                        </div>
                      ))}
                  </Fragment>
                ))}
              </div>
            </section>
          );
        })}
      </div>
      <section className="st-card mq-seats">
        <header className="mq-pcard-h">
          <MonitorPlay size={18} />
          <h2>{t('Stations')}</h2>
        </header>
        <div className="mq-seats-g" style={{ gridTemplateColumns: `minmax(150px, 1fr) repeat(${m.rooms.length}, max-content)` }}>
          <span />
          {m.rooms.map((r) => (
            <span key={r.id} className="mq-seats-th">
              {r.name}
            </span>
          ))}
          {STATIONS.map((x) => (
            <Fragment key={x.id}>
              <span className="mq-seats-st">
                <Seat st={x.id} />
              </span>
              {m.rooms.map((r) => {
                const k = sk(r.id, x.id);
                const list = m.seats[k];
                const before = s.seats[k];
                return (
                  <span key={r.id} className={`mq-seats-c${list && !before ? ' mq-ch' : ''}${!list && before ? ' mq-ch' : ''}`}>
                    {list ? (
                      <>
                        <Access list={list} dirty={(a) => !!before && before.includes(a) !== list.includes(a)} onFlip={(a) => flip(r.id, x.id, a)} />
                        <button type="button" className="st-icon-btn ghost small mq-seat-x" aria-label="Retirer" onClick={() => dropSeat(r.id, x.id)}>
                          <X size={13} />
                        </button>
                      </>
                    ) : (
                      <button type="button" className="mq-seat-add" aria-label="Ajouter" onClick={() => addSeat(r.id, x.id)}>
                        <Plus size={14} />
                      </button>
                    )}
                  </span>
                );
              })}
            </Fragment>
          ))}
        </div>
      </section>
    </>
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
          const free = ITEMS.filter((i) => i.plugin === p.id && !ownerOf(m, i.key));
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
function App() {
  const [view, setView] = useState<'rooms' | 'plugins'>(() => (location.hash === '#plugins' ? 'plugins' : 'rooms'));
  const [saved, setSaved] = useState<Model>(SAVED);
  const [m, setM] = useState<Model>(SAVED);
  const [creating, setCreating] = useState(false);
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const lines = linesOf(saved, m);
  const n = lines.length;

  useEffect(() => {
    history.replaceState(null, '', view === 'plugins' ? '#plugins' : '#');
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
  const flip = (room: string, st: string, app: string) =>
    setM((x) => {
      const k = sk(room, st);
      const cur = x.seats[k] ?? [];
      return { ...x, seats: { ...x.seats, [k]: cur.includes(app) ? cur.filter((a) => a !== app) : [...cur, app] } };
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
    menuAt(e, [
      { label: 'Renommer…', onClick: () => void rename(r) },
      'sep',
      { label: 'Supprimer', danger: true, onClick: () => void remove(r) },
    ]);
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

  const ops: Ops = { m, s: saved, setOwner, flip, addSeat, dropSeat, roomMenu };
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            {n > 0 && (
              <span className="core-save">
                <button type="button" className="st-btn" onClick={discard}>
                  <RotateCcw size={14} /> Annuler
                </button>
                <button type="button" className="st-btn primary" onClick={() => setRecap(true)}>
                  <Save size={14} /> Enregistrer <span className="core-save-n">{n}</span>
                </button>
              </span>
            )}
            <ServerClock name="strata-01" tz="Europe/Paris" />
            <button type="button" className="st-help" title={t('Theme')}>
              <Moon size={17} />
            </button>
            <button type="button" className="st-help" title={t('Help')}>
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
                  options={[
                    { value: 'rooms', label: <><Columns3 size={14} /> Régies</>, title: 'Par régie' },
                    { value: 'plugins', label: <><Blocks size={14} /> Plugins</>, title: 'Par plugin' },
                  ]}
                  onChange={setView}
                />
                <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
                  <Plus size={14} /> Régie
                </button>
              </div>
            }
          />
          {!m.rooms.length ? <div className="mq-none big">—</div> : view === 'rooms' ? <ByRoom {...ops} /> : <ByPlugin {...ops} />}
        </SidePage>
      </div>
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
