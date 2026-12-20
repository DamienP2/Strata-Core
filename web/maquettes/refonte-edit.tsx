// Maquette « refonte » : Régies et Groupes. Le nom et la suppression sont dans un bloc du contenu
// (« Régie », « Groupe »), plus dans l'en-tête. Chaque changement attend l'« Enregistrer » du Core.
import { useState, type MouseEvent } from 'react';
import { Circle, Clapperboard, KeyRound, Laptop, Layers, Play, Plus, Radio, Trash2, UserMinus, UserPlus, Users as UsersIcon, X } from 'lucide-react';
import { Badge, Button, Checkbox, Empty, Field, IconButton, Switch, Table, Tag, confirmDialog, initial, openContextMenu, promptDialog, t, toast, type MenuEntry } from '@strata/ui';
import { appIcon } from '../src/icons';
import { PageHero } from '../src/settings/PageHero';
import { TagInput } from '../src/settings/TagInput';
import { ITEMS, RIGHTS, ROOM_PLUGINS, STATIONS, USERS, appOf, note, usePending, useGroups, useRooms, type Cat, type Group, type Right, type Room } from './refonte-data';

/** Le logo d'un plugin (gris : arrêté). */
function Logo({ id, size = 20 }: { id: string; size?: number }) {
  const a = appOf(id);
  const I = appIcon(a.icon);
  return (
    <span className={`rf-logo${a.on ? '' : ' off'}`} style={{ width: size, height: size }}>
      <I size={size} />
    </span>
  );
}

const CAT_ICON: Record<Cat, typeof Play> = { play: Play, rec: Circle, gfx: Layers, str: Radio };

// ---------- Les changements (en attente) ----------
function editRooms(fn: (rooms: Room[]) => Room[]) {
  const before = useRooms.getState().rooms;
  useRooms.setState({ rooms: fn(structuredClone(before)) });
  note('regies', () => useRooms.setState({ rooms: before }));
}
function editGroups(fn: (groups: Group[]) => Group[]) {
  const before = useGroups.getState().groups;
  useGroups.setState({ groups: fn(structuredClone(before)) });
  note('groupes', () => useGroups.setState({ groups: before }));
}
// Ce qui est enregistré (pour « avant : … »).
let savedRooms = useRooms.getState().rooms;
let savedGroups = useGroups.getState().groups;
usePending.subscribe((s) => {
  if (s.undo.length === 0) {
    savedRooms = useRooms.getState().rooms;
    savedGroups = useGroups.getState().groups;
  }
});

/** Le champ du nom et le bouton Supprimer : le bloc d'en-tête du contenu (Régie, Groupe). */
function NameBlock({ icon, title, name, was, onName, onRevert, onDelete, children }: { icon: React.ReactNode; title: string; name: string; was?: string; onName: (v: string) => void; onRevert: () => void; onDelete: () => void; children?: React.ReactNode }) {
  const [draft, setDraft] = useState<string | null>(null);
  return (
    <section className="st-card rf-block">
      <header>
        {icon}
        <h2>{title}</h2>
      </header>
      <div className="st-card-body rf-block-body">
        <Field label={t('Name')} className="rf-name" changed={was !== undefined && was !== name ? { old: was, revert: onRevert } : undefined}>
          <input
            value={draft ?? name}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={() => {
              if (draft !== null && draft.trim() && draft.trim() !== name) onName(draft.trim());
              setDraft(null);
            }}
            onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
          />
        </Field>
        {children}
        <div className="rf-block-end">
          <Button variant="danger" icon={<Trash2 size={14} />} onClick={onDelete}>
            {t('Delete')}
          </Button>
        </div>
      </div>
    </section>
  );
}

