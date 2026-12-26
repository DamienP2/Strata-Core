// Exploitation › Postes : les ordinateurs d'où l'on travaille, rangés par régie, et ce que chacun peut
// ouvrir et commander. Liens : le poste choisi à gauche ; à droite ses plugins et, comme dans le
// Routage, les sources et les destinations reliées à chacun : le lien se clique. Matrice : tous les postes, une
// colonne par plugin et par flux. La page ne change jamais le Routage.
//
// Rien n'est écrit tout de suite : chaque changement attend l'« Enregistrer » du Core (le réglage
// `stations`, changes/kinds.ts). Seul un poste déclaré l'est aussitôt (le navigateur reçoit son cookie).
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Clapperboard, Copy, Ellipsis, Laptop, Pencil, Plus, Trash2, Unlink } from 'lucide-react';
import { Button, confirmDialog, Field, IconButton, Dropdown, Modal, openContextMenu, promptDialog, t, toast, type MenuEntry } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { appIcon } from '../../icons';
import { useResource } from '../../resource';
import { useRememberedTab } from '../../remember';
import { usePending } from '../../changes/store';
import { PageHero } from '../PageHero';
import type { Graph } from '../routing/model';
import '../routing/routing.css';
import './stations.css';
import { appsOf, snapDoc } from './data';
import { ALL, allFlows, allPorts, freeRoom, roomId, setApp, setFlow, setLevel, shown, type AppLite, type Flow, type Flows, type Level, type Port, type Ports, type StationDoc, type StationsDoc, type StationsState } from './model';
import { AccessLegend, LinksView } from './Links';
import { MatrixView } from './Matrix';

/** Le logo d'un plugin (gris : arrêté). */
export function Logo({ app, size = 16 }: { app?: AppLite; size?: number }) {
  const Icon = appIcon(app?.icon ?? '');
  return (
    <span className={`rf-logo${app?.active === false ? ' off' : ''}`} style={{ width: size, height: size }}>
      <Icon size={size} />
    </span>
  );
}

/** Ce que les deux vues montrent et font. */
export interface V {
  doc: StationsDoc;
  /** Les plugins activés. */
  apps: AppLite[];
  /** Tous les plugins installés. */
  all: AppLite[];
  flows: Flows;
  ports: Ports;
  here: string | null;
  live: (id: string) => boolean;
  giveApp: (st: string, app: AppLite, on: boolean) => void;
  giveFlow: (st: string, app: AppLite, f: Flow, on: boolean) => void;
  giveLevel: (st: string, app: AppLite, p: Port, l: Level) => void;
  move: (st: string, room: string) => void;
  stationMenu: (e: MenuAt, id: string) => void;
  roomMenu: (e: MenuAt, id: string) => void;
}
type MenuAt = Parameters<typeof openContextMenu>[0];

/** Les postes par régie, puis ceux qui n'en ont pas (et les autres ordinateurs). */
export const byRoom = (d: StationsDoc) => [...d.rooms, { id: '', name: t('No room') }].map((r) => ({ room: r, stations: d.stations.filter((s) => s.room === r.id) })).filter((x) => x.room.id || x.stations.length);

export const Live = ({ v, id }: { v: V; id: string }) => (id === ALL ? null : <span className={`st-dot${v.live(id) ? ' ok' : ''}`} data-tip={v.live(id) ? t('Online') : t('Offline')} />);
export const Here = ({ v, id }: { v: V; id: string }) =>
  v.here === id ? (
    <span className="rf-here" data-tip={t('This computer')} aria-label={t('This computer')}>
      <Laptop size={13} />
    </span>
  ) : null;
export const More = ({ onClick }: { onClick: (e: React.MouseEvent) => void }) => <IconButton tip={t('More')} ghost className="rt-more" icon={<Ellipsis size={14} />} onClick={onClick} />;

