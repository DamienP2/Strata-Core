// Production › Régies : une régie par onglet (renommer et supprimer dans l'en-tête, « + » pour en
// créer). Dans une régie, une bande par plugin : son logo et le nombre de ses canaux dans la régie,
// ses canaux en vignettes (cochée : dans cette régie ; prise par une autre : grisée, avec son nom) ;
// dessous, les postes de la régie, une colonne par plugin (un accès chacun). Retirer le dernier
// accès d'un poste ne le sort pas de la régie. Les sorties n'y sont pas : chacune suit le canal du
// plugin qui l'a prise (un player amène sa sortie).
//
// Rien n'est écrit tout de suite : chaque changement attend l'« Enregistrer » du Core (le réglage
// `rooms`, changes/kinds.ts ; lecture et écriture : rooms.ts). Seuls les postes déclarés, renommés
// ou supprimés le sont aussitôt (le serveur donne leur id). Les changements faits ailleurs arrivent
// par les révisions (`rooms`, `apps`, `servers`, `mos`).
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, Circle, Clapperboard, Laptop, Layers, Play, Plus, Radio, Trash2, X } from 'lucide-react';
import { ChangeTag, Empty, Modal, Was, confirmDialog, openContextMenu, promptDialog, t, toast, type MenuEntry, Table, Button, IconButton } from '@strata/ui';
import { useRevs } from '../resource';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { usePending } from '../changes/store';
import { PageHero } from './PageHero';
import { accessOf, docOf, itemLabel, readAll, sourcesOf, tagOf, type Cat, type Item, type RoomDoc, type RoomsDoc, type Snap, type Station } from './rooms';

/** Le logo d'un plugin (gris : arrêté). */
function Logo({ icon, size = 18, off, big }: { icon?: string; size?: number; off?: boolean; big?: boolean }) {
  const Icon = appIcon(icon ?? '');
  return (
    <span className={`core-room-logo${big ? ' big' : ''}${off ? ' off' : ''}`}>
      <Icon size={size} />
    </span>
  );
}

const CAT_ICON: Record<Cat, typeof Play> = { play: Play, rec: Circle, gfx: Layers, str: Radio, out: Play };

/** La régie en cours de création. */
interface Draft {
  name: string;
  items: string[];
  seats: string[];
}

/** La régie qui a ce canal. */
const ownerOf = (d: RoomsDoc | null, k: string) => d?.rooms.find((r) => r.items.some((i) => i.id === k)) ?? null;
const seatOf = (r: RoomDoc | undefined, id: string) => r?.stations.find((x) => x.id === id);