// ---------- Régies ----------
export function RoomsPage() {
  const rooms = useRooms((s) => s.rooms);
  const at = usePending((s) => s.at);
  const [sel, setSel] = useState('a');
  const cur = rooms.find((r) => r.id === sel) ?? rooms[0];
  const ownerOf = (k: string) => rooms.find((r) => r.items.includes(k));
  const create = async () => {
    const name = await promptDialog({ title: t('New control room'), label: t('Name'), value: `${t('Control room')} ${String.fromCharCode(65 + rooms.length)}`, confirm: t('Create') });
    if (!name?.trim()) return;
    const id = `r${Date.now().toString(36)}`;
    editRooms((rs) => [...rs, { id, name: name.trim(), items: [], seats: [] }]);
    setSel(id);
  };
  const changes = (r: Room) => {
    const was = savedRooms.find((x) => x.id === r.id);
    if (!was) return at.regies ? 1 : 0;
    return JSON.stringify(was) === JSON.stringify(r) ? 0 : 1;
  };
  const head = (
    <PageHero
      title={t('Control rooms')}
      tabs={rooms.map((r) => ({ id: r.id, label: r.name, pending: changes(r) || undefined }))}
      value={cur?.id ?? ''}
      onTab={setSel}
      actions={
        <Button variant="primary" className="wide" icon={<Plus size={14} />} onClick={() => void create()}>
          {t('New control room')}
        </Button>
      }
      narrow={<IconButton tip={t('New control room')} primary size="md" icon={<Plus size={16} />} onClick={() => void create()} />}
    />
  );
  if (!cur)
    return (
      <>
        {head}
        <Empty icon={Clapperboard} text={t('No control room')} />
      </>
    );
  const edit = (fn: (r: Room) => void) => editRooms((rs) => rs.map((r) => (r.id === cur.id ? (fn(r), r) : r)));
  const remove = async () => {
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: cur.name }), confirm: t('Delete'), danger: true }))) return;
    const i = rooms.indexOf(cur);
    editRooms((rs) => rs.filter((r) => r.id !== cur.id));
    setSel(rooms.filter((r) => r !== cur)[Math.max(0, i - 1)]?.id ?? '');
  };
  const seated = cur.seats.map((x) => ({ seat: x, st: STATIONS.find((s) => s.id === x.id)! }));
  const addSeat = (e: MouseEvent) => {
    const free = STATIONS.filter((s) => !cur.seats.some((x) => x.id === s.id));
    const entries: MenuEntry[] = free.map((s) => ({ label: s.name, side: s.here ? t('This computer') : undefined, onClick: () => edit((r) => void r.seats.push({ id: s.id, apps: [...ROOM_PLUGINS] })) }));
    if (!entries.length) return;
    const b = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenu({ clientX: b.left, clientY: b.bottom + 4 }, entries);
  };
  const plugins = ROOM_PLUGINS.filter((p) => ITEMS.some((i) => i.plugin === p));
  return (
    <>
      {head}
      <div className="rf-stack">
        <NameBlock
          icon={<Clapperboard size={15} />}
          title={t('Control room')}
          name={cur.name}
          was={savedRooms.find((r) => r.id === cur.id)?.name}
          onName={(v) => edit((r) => void (r.name = v))}
          onRevert={() => edit((r) => void (r.name = savedRooms.find((x) => x.id === cur.id)!.name))}
          onDelete={() => void remove()}
        >
          <div className="rf-facts">
            <span className="st-fig">
              <b>{cur.items.length}</b>
              canaux
            </span>
            <span className="st-fig">
              <b>{cur.seats.length}</b>
              postes
            </span>
          </div>
        </NameBlock>
        <div className="rf-grid2">
          {plugins.map((p) => {
            const items = ITEMS.filter((i) => i.plugin === p);
            const n = items.filter((i) => cur.items.includes(i.key)).length;
            return (
              <section key={p} className="st-card">
                <header>
                  <Logo id={p} />
                  <h2>{appOf(p).name}</h2>
                  <Tag>
                    {n} / {items.length}
                  </Tag>
                </header>
                <div className="st-card-body rf-picks">
                  {items.map((i) => {
                    const o = ownerOf(i.key);
                    const on = o?.id === cur.id;
                    const taken = o && !on ? o.name : null;
                    const I = CAT_ICON[i.cat];
                    return (
                      <Checkbox
                        key={i.key}
                        className={`rf-pick${on ? ' on' : ''}`}
                        checked={on}
                        disabled={!!taken}
                        onChange={(v) => edit((r) => void (r.items = v ? [...r.items, i.key] : r.items.filter((x) => x !== i.key)))}
                        label={
                          <span className="rf-pick-l">
                            <I size={13} />
                            <b>{i.name}</b>
                            {taken ? <small>{taken}</small> : i.tag && <Tag>{i.tag}</Tag>}
                          </span>
                        }
                      />
                    );
                  })}
                </div>
              </section>
            );
          })}
        </div>
        <section className="st-card">
          <header>
            <Laptop size={15} />
            <h2>{t('Stations')}</h2>
            <Button size="sm" variant="ghost" icon={<Plus size={13} />} onClick={addSeat}>
              {t('Station')}
            </Button>
          </header>
          <div className="st-card-body flush">
            <Table className="rf-seats">
              <thead>
                <tr>
                  <th>{t('Station')}</th>
                  {ROOM_PLUGINS.map((p) => (
                    <th key={p} className="lc" data-tip={appOf(p).name} aria-label={appOf(p).name}>
                      <Logo id={p} size={18} />
                    </th>
                  ))}
                  <th className="act" />
                </tr>
              </thead>
              <tbody>
                {seated.map(({ seat, st }) => (
                  <tr key={seat.id}>
                    <td>
                      <span className="rf-seat">
                        <span className={`st-dot${st.online ? ' ok' : ''}`} />
                        {st.name}
                        {st.here && (
                          <span className="rf-here" data-tip={t('This computer')}>
                            <Laptop size={13} />
                          </span>
                        )}
                      </span>
                    </td>
                    {ROOM_PLUGINS.map((p) => {
                      const on = seat.apps.includes(p);
                      return (
                        <td key={p} className="lc">
                          <Checkbox checked={on} onChange={(v) => edit((r) => void (r.seats.find((x) => x.id === seat.id)!.apps = v ? [...seat.apps, p] : seat.apps.filter((x) => x !== p)))} />
                        </td>
                      );
                    })}
                    <td className="act">
                      <IconButton tip={t('Remove')} ghost icon={<X size={13} />} onClick={() => edit((r) => void (r.seats = r.seats.filter((x) => x.id !== seat.id)))} />
                    </td>
                  </tr>
                ))}
                {!seated.length && (
                  <tr>
                    <td colSpan={ROOM_PLUGINS.length + 2} className="st-muted">
                      —
                    </td>
                  </tr>
                )}
              </tbody>
            </Table>
          </div>
        </section>
      </div>
    </>
  );
}