export function StationsPage() {
  const st = useResource<StationsState>('/api/stations', ['rooms', 'apps'], { ms: 15000 });
  const lib = useResource<{ apps: AppLite[] }>('/api/apps', 'apps');
  const graph = useResource<Graph>('/api/flows/graph', ['outputs', 'sources', 'apps', 'hardware', 'streams', 'patterns'], { ms: 10000 });
  const [mode, setMode] = useRememberedTab<'links' | 'grid'>('postes', 'links', ['links', 'grid']);
  const [sel, setSel] = useState<string | null>(null);
  const [declaring, setDeclaring] = useState(false);

  const apps = useMemo(() => (lib.data ? appsOf(lib.data.apps) : null), [lib.data]);
  const flows = useMemo<Flows>(() => (apps && graph.data ? allFlows(graph.data, apps) : {}), [apps, graph.data]);
  const ports = useMemo<Ports>(() => (apps && graph.data ? allPorts(graph.data, apps, flows) : {}), [apps, graph.data, flows]);
  const server = useMemo(() => (st.data && apps && graph.data ? snapDoc({ state: st.data, apps, graph: graph.data }) : null), [st.data, apps, graph.data]);
  const p = usePending<StationsDoc>('stations', '', server);
  const { edit } = p;
  const doc = p.view;

  // Un poste déclaré dans une régie pas encore enregistrée : il l'attend, comme elle.
  const wait = useRef<{ id: string; room: string } | null>(null);
  useEffect(() => {
    const w = wait.current;
    if (!w || !server?.stations.some((s) => s.id === w.id)) return;
    wait.current = null;
    edit((d) => void d.stations.filter((s) => s.id === w.id).forEach((s) => (s.room = w.room)));
  }, [server, edit]);

  const onStation = useCallback((id: string, fn: (s: StationDoc, d: StationsDoc) => void) => edit((d) => void d.stations.filter((s) => s.id === id).forEach((s) => fn(s, d))), [edit]);

  if (!doc || !apps || !st.data) return <PageHero title={t('Stations')} />;
  const state = st.data;
  const cur = doc.stations.find((s) => s.id === sel) ?? doc.stations.find((s) => s.id === state.here) ?? doc.stations[0];

  const badName = () => toast(t('Each control room needs its own name'), 'error');
  const newRoom = async () => {
    let n = 0;
    let value = '';
    do value = `${t('Control room')} ${String.fromCharCode(65 + n++)}`;
    while (!freeRoom(doc, value));
    const name = (await promptDialog({ title: t('New control room'), label: t('Name'), value, confirm: t('Create') }))?.trim();
    if (!name) return;
    if (!freeRoom(doc, name)) return badName();
    edit((d) => void d.rooms.push({ id: roomId(d, name), name }));
  };

  const roomMenu: V['roomMenu'] = (e, id) => {
    const room = doc.rooms.find((r) => r.id === id);
    if (!room) return;
    openContextMenu(e, [
      {
        label: t('Rename…'),
        icon: <Pencil size={14} />,
        onClick: async () => {
          const name = (await promptDialog({ title: t('Rename'), label: t('Name'), value: room.name, confirm: t('Rename') }))?.trim();
          if (!name) return;
          if (!freeRoom(doc, name, id)) return badName();
          edit((d) => void d.rooms.filter((r) => r.id === id).forEach((r) => (r.name = name)));
        },
      },
      'sep',
      {
        label: t('Delete'),
        icon: <Trash2 size={14} />,
        danger: true,
        onClick: async () => {
          if (!(await confirmDialog({ title: t('Delete {name}?', { name: room.name }), confirm: t('Delete'), danger: true }))) return;
          edit((d) => {
            d.rooms = d.rooms.filter((r) => r.id !== id);
            for (const s of d.stations) if (s.room === id) s.room = '';
          });
        },
      },
    ]);
  };

  const stationMenu: V['stationMenu'] = (e, id) => {
    const s = doc.stations.find((x) => x.id === id);
    if (!s) return;
    // Le menu suivant s'ouvre à la même place.
    const at = e.type === 'click' && e.currentTarget instanceof HTMLElement ? e.currentTarget.getBoundingClientRect() : null;
    const again = { clientX: at ? at.left : e.clientX, clientY: at ? at.bottom + 4 : e.clientY };
    const then = (items: MenuEntry[]) => () => void setTimeout(() => openContextMenu(again, items));
    const others = doc.stations.filter((x) => x.id !== id && x.id !== ALL);
    const items: MenuEntry[] = [];
    if (others.length) items.push({ label: t('Copy access from…'), icon: <Copy size={14} />, onClick: then(others.map((o) => ({ label: o.name, onClick: () => onStation(id, (x) => void (x.access = structuredClone(o.access))) }))) });
    items.push({ label: t('Remove all access'), icon: <Unlink size={14} />, onClick: () => onStation(id, (x) => void (x.access = [])) });
    if (id !== ALL)
      items.push(
        'sep',
        { label: t('Change room…'), icon: <Clapperboard size={14} />, onClick: then([...doc.rooms, { id: '', name: t('No room') }].filter((r) => r.id !== s.room).map((r) => ({ label: r.name, onClick: () => onStation(id, (x) => void (x.room = r.id)) }))) },
        {
          label: t('Rename…'),
          icon: <Pencil size={14} />,
          onClick: async () => {
            const name = (await promptDialog({ title: t('Rename'), label: t('Name'), value: s.name, confirm: t('Rename') }))?.trim();
            if (name) onStation(id, (x) => void (x.name = name));
          },
        },
        'sep',
        {
          label: t('Delete'),
          icon: <Trash2 size={14} />,
          danger: true,
          onClick: async () => {
            if (await confirmDialog({ title: t('Delete {name}?', { name: s.name }), confirm: t('Delete'), danger: true })) edit((d) => void (d.stations = d.stations.filter((x) => x.id !== id)));
          },
        },
      );
    openContextMenu(e, items);
  };

  const v: V = {
    doc,
    apps: shown(apps),
    all: apps,
    flows,
    ports,
    here: state.here,
    live: (id) => Date.now() - (state.stations.find((s) => s.id === id)?.lastSeen ?? 0) < 120000,
    giveApp: (id, app, on) => onStation(id, (s) => setApp(s, app, flows[app.id], ports[app.id], on)),
    giveFlow: (id, app, f, on) => onStation(id, (s) => setFlow(s, app, flows[app.id], ports[app.id], f, on)),
    giveLevel: (id, app, p, l) => onStation(id, (s) => setLevel(s, app, flows[app.id], ports[app.id], p, l)),
    move: (id, room) => onStation(id, (s) => void (s.room = room)),
    stationMenu,
    roomMenu,
  };
  const known = !!state.here;
  return (
    <>
      <PageHero
        title={t('Stations')}
        tabs={[
          { id: 'links', label: t('Links') },
          { id: 'grid', label: t('Matrix') },
        ]}
        value={mode}
        onTab={(x) => setMode(x as 'links' | 'grid')}
        actions={
          <>
            <Button className="wide" icon={<Plus size={14} />} onClick={() => void newRoom()}>
              {t('New control room')}
            </Button>
            {!known && (
              <Button variant="primary" className="wide" icon={<Plus size={14} />} onClick={() => setDeclaring(true)}>
                {t('Declare this station')}
              </Button>
            )}
          </>
        }
        narrow={
          <>
            <IconButton tip={t('New control room')} size="md" icon={<Clapperboard size={16} />} onClick={() => void newRoom()} />
            {!known && <IconButton tip={t('Declare this station')} primary size="md" icon={<Plus size={16} />} onClick={() => setDeclaring(true)} />}
          </>
        }
      />
      {mode === 'links' ? <LinksView v={v} cur={cur} pick={setSel} /> : <MatrixView v={v} />}
      <div className="rt-foot">
        <AccessLegend />
      </div>
      {declaring && (
        <Declare
          v={v}
          onClose={() => setDeclaring(false)}
          onDone={async (name, room, like) => {
            const saved = state.rooms.includes(room) && doc.rooms.some((r) => r.id === room && r.name === room);
            const from = state.stations.find((x) => x.id === like);
            const made = await api<{ id: string }>('POST', '/api/stations', { name, room: saved ? room : '', access: from?.access ?? {} });
            if (room && !saved) wait.current = { id: made.id, room };
            setSel(made.id);
            await st.reload();
          }}
        />
      )}
    </>
  );
}