export function RoomsPage() {
  const [snap, setSnap] = useState<Snap | null>(null);
  const [sel, setSel] = useState<string | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [creating, setCreating] = useState<Draft | null>(null);
  const cancelRename = useRef(false);
  const lastName = useRef<string | null>(null);
  const alive = useRef(true);
  useEffect(
    () => () => {
      alive.current = false;
    },
    [],
  );

  const load = useCallback(async () => {
    try {
      const s = await readAll();
      if (alive.current) setSnap(s);
    } catch (err) {
      if (alive.current) toast(friendly(err), 'error');
    }
  }, []);
  // Au chargement, et dès que les postes, les serveurs, les réglages des plugins ou MOS changent.
  const revs = useRevs(['rooms', 'servers', 'apps', 'mos']);
  useEffect(() => {
    void load();
  }, [revs, load]);

  const base = useMemo(() => (snap ? docOf(snap) : null), [snap]);
  const server = base?.doc ?? null;
  const p = usePending<RoomsDoc>('rooms', '', server);
  const view = p.view;
  if (!snap || !base || !view) return <PageHero icon={<Clapperboard size={26} />} title={t('Control rooms')} />;

  const g = base.ctx.g;
  const sources = sourcesOf(snap);
  const many = sources.length > 1;
  const serverName = (id: string) => sources.find((x) => x.server === id)?.name ?? id;
  const list = view.rooms;
  const cur = list.find((r) => r.id === sel) ?? list.find((r) => r.name === lastName.current) ?? list[0] ?? null;
  lastName.current = cur?.name ?? null;
  // Les plugins : leur nom, leur logo, s'ils tournent (d'où qu'ils viennent).
  const metaOf = (id: string) => {
    const local = snap.apps.find((x) => x.id === id);
    const a = local ?? sources.flatMap((x) => x.mos).find((x) => x.id === id) ?? snap.cluster.servers.flatMap((x) => x.apps ?? []).find((x) => x.id === id);
    const off = !!local && (local.active === false || (local.run ? (local.run.managed ? local.run.state !== 'running' : !local.run.answers) : false));
    return { name: a ? plainName(a.name) : id, icon: a?.icon, off };
  };
  /** L'étiquette du groupe d'un canal, quand ce n'est pas son plugin. */
  const tagIn = (i: Item) => (i.group && plainName(i.group) !== metaOf(i.plugin).name ? tagOf(i.group) : undefined);
  const access = accessOf(snap);
  const stationOf = (id: string) => snap.stations.find((x) => x.id === id);
  const named = (k: string) => ({ id: k, name: g.items.has(k) ? itemLabel(snap, g.items.get(k)!) : k });

  // Ce qui a changé (une marque discrète).
  const changedItem = (k: string) => ownerOf(server, k)?.id !== ownerOf(view, k)?.id;
  const serverRoom = (id: string) => server?.rooms.find((r) => r.id === id);
  const changedAcc = (room: string, st: string, app: string) => {
    const a = seatOf(serverRoom(room), st);
    const b = seatOf(list.find((r) => r.id === room), st);
    return !!a && !!b && a.apps.some((x) => x.id === app) !== b.apps.some((x) => x.id === app);
  };
  const newSeat = (room: string, st: string) => !seatOf(serverRoom(room), st);
  /** Le nombre de changements d'une régie (son onglet) : nom, canaux, postes et leurs accès. */
  const roomChanges = (r: RoomDoc) => {
    const was = serverRoom(r.id);
    if (!was) return 1;
    let n = was.name !== r.name ? 1 : 0;
    n += [...g.items.keys()].filter((k) => changedItem(k) && (ownerOf(server, k)?.id === r.id || ownerOf(view, k)?.id === r.id)).length;
    const apps = (x?: { apps: { id: string }[] }) => new Set((x?.apps ?? []).map((a) => a.id));
    for (const id of new Set([...was.stations, ...r.stations].map((x) => x.id))) {
      const a = was.stations.find((x) => x.id === id);
      const b = r.stations.find((x) => x.id === id);
      if (!a || !b) n++;
      else {
        const [x, y] = [apps(a), apps(b)];
        n += [...new Set([...x, ...y])].filter((k) => x.has(k) !== y.has(k)).length;
      }
    }
    return n;
  };

  /** Change la régie `id` (en attente). */
  const editRoom = (id: string, fn: (r: RoomDoc, d: RoomsDoc) => void) =>
    p.edit((d) => {
      const r = d.rooms.find((x) => x.id === id);
      if (r) fn(r, d);
    });

  // Un canal : dans la régie, avec ce qu'il amène (la sortie d'un player, si aucune autre régie ne
  // l'a) ; retiré, il la remporte.
  const setItem = (room: string, k: string, on: boolean) =>
    editRoom(room, (r, d) => {
      const linked = g.items.get(k)?.with ?? [];
      if (!on) {
        r.items = r.items.filter((x) => x.id !== k && !linked.includes(x.id));
        return;
      }
      const o = ownerOf(d, k);
      if (o && o.id !== r.id) return;
      for (const x of [k, ...linked.filter((x) => !ownerOf(d, x))]) if (!r.items.some((y) => y.id === x)) r.items.push(named(x));
    });

  const nextName = () => {
    let n = 0;
    let name = '';
    do name = `${t('Control room')} ${String.fromCharCode(65 + n++)}`;
    while (list.some((r) => r.name === name));
    return name;
  };
  const uniqueName = (name: string, except?: RoomDoc) => !!name && !list.some((r) => r !== except && r.name === name);

  const rename = () => {
    if (cancelRename.current) {
      cancelRename.current = false;
      return;
    }
    if (draft === null || !cur) return;
    const name = draft.trim();
    setDraft(null);
    if (name === cur.name) return;
    if (!uniqueName(name, cur)) {
      toast(t('Each control room needs its own name'), 'error');
      return;
    }
    editRoom(cur.id, (r) => void (r.name = name));
  };
  const remove = async () => {
    if (!cur) return;
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: cur.name }), confirm: t('Delete'), danger: true }))) return;
    const at = list.indexOf(cur);
    setSel(list.filter((r) => r !== cur)[Math.max(0, at - 1)]?.id ?? null);
    const id = cur.id;
    p.edit((d) => void (d.rooms = d.rooms.filter((r) => r.id !== id)));
  };

  // Les canaux montrés : ceux que les plugins proposent (et ceux de la régie), par plugin ; les
  // sorties suivent leur canal.
  const shown = [...g.items.values()].filter((i) => i.cat !== 'out' && (i.known || !!cur?.items.some((x) => x.id === i.key)));
  const plugins = [...new Set(shown.map((i) => i.plugin))].sort((a, b) => metaOf(a).name.localeCompare(metaOf(b).name));
  const itemsOf = (plugin: string) => shown.filter((i) => i.plugin === plugin);

  const create = () => {
    if (!creating) return;
    const name = creating.name.trim();
    if (!uniqueName(name)) {
      toast(t('Each control room needs its own name'), 'error');
      return;
    }
    const id = `new-${Date.now().toString(36)}`;
    const all = access.map((a) => ({ id: a.id, name: plainName(a.name) }));
    p.edit((d) => {
      const items = creating.items.filter((k) => !ownerOf(d, k)).map(named);
      d.rooms.push({ id, name, items, stations: creating.seats.map((x) => ({ id: x, name: stationOf(x)?.name ?? x, apps: all })) });
    });
    setSel(id);
    setCreating(null);
  };
  const pickItem = (k: string) =>
    setCreating((d) => {
      if (!d) return d;
      const linked = g.items.get(k)?.with ?? [];
      if (d.items.includes(k)) return { ...d, items: d.items.filter((x) => x !== k && !linked.includes(x)) };
      return { ...d, items: [...new Set([...d.items, k, ...linked.filter((x) => !ownerOf(view, x))])] };
    });
  const pickSeat = (id: string) => setCreating((d) => d && { ...d, seats: d.seats.includes(id) ? d.seats.filter((x) => x !== id) : [...d.seats, id] });

  // Les postes : mis dans la régie (avec tous les plugins) ou retirés, un accès par plugin.
  const addSeat = (room: string, id: string) =>
    editRoom(room, (r) => {
      if (r.stations.some((x) => x.id === id)) return;
      const was = seatOf(serverRoom(room), id);
      r.stations.push(was ?? { id, name: stationOf(id)?.name ?? id, apps: access.map((a) => ({ id: a.id, name: plainName(a.name) })) });
    });
  const dropSeat = (room: string, id: string) => editRoom(room, (r) => void (r.stations = r.stations.filter((x) => x.id !== id)));
  const flip = (room: string, st: string, app: string, on: boolean) =>
    editRoom(room, (r) => {
      const x = seatOf(r, st);
      if (!x) return;
      const rest = x.apps.filter((a) => a.id !== app);
      // Dans l'ordre des colonnes : revenir comme sur le serveur n'est plus un changement.
      const ids = new Set([...rest.map((a) => a.id), ...(on ? [app] : [])]);
      x.apps = access.filter((a) => ids.has(a.id)).map((a) => ({ id: a.id, name: plainName(a.name) }));
    });
  const declareHere = async (room: string) => {
    const name = await promptDialog({ title: t('Declare this computer'), label: t('Name'), placeholder: t('Station 1'), confirm: t('Declare') });
    if (!name?.trim()) return;
    try {
      const st = await api<Station>('POST', '/api/stations', { name: name.trim(), rooms: [] });
      await load();
      addSeat(room, st.id);
    } catch (err) {
      toast(friendly(err), 'error');
    }
  };
  const pickStation = (e: React.MouseEvent) => {
    if (!cur) return;
    const room = cur.id;
    const entries: MenuEntry[] = snap.stations
      .filter((x) => !cur.stations.some((y) => y.id === x.id))
      .map((x) => ({ label: x.name, side: x.id === snap.here ? t('This computer') : undefined, onClick: () => addSeat(room, x.id) }));
    if (!snap.here) {
      if (entries.length) entries.push('sep');
      entries.push({ label: t('Declare this computer…'), icon: <Plus size={14} />, onClick: () => void declareHere(room) });
    }
    if (!entries.length) return;
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu({ clientX: r.left, clientY: r.bottom + 4 }, entries);
  };
  const stationMenu = (e: React.MouseEvent, x: Station) => {
    e.preventDefault();
    if (!cur) return;
    const room = cur.id;
    openContextMenu(e, [
      { label: t('Remove'), onClick: () => dropSeat(room, x.id) },
      {
        label: t('Rename…'),
        onClick: async () => {
          const name = await promptDialog({ title: t('Rename'), label: t('Name'), value: x.name, confirm: t('Rename') });
          if (!name?.trim()) return;
          await api('PUT', `/api/stations/${x.id}`, { name: name.trim() }).catch((err) => toast(friendly(err), 'error'));
          await load();
        },
      },
      'sep',
      {
        label: t('Delete the station'),
        danger: true,
        onClick: async () => {
          if (!(await confirmDialog({ title: t('Delete {name}?', { name: x.name }), confirm: t('Delete'), danger: true }))) return;
          await api('DELETE', `/api/stations/${x.id}`).catch((err) => toast(friendly(err), 'error'));
          await load();
        },
      },
    ]);
  };

  const head = (
    <div className="st-head">
      <div className="st-head-t">
        <h1>{t('Control rooms')}</h1>
      </div>
      {list.length > 0 && (
        <div className="st-ltabs top" role="tablist" aria-label={t('Control rooms')}>
          {list.map((r) => (
            <button key={r.id} type="button" role="tab" aria-selected={r === cur} className={r === cur ? 'on' : ''} onClick={() => setSel(r.id)}>
              {(r === cur && draft !== null ? draft : r.name) || '—'}
              {!!roomChanges(r) && <span className="st-pending">{roomChanges(r)}</span>}
            </button>
          ))}
        </div>
      )}
      <div className="st-head-fill" />
      <div className="st-head-acts">
        {cur && (
          <div className="core-rg-act">
            <input
              className={`core-rg-rename${serverRoom(cur.id) && serverRoom(cur.id)!.name !== cur.name ? ' core-dirty' : ''}`}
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
            {serverRoom(cur.id) && serverRoom(cur.id)!.name !== cur.name && (
              <Was
                old={serverRoom(cur.id)!.name}
                revert={() => {
                  const was = serverRoom(cur.id)!.name;
                  setDraft(null);
                  editRoom(cur.id, (r) => void (r.name = was));
                }}
              />
            )}
            <IconButton tip={t('Delete')} icon={<Trash2 size={14} />} className="danger" onClick={() => void remove()} />
          </div>
        )}
        <Button variant="primary" className="wide" icon={<Plus size={14} />} onClick={() => setCreating({ name: nextName(), items: [], seats: [] })}>
          {t('New control room')}
        </Button>
        <span className="narrow">
          <IconButton tip={t('New control room')} primary size="md" icon={<Plus size={16} />} onClick={() => setCreating({ name: nextName(), items: [], seats: [] })} />
        </span>
      </div>
    </div>
  );

  const modal = creating && (
    <Modal
      title={t('New control room')}
      icon={<Clapperboard size={16} />}
      onClose={() => setCreating(null)}
      onSubmit={create}
      footer={
        <>
          <button type="button" className="st-btn" onClick={() => setCreating(null)}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary">
            {t('Create')}
          </button>
        </>
      }
    >
      <div className="core-rg-form">
        <span>{t('Name')}</span>
        <input value={creating.name} onChange={(e) => setCreating({ ...creating, name: e.target.value })} />
        <div className="core-rg-sep" />
        {plugins.map((id) => {
          const free = itemsOf(id).filter((i) => i.known && !ownerOf(view, i.key));
          if (!free.length) return null;
          const meta = metaOf(id);
          return [
            <span key={`${id}-l`} className="core-rg-form-p">
              <Logo icon={meta.icon} size={16} />
              {meta.name}
            </span>,
            <div key={id} className="core-rg-picks">
              {free.map((i) => {
                const on = creating.items.includes(i.key);
                return (
                  <button key={i.key} type="button" className={`core-rg-pick${on ? ' on' : ''}`} aria-pressed={on} onClick={() => pickItem(i.key)}>
                    {on && <Check size={13} />}
                    {i.name}
                    {tagIn(i) && <span className="core-rg-tag">{tagIn(i)}</span>}
                    {many && i.server && <span className="core-rg-tag">{serverName(i.server)}</span>}
                  </button>
                );
              })}
            </div>,
          ];
        })}
        <div className="core-rg-sep" />
        <span>{t('Stations')}</span>
        <div className="core-rg-picks">
          {snap.stations.length ? (
            snap.stations.map((x) => {
              const on = creating.seats.includes(x.id);
              return (
                <button key={x.id} type="button" className={`core-rg-pick${on ? ' on' : ''}`} aria-pressed={on} onClick={() => pickSeat(x.id)}>
                  {on && <Check size={13} />}
                  {x.name}
                </button>
              );
            })
          ) : (
            <span className="core-rg-other">—</span>
          )}
        </div>
      </div>
    </Modal>
  );

  if (!cur)
    return (
      <>
        {head}
        <Empty icon={Clapperboard} text={t('No control room')} />
        {modal}
      </>
    );

  const room = cur.id;
  const bands = plugins.map((id) => {
    const meta = metaOf(id);
    const items = itemsOf(id);
    const n = items.filter((i) => ownerOf(view, i.key)?.id === room).length;
    return (
      <section key={id} className="st-card core-rg-band">
        <div className="core-rg-band-h">
          <Logo icon={meta.icon} size={34} big off={meta.off} />
          <div className="core-rg-band-t">
            <b>{meta.name}</b>
            {items.some((i) => changedItem(i.key)) && <ChangeTag kind="changed" />}
            <span className="core-rg-cnt">
              <b>{n}</b>/{items.length}
            </span>
          </div>
        </div>
        <div className="core-rg-tiles">
          {items.map((i) => {
            const o = ownerOf(view, i.key);
            const on = o?.id === room;
            const taken = o && !on ? o.name : null;
            const Icon = CAT_ICON[i.cat];
            return (
              <button
                key={i.key}
                type="button"
                className={`core-rg-tile${on ? ' on' : ''}${changedItem(i.key) ? ' core-rg-ch' : ''}`}
                disabled={!!taken}
                aria-pressed={on}
                title={taken ?? undefined}
                onClick={() => setItem(room, i.key, !on)}
              >
                <span className="core-rg-tile-pic">
                  <Icon size={16} />
                  {on && (
                    <span className="core-rg-tile-ok">
                      <Check size={11} />
                    </span>
                  )}
                </span>
                <span className="core-rg-tile-n">{i.name}</span>
                <span className="core-rg-tile-t">
                  {taken ? (
                    <span className="core-rg-other">{taken}</span>
                  ) : (
                    <>
                      {tagIn(i) && <span className="core-rg-tag">{tagIn(i)}</span>}
                      {many && i.server && <span className="core-rg-tag">{serverName(i.server)}</span>}
                    </>
                  )}
                </span>
              </button>
            );
          })}
        </div>
      </section>
    );
  });

  const seats = cur.stations.filter((x) => stationOf(x.id));
  const stations = (
    <section className="st-card">
      <div className="core-rg-scroll">
        <Table className="core-rg-table core-rg-seats">
          <thead>
            <tr>
              <th>{t('Station')}</th>
              {access.map((a) => (
                <th key={a.id} className="lc" data-tip={plainName(a.name)} aria-label={plainName(a.name)}>
                  <Logo icon={a.icon} off={metaOf(a.id).off} />
                </th>
              ))}
              <th className="r" />
            </tr>
          </thead>
          <tbody>
            {seats.map((seat) => {
              const x = stationOf(seat.id)!;
              const live = x.lastSeen != null && Date.now() - x.lastSeen < 120000;
              return (
                <tr key={seat.id} onContextMenu={(e) => stationMenu(e, x)}>
                  <td>
                    <span className="core-rg-name">
                      <span className={`core-room-dot${live ? ' on' : ''}`} />
                      {x.name}
                      {newSeat(room, seat.id) && <ChangeTag kind="new" />}
                      {x.id === snap.here && (
                        <span className="core-rg-here" data-tip={t('This computer')} aria-label={t('This computer')}>
                          <Laptop size={13} />
                        </span>
                      )}
                    </span>
                  </td>
                  {access.map((a) => {
                    const on = seat.apps.some((y) => y.id === a.id);
                    return (
                      <td key={a.id} className="lc">
                        <button
                          type="button"
                          className={`core-rg-acc${on ? ' on' : ''}${changedAcc(room, seat.id, a.id) ? ' core-rg-ch' : ''}`}
                          aria-pressed={on}
                          aria-label={`${x.name} · ${plainName(a.name)}`}
                          onClick={() => flip(room, seat.id, a.id, !on)}
                        />
                      </td>
                    );
                  })}
                  <td className="r">
                    <button type="button" className="st-icon-btn ghost small core-rg-x" title={t('Remove')} aria-label={t('Remove')} onClick={() => dropSeat(room, seat.id)}>
                      <X size={13} />
                    </button>
                  </td>
                </tr>
              );
            })}
            {!seats.length && (
              <tr>
                <td colSpan={access.length + 2} className="core-rg-none">
                  —
                </td>
              </tr>
            )}
          </tbody>
        </Table>
      </div>
      <div className="core-rg-foot">
        <button type="button" className="st-btn small ghost" onClick={pickStation}>
          <Plus size={13} /> {t('Station')}
        </button>
      </div>
    </section>
  );

  return (
    <>
      {head}
      {bands}
      {stations}
      {modal}
    </>
  );
}