// ---------- Groupes ----------
/** Les rubriques d'un plugin : sans nom (une seule), ou nommées, chacune avec son droit d'accès. */
function rubricsOf(rights: Right[]) {
  const out: { name: string; access?: Right; list: Right[] }[] = [];
  for (const r of rights) {
    const name = r.rubric ?? '';
    let g = out.find((x) => x.name === name);
    if (!g) out.push((g = { name, list: [] }));
    if (r.access && !g.access) g.access = r;
    else g.list.push(r);
  }
  return out;
}

function PluginRights({ g, app, edit }: { g: Group; app: string; edit: (fn: (g: Group) => void) => void }) {
  const rights = RIGHTS[app];
  const on = !!g.access[app];
  const mine = g.rights[app] ?? [];
  const rubrics = rubricsOf(rights);
  const real = rights.filter((r) => !r.access);
  const given = real.filter((r) => mine.includes(r.id)).length;
  const set = (ids: string[]) => edit((x) => void (x.rights[app] = [...new Set(ids)]));
  return (
    <div className={`rf-right${on ? '' : ' off'}`}>
      <div className="rf-right-h">
        <Logo id={app} size={24} />
        <b>{appOf(app).name}</b>
        {on && real.length > 0 && (
          <span className="rf-count">
            {given} / {real.length}
          </span>
        )}
        <span className="st-spacer" />
        {on && real.length > 0 && (
          <div className="st-segmented rf-bulk" role="group" aria-label={appOf(app).name}>
            <button type="button" className={given === real.length && rubrics.every((r) => !r.access || mine.includes(r.access.id)) ? 'on' : ''} onClick={() => set(rights.map((r) => r.id))}>
              {t('All')}
            </button>
            <button type="button" className={given === 0 ? 'on' : ''} onClick={() => set(rights.filter((r) => r.access && mine.includes(r.id)).map((r) => r.id))}>
              {t('None')}
            </button>
          </div>
        )}
        <Switch checked={on} title={t('Access')} onChange={(v) => edit((x) => void (x.access[app] = v))} />
      </div>
      {on && real.length > 0 && rubrics.length === 1 && (
        <div className="rf-rubrics">
          {rubrics[0].list.map((r) => (
            <Checkbox key={r.id} checked={mine.includes(r.id)} label={r.name} onChange={(v) => set(v ? [...mine, r.id] : mine.filter((x) => x !== r.id))} />
          ))}
        </div>
      )}
      {on && real.length > 0 && rubrics.length > 1 && (
        <div className="rf-rubrics">
          {rubrics.map((rb) => {
            const open = !rb.access || mine.includes(rb.access.id);
            return (
              <div key={rb.name || '-'} className={`rf-rubric${open ? '' : ' off'}`}>
                <div className="rf-rubric-h">
                  <span>{rb.name || appOf(app).name}</span>
                  {rb.access && <Switch checked={open} title={t('Access')} onChange={(v) => set(v ? [...mine, rb.access!.id] : mine.filter((x) => x !== rb.access!.id))} />}
                </div>
                {rb.list.map((r) => (
                  <Checkbox key={r.id} checked={mine.includes(r.id)} disabled={!open} label={r.name} onChange={(v) => set(v ? [...mine, r.id] : mine.filter((x) => x !== r.id))} />
                ))}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function GroupDetail({ g, onGone }: { g: Group; onGone: () => void }) {
  const edit = (fn: (x: Group) => void) => editGroups((gs) => gs.map((x) => (x.id === g.id ? (fn(x), x) : x)));
  const was = savedGroups.find((x) => x.id === g.id);
  const members = USERS.filter((u) => g.members.includes(u.id));
  const remove = async () => {
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: g.name }), confirm: t('Delete'), danger: true }))) return;
    editGroups((gs) => gs.filter((x) => x.id !== g.id));
    onGone();
  };
  const addMember = (e: MouseEvent) => {
    const free = USERS.filter((u) => !g.members.includes(u.id) && !u.sso);
    const entries: MenuEntry[] = free.map((u) => ({ label: u.name, side: u.login, onClick: () => edit((x) => void x.members.push(u.id)) }));
    if (!entries.length) return toast(t('Everyone is already in this group.'));
    const b = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenu({ clientX: b.left, clientY: b.bottom + 4 }, entries);
  };
  const apps = Object.keys(RIGHTS);
  const withAccess = apps.filter((a) => g.access[a]).length;
  return (
    <div className="rf-stack">
      <div className="rf-grid2">
        <NameBlock
          icon={<span className="ppl-av sm sq">{initial(g.name)}</span>}
          title={t('Group')}
          name={g.name}
          was={was?.name}
          onName={(v) => edit((x) => void (x.name = v))}
          onRevert={() => edit((x) => void (x.name = was!.name))}
          onDelete={() => void remove()}
        >
          <Field label={t('Directory groups')} group>
            <TagInput value={g.directory} onChange={(v) => edit((x) => void (x.directory = v))} placeholder="/Realisateurs" />
          </Field>
        </NameBlock>
        <section className="st-card">
          <header>
            <UsersIcon size={15} />
            <h2>{t('Members')}</h2>
            <Tag>{members.length}</Tag>
            <Button size="sm" variant="ghost" icon={<UserPlus size={13} />} onClick={addMember}>
              {t('Add')}
            </Button>
          </header>
          <div className="st-card-body rf-members">
            {members.length === 0 ? (
              <span className="st-muted">—</span>
            ) : (
              <div className="ppl-members">
                {members.map((u) => (
                  <div key={u.id} className={`ppl-member${u.off ? ' off' : ''}`}>
                    <span className="ppl-av">{initial(u.name)}</span>
                    <span className="ppl-txt">
                      <b>{u.name}</b>
                      <small className="st-mono">{u.login}</small>
                    </span>
                    <span className="ppl-badges">
                      {u.admin && <Badge>{t('Administrator')}</Badge>}
                      {u.sso ? (
                        <Badge>{t('Directory')}</Badge>
                      ) : (
                        <IconButton tip={t('Take out of the group')} ghost icon={<UserMinus size={14} />} onClick={() => edit((x) => void (x.members = x.members.filter((m) => m !== u.id)))} />
                      )}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </section>
      </div>
      <section className="st-card">
        <header>
          <KeyRound size={15} />
          <h2>{t('Rights')}</h2>
          <Tag>
            {withAccess} / {apps.length}
          </Tag>
        </header>
        <div className="st-card-body flush rf-rights">
          {apps.map((a) => (
            <PluginRights key={a} g={g} app={a} edit={edit} />
          ))}
        </div>
      </section>
    </div>
  );
}

export function GroupsPage() {
  const groups = useGroups((s) => s.groups);
  const at = usePending((s) => s.at);
  const [sel, setSel] = useState('g1');
  const g = groups.find((x) => x.id === sel) ?? groups[0];
  const create = async () => {
    const name = await promptDialog({ title: t('New group'), label: t('Name'), placeholder: t('Direction, Editing, Engineering…'), confirm: t('Create') });
    if (!name?.trim()) return;
    const id = `g${Date.now().toString(36)}`;
    editGroups((gs) => [...gs, { id, name: name.trim(), directory: [], members: [], access: {}, rights: {} }]);
    setSel(id);
  };
  const changed = (x: Group) => {
    const was = savedGroups.find((y) => y.id === x.id);
    return !was ? !!at.groupes : JSON.stringify(was) !== JSON.stringify(x);
  };
  return (
    <>
      <PageHero
        title={t('Groups')}
        actions={
          <Button variant="primary" className="wide" icon={<Plus size={14} />} onClick={() => void create()}>
            {t('New group')}
          </Button>
        }
        narrow={<IconButton tip={t('New group')} primary size="md" icon={<Plus size={16} />} onClick={() => void create()} />}
      />
      <div className="rf-split">
        <section className="st-card rf-list">
          <header>
            <UsersIcon size={15} />
            <h2>{t('Groups')}</h2>
            <Tag>{groups.length}</Tag>
          </header>
          <nav className="rf-list-body" aria-label={t('Groups')}>
            <div className="ppl-row rf-fixed" aria-disabled="true">
              <span className="ppl-av sq">A</span>
              <span className="ppl-txt">
                <b>{t('Administrators')}</b>
                <small>{t('Everything')}</small>
              </span>
            </div>
            {groups.map((x) => (
              <div key={x.id} role="button" tabIndex={0} className={`ppl-row${x.id === g?.id ? ' on' : ''}`} onClick={() => setSel(x.id)} onKeyDown={(e) => e.key === 'Enter' && setSel(x.id)}>
                <span className="ppl-av sq">{initial(x.name)}</span>
                <span className="ppl-txt">
                  <b>{x.name}</b>
                  <small>{x.members.length > 1 ? `${x.members.length} membres` : `${x.members.length} membre`}</small>
                </span>
                {changed(x) && <span className="st-pending">1</span>}
              </div>
            ))}
          </nav>
        </section>
        {g ? <GroupDetail key={g.id} g={g} onGone={() => setSel(groups.find((x) => x.id !== g.id)?.id ?? '')} /> : <Empty icon={UsersIcon} text={t('No group yet')} />}
      </div>
    </>
  );
}