function Declare({ v, onClose, onDone }: { v: V; onClose: () => void; onDone: (name: string, room: string, like: string) => Promise<void> }) {
  const [name, setName] = useState('');
  const [room, setRoom] = useState(v.doc.rooms[0]?.id ?? '');
  const [like, setLike] = useState('');
  const [busy, setBusy] = useState(false);
  const go = async () => {
    if (!name.trim() || busy) return;
    setBusy(true);
    try {
      await onDone(name.trim(), room, like);
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('Declare this station')}
      size="s"
      onClose={onClose}
      onSubmit={() => void go()}
      footer={
        <>
          <Button onClick={onClose}>{t('Cancel')}</Button>
          <Button variant="primary" type="submit" disabled={!name.trim() || busy}>
            {t('Declare')}
          </Button>
        </>
      }
    >
      <Field label={t('Name')}>
        <input value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label={t('Control room')}>
        <Dropdown value={room} onChange={setRoom} options={[...v.doc.rooms.map((r) => ({ value: r.id, label: r.name })), { value: '', label: t('No room') }]} />
      </Field>
      <Field label={t('Access')}>
        <Dropdown value={like} onChange={setLike} options={[{ value: '', label: t('None') }, ...v.doc.stations.filter((s) => s.id !== ALL).map((s) => ({ value: s.id, label: t('Same as {name}', { name: s.name }) }))]} />
      </Field>
    </Modal>
  );
}
