// Maquette : Réglages › Production › Régies rangée par plugin, trois propositions à comparer. Les
// régies restent en onglets (renommer et supprimer dans l'en-tête, « + » pour en créer) ; dans
// l'onglet d'une régie :
// - Cartes : une carte par plugin, ses canaux en pastilles à cocher (pris ailleurs : grisés, avec
//   la régie) ; une carte des postes, un logo par plugin (gris sans accès).
// - Bandes : une bande par plugin, ses canaux en vignettes ; les postes en tableau, une colonne par
//   plugin.
// - Liste : les plugins à gauche, le plugin choisi à droite (ses canaux, les postes qui y ont accès).
// Rien n'est écrit tout de suite : chaque changement attend l'« Enregistrer » du Core, en haut. Faite
// avec les vrais composants et le vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-regies.mjs en un seul fichier : docs/maquettes/regies.html.
import { Fragment, StrictMode, useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, ArrowRight, BellRing, BrainCircuit, Check, ChevronRight, Circle, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort, FileCog, Gauge, Globe, Gpu as GpuIcon,
  HardDrive, KeyRound, Laptop, Layers, LayoutDashboard, LayoutGrid, LayoutPanelLeft, MonitorPlay, Moon, Network, Newspaper, Play, Plus, Radio, RotateCcw, Rows3, Save, ServerCog,
  Server as ServersIcon, Settings as SettingsIcon, ScrollText, ToggleRight, Trash2, Tv, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import {
  ContextMenuHost, DialogHost, Modal, NavItem, NavSection, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, openContextMenu,
  setLang, setTheme, t, toast,
} from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';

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

/** Ce que les vues reçoivent : la régie montrée, l'état, l'état enregistré et les changements. */
interface Ops {
  room: Room;
  m: Model;
  s: Model;
  setOwner: (k: string, room: string | null) => void;
  setAccess: (room: string, st: string, app: string, on: boolean) => void;
  addSeat: (room: string, st: string) => void;
  dropSeat: (room: string, st: string) => void;
}
const changedItem = (o: Ops, k: string) => ownerOf(o.s, k) !== ownerOf(o.m, k);
const changedAcc = (o: Ops, st: string, app: string) => {
  const a = o.s.seats[sk(o.room.id, st)];
  const b = o.m.seats[sk(o.room.id, st)];
  return !!a && !!b && a.includes(app) !== b.includes(app);
};
const newSeat = (o: Ops, st: string) => !o.s.seats[sk(o.room.id, st)];
/** L'état d'un canal pour la régie montrée : à elle, libre, ou pris par une autre (son nom). */
const stateOf = (o: Ops, i: Item) => {
  const own = ownerOf(o.m, i.key);
  return { on: own === o.room.id, taken: own && own !== o.room.id ? roomName(o.m, own) : null };
};
const toggle = (o: Ops, i: Item) => {
  const { on, taken } = stateOf(o, i);
  if (!taken) o.setOwner(i.key, on ? null : o.room.id);
};
const seatsOf = (o: Ops) => STATIONS.filter((x) => o.m.seats[sk(o.room.id, x.id)]);
const inRoom = (o: Ops, plugin: string) => itemsOf(plugin).filter((i) => ownerOf(o.m, i.key) === o.room.id).length;

/** « + Poste » : les postes qui ne sont pas encore dans la régie. */
function SeatAdd({ o, chip }: { o: Ops; chip?: boolean }) {
  const out = STATIONS.filter((x) => !o.m.seats[sk(o.room.id, x.id)]);
  if (!out.length) return null;
  const open = (e: MouseEvent) => openContextMenu(e, out.map((x) => ({ label: x.name, side: x.here ? t('This computer') : undefined, onClick: () => o.addSeat(o.room.id, x.id) })));
  return chip ? (
    <button type="button" className="st-btn small ghost" onClick={open}>
      <Plus size={13} /> {t('Station')}
    </button>
  ) : (
    <button type="button" className="st-icon-btn ghost small" aria-label={t('Station')} data-tip={t('Station')} onClick={open}>
      <Plus size={15} />
    </button>
  );
}

/** Les plugins d'un poste : un logo chacun, gris sans accès. */
function AccLogos({ o, st }: { o: Ops; st: string }) {
  const list = o.m.seats[sk(o.room.id, st)] ?? [];
  return (
    <span className="mq-acc">
      {APPS.map((a) => {
        const on = list.includes(a.id);
        return (
          <button key={a.id} type="button" className={`mq-acc-b${changedAcc(o, st, a.id) ? ' mq-ch' : ''}`} aria-pressed={on} data-tip={a.name} aria-label={a.name} onClick={() => o.setAccess(o.room.id, st, a.id, !on)}>
            <Logo id={a.id} off={!on} />
          </button>
        );
      })}
    </span>
  );
}

const SeatX = ({ o, st }: { o: Ops; st: string }) => (
  <button type="button" className="st-icon-btn ghost small mq-x" aria-label="Retirer" data-tip="Retirer" onClick={() => o.dropSeat(o.room.id, st)}>
    <X size={13} />
  </button>
);

const Count = ({ n, of }: { n: number; of: number }) => (
  <span className="mq-cnt">
    <b>{n}</b>/{of}
  </span>
);

const CAT_ICON: Record<Cat, typeof Play> = { play: Play, rec: Circle, gfx: Layers, str: Radio };

// ---------- 1. Cartes ----------
function Cards(o: Ops) {
  const seats = seatsOf(o);
  return (
    <div className="mq-cards">
      {PLUGS.map((p) => {
        const list = itemsOf(p.id);
        return (
          <section key={p.id} className="st-card mq-pc">
            <header className="mq-pc-h">
              <Logo id={p.id} size={28} cls="big" off={!p.on} />
              <h2>{p.name}</h2>
              {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
              <div className="st-spacer" />
              <Count n={inRoom(o, p.id)} of={list.length} />
            </header>
            <div className="mq-pc-b">
              {list.map((i) => {
                const { on, taken } = stateOf(o, i);
                return (
                  <button key={i.key} type="button" className={`mq-tog${on ? ' on' : ''}${changedItem(o, i.key) ? ' mq-ch' : ''}`} disabled={!!taken} aria-pressed={on} onClick={() => toggle(o, i)}>
                    {on && <Check size={13} />}
                    {i.name}
                    <Tag i={i} />
                    {taken && <span className="mq-tog-r">{taken}</span>}
                  </button>
                );
              })}
            </div>
          </section>
        );
      })}
      <section className="st-card mq-pc mq-wide-card">
        <header className="mq-pc-h">
          <span className="mq-pc-ic">
            <MonitorPlay size={17} />
          </span>
          <h2>{t('Stations')}</h2>
          <div className="st-spacer" />
          <SeatAdd o={o} />
        </header>
        <div className="mq-seats">
          {seats.map((x) => (
            <div key={x.id} className={`mq-seat${newSeat(o, x.id) ? ' mq-new' : ''}`}>
              <SeatName st={x.id} />
              <AccLogos o={o} st={x.id} />
              <SeatX o={o} st={x.id} />
            </div>
          ))}
          {!seats.length && <div className="mq-none">—</div>}
        </div>
      </section>
    </div>
  );
}

// ---------- 2. Bandes ----------
function Bands(o: Ops) {
  const seats = seatsOf(o);
  return (
    <>
      {PLUGS.map((p) => {
        const list = itemsOf(p.id);
        return (
          <section key={p.id} className="st-card mq-band">
            <div className="mq-band-h">
              <Logo id={p.id} size={34} cls="big" off={!p.on} />
              <div className="mq-band-t">
                <b>
                  {p.name}
                  {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
                </b>
                <Count n={inRoom(o, p.id)} of={list.length} />
              </div>
            </div>
            <div className="mq-tiles">
              {list.map((i) => {
                const { on, taken } = stateOf(o, i);
                const Icon = CAT_ICON[i.cat];
                return (
                  <button key={i.key} type="button" className={`mq-ct${on ? ' on' : ''}${changedItem(o, i.key) ? ' mq-ch' : ''}`} disabled={!!taken} aria-pressed={on} onClick={() => toggle(o, i)}>
                    <span className="mq-ct-prev">
                      <Icon size={16} />
                      {on && (
                        <span className="mq-ct-ok">
                          <Check size={11} />
                        </span>
                      )}
                    </span>
                    <span className="mq-ct-n mq-ell">{i.name}</span>
                    <span className="mq-ct-t">{taken ? <span className="mq-tog-r">{taken}</span> : <Tag i={i} />}</span>
                  </button>
                );
              })}
            </div>
          </section>
        );
      })}
      <section className="st-card">
        <table className="core-rg-table mq-tbl">
          <thead>
            <tr>
              <th>{t('Station')}</th>
              {APPS.map((a) => (
                <th key={a.id} className="mq-lc" data-tip={a.name}>
                  <Logo id={a.id} off={!a.on} />
                </th>
              ))}
              <th className="r" />
            </tr>
          </thead>
          <tbody>
            {seats.map((x) => {
              const list = o.m.seats[sk(o.room.id, x.id)] ?? [];
              return (
                <tr key={x.id} className={newSeat(o, x.id) ? 'mq-new' : undefined}>
                  <td>
                    <SeatName st={x.id} />
                  </td>
                  {APPS.map((a) => {
                    const on = list.includes(a.id);
                    return (
                      <td key={a.id} className="mq-lc">
                        <button type="button" className={`mq-dotb${on ? ' on' : ''}${changedAcc(o, x.id, a.id) ? ' mq-ch' : ''}`} aria-pressed={on} aria-label={`${x.name} · ${a.name}`} onClick={() => o.setAccess(o.room.id, x.id, a.id, !on)} />
                      </td>
                    );
                  })}
                  <td className="r">
                    <SeatX o={o} st={x.id} />
                  </td>
                </tr>
              );
            })}
            {!seats.length && (
              <tr>
                <td colSpan={APPS.length + 2} className="core-rg-none">
                  —
                </td>
              </tr>
            )}
          </tbody>
        </table>
        <div className="core-rg-foot">
          <SeatAdd o={o} chip />
        </div>
      </section>
    </>
  );
}

// ---------- 3. Liste et détail ----------
function Split(o: Ops) {
  const [sel, setSel] = useState(PLUGS[0].id);
  const p = appOf(sel);
  const list = itemsOf(sel);
  const seats = seatsOf(o);
  const users = (id: string) => seats.filter((x) => o.m.seats[sk(o.room.id, x.id)]?.includes(id)).length;
  return (
    <div className="mq-split">
      <nav className="st-card mq-sl">
        {APPS.map((a) => {
          const all = itemsOf(a.id);
          return (
            <button key={a.id} type="button" className={`mq-sl-i${a.id === sel ? ' on' : ''}`} onClick={() => setSel(a.id)}>
              <Logo id={a.id} size={24} cls="mid" off={!a.on} />
              <span className="mq-ell">{a.name}</span>
              <span className="mq-sl-n">
                {all.length > 0 && (
                  <span data-tip="Canaux">
                    <Tv size={12} /> {inRoom(o, a.id)}
                  </span>
                )}
                <span data-tip={t('Stations')}>
                  <MonitorPlay size={12} /> {users(a.id)}
                </span>
              </span>
            </button>
          );
        })}
      </nav>
      <section className="st-card mq-sd">
        <header className="mq-pc-h">
          <Logo id={sel} size={34} cls="big" off={!p.on} />
          <h2>{p.name}</h2>
          {!p.on && <span className="core-room-dot" data-tip="Arrêté" />}
        </header>
        {list.length > 0 && (
          <>
            <div className="mq-sd-h">
              Canaux <Count n={inRoom(o, sel)} of={list.length} />
            </div>
            {list.map((i) => {
              const { on, taken } = stateOf(o, i);
              return (
                <div key={i.key} className={`mq-sd-l${taken ? ' taken' : ''}`}>
                  <Mk on={changedItem(o, i.key)} />
                  <span className="mq-ell">{i.name}</span>
                  <Tag i={i} />
                  <div className="st-spacer" />
                  {taken && <span className="mq-tog-r">{taken}</span>}
                  <Switch checked={on} disabled={!!taken} onChange={() => toggle(o, i)} />
                </div>
              );
            })}
          </>
        )}
        <div className="mq-sd-h">
          {t('Stations')} <Count n={users(sel)} of={seats.length} />
          <div className="st-spacer" />
          <SeatAdd o={o} />
        </div>
        {seats.map((x) => (
          <div key={x.id} className="mq-sd-l">
            <Mk on={changedAcc(o, x.id, sel) || newSeat(o, x.id)} />
            <SeatName st={x.id} />
            <div className="st-spacer" />
            <Switch checked={!!o.m.seats[sk(o.room.id, x.id)]?.includes(sel)} onChange={(v) => o.setAccess(o.room.id, x.id, sel, v)} />
          </div>
        ))}
        {!seats.length && <div className="mq-none mq-sd-l">—</div>}
      </section>
    </div>
  );
}

// ---------- Les fenêtres ----------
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
type View = 'cards' | 'bands' | 'split';
const VIEWS: { value: View; icon: ReactNode; label: string }[] = [
  { value: 'cards', icon: <LayoutGrid size={14} />, label: 'Cartes' },
  { value: 'bands', icon: <Rows3 size={14} />, label: 'Bandes' },
  { value: 'split', icon: <LayoutPanelLeft size={14} />, label: 'Liste' },
];

function App() {
  const [view, setView] = useState<View>(() => VIEWS.find((v) => `#${v.value}` === location.hash)?.value ?? 'cards');
  const [saved, setSaved] = useState<Model>(SAVED);
  const [m, setM] = useState<Model>(SAVED);
  const [sel, setSel] = useState('a');
  const [draft, setDraft] = useState<string | null>(null);
  const cancelRename = useRef(false);
  const [creating, setCreating] = useState(false);
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const lines = linesOf(saved, m);
  const n = lines.length;
  const cur = m.rooms.find((r) => r.id === sel) ?? m.rooms[0] ?? null;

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
      const was = x.seats[k] ?? [];
      const next = ALL.filter((a) => (a === app ? on : was.includes(a)));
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
  const rename = () => {
    if (cancelRename.current) {
      cancelRename.current = false;
      return;
    }
    if (draft === null || !cur) return;
    const name = draft.trim();
    setDraft(null);
    if (name === cur.name) return;
    if (!name || m.rooms.some((x) => x.id !== cur.id && x.name === name)) return toast('Chaque régie a son propre nom', 'error');
    setM((x) => ({ ...x, rooms: x.rooms.map((y) => (y.id === cur.id ? { ...y, name } : y)) }));
  };
  const remove = async () => {
    if (!cur) return;
    if (!(await confirmDialog({ title: `Supprimer ${cur.name} ?`, confirm: 'Supprimer', danger: true }))) return;
    const at = m.rooms.indexOf(cur);
    setSel(m.rooms.filter((r) => r !== cur)[Math.max(0, at - 1)]?.id ?? '');
    setM((x) => ({
      rooms: x.rooms.filter((y) => y.id !== cur.id),
      owner: Object.fromEntries(Object.entries(x.owner).map(([k, v]) => [k, v === cur.id ? null : v])),
      seats: Object.fromEntries(Object.entries(x.seats).filter(([k]) => !k.startsWith(`${cur.id}|`))),
    }));
  };
  const create = (name: string, items: string[], seats: string[]) => {
    const id = `n${Date.now()}`;
    setM((x) => ({
      rooms: [...x.rooms, { id, name }],
      owner: { ...x.owner, ...Object.fromEntries(items.map((k) => [k, id])) },
      seats: { ...x.seats, ...Object.fromEntries(seats.map((st) => [sk(id, st), ALL])) },
    }));
    setSel(id);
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
  /** Ce qui a changé dans une régie (son onglet porte un point). */
  const dirtyRoom = (r: Room) => {
    const was = saved.rooms.find((x) => x.id === r.id);
    if (!was || was.name !== r.name) return true;
    if (ITEMS.some((i) => ownerOf(saved, i.key) !== ownerOf(m, i.key) && (ownerOf(saved, i.key) === r.id || ownerOf(m, i.key) === r.id))) return true;
    return STATIONS.some((x) => JSON.stringify(saved.seats[sk(r.id, x.id)] ?? null) !== JSON.stringify(m.seats[sk(r.id, x.id)] ?? null));
  };

  const ops: Ops | null = cur && { room: cur, m, s: saved, setOwner, setAccess, addSeat, dropSeat };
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
          <div className="core-apphead">
            <span className="core-app-icon big page">
              <Clapperboard size={26} />
            </span>
            <div>
              <h1>{t('Control rooms')}</h1>
            </div>
            <div className="st-spacer" />
            {cur && (
              <div className="core-rg-act">
                <input
                  className="core-rg-rename"
                  aria-label={t('Name')}
                  value={draft ?? cur.name}
                  onChange={(e) => setDraft(e.target.value)}
                  onBlur={rename}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') e.currentTarget.blur();
                    if (e.key === 'Escape') {
                      cancelRename.current = true;
                      setDraft(null);
                      e.currentTarget.blur();
                    }
                  }}
                />
                <button type="button" className="st-icon-btn" title="Supprimer" aria-label="Supprimer" onClick={() => void remove()}>
                  <Trash2 size={15} />
                </button>
              </div>
            )}
          </div>
          <div className="core-ptabs" role="tablist" aria-label={t('Control rooms')}>
            {m.rooms.map((r) => (
              <button key={r.id} type="button" role="tab" aria-selected={r === cur} className={r === cur ? 'on' : ''} onClick={() => setSel(r.id)}>
                {(r === cur && draft !== null ? draft : r.name) || '—'}
                {dirtyRoom(r) && <span className="st-dot mq" />}
              </button>
            ))}
            <button type="button" className="core-rg-add" title={t('New control room')} aria-label={t('New control room')} onClick={() => setCreating(true)}>
              <Plus size={15} />
            </button>
            <span className="core-ptabs-fill" />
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
          </div>
          {!ops ? <div className="mq-none big">—</div> : view === 'cards' ? <Cards {...ops} /> : view === 'bands' ? <Bands {...ops} /> : <Split key={ops.room.id} {...ops} />}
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
