// Réglages › Accès › Groupes : la liste à gauche (les administrateurs, fixes, puis les groupes) ; à
// droite le groupe choisi : le bloc « Groupe » (son nom, les groupes de l'annuaire qui le remplissent,
// le supprimer), ses membres, et ses droits, un plugin par ligne (son accès, « Tous » ou « Aucun »,
// puis ses droits rangés par rubrique ; sans accès : replié, grisé). Tout attend l'« Enregistrer »
// du Core (les réglages `group` et `group.rights`, changes/kinds.ts) ; seul un nouveau groupe est
// créé aussitôt (le serveur donne son id), sans accès à rien.
import { useCallback, useEffect, useMemo, useState, type MouseEvent, type ReactNode } from 'react';
import { KeyRound, Plus, Trash2, Undo2, UserMinus, UserPlus, Users as UsersIcon, UsersRound } from 'lucide-react';
import { Badge, Button, ChangeTag, Checkbox, Empty, Field, IconButton, Switch, Tag, confirmDialog, initial, openContextMenu, promptDialog, t, tn, toast, type MenuEntry } from '@strata/ui';
import { api, type PublicUser } from '../api';
import { friendly } from '../errors';
import { usePending, usePendingStore } from '../changes/store';
import { useResource, useRevs } from '../resource';
import { appIcon } from '../icons';
import { TagInput } from './TagInput';
import { PageHero } from './PageHero';
import { groupAppOf, readConfs, rubricsOf, type GroupApp, type GroupRights } from './groupRights';
import type { ConfView, RightDecl } from './AppSettings';

export interface GroupInfo {
  id: string;
  name: string;
  directory: string[];
  members: number;
}

/** Les groupes du Core (administrateurs). */
export function useGroups() {
  const res = useResource<{ groups: GroupInfo[] }>('/api/groups', ['groups', 'users']);
  const reload = useCallback(async () => void (await res.reload().catch((e) => toast(friendly(e), 'error'))), [res.reload]); // eslint-disable-line react-hooks/exhaustive-deps
  return { groups: res.data?.groups ?? null, reload, res };
}

/** L'en-tête d'Utilisateurs ou de Groupes. */
export function PeopleHero({ which, actions, narrow }: { which: 'users' | 'groups'; users?: number; groups?: number; actions?: ReactNode; narrow?: ReactNode }) {
  return <PageHero title={which === 'users' ? t('Users') : t('Groups')} actions={actions} narrow={narrow} />;
}

type Conf = { app: { id: string; name: string; icon?: string }; view: ConfView };

/** Les plugins installés et leur configuration (l'accès et les droits de chaque groupe). */
function useConfs() {
  const [confs, setConfs] = useState<Conf[] | null>(null);
  const revs = useRevs(['apps', 'access', 'groups']);
  useEffect(() => {
    let alive = true;
    readConfs()
      .then((c) => alive && setConfs(c))
      .catch((e) => toast(friendly(e), 'error'));
    return () => {
      alive = false;
    };
  }, [revs]);
  return confs;
}

/** Le groupe en attente : son nom, ses groupes de l'annuaire, ses membres (supprimé : `$delete`). */
type GroupForm = { name: string; directory: string[]; members: string[]; $delete?: boolean };

/** Un plugin dans les droits d'un groupe : son accès, « Tous » / « Aucun », ses droits par rubrique. */
function PluginRights({ app, decl, entry, was, set }: { app: Conf['app']; decl: RightDecl[]; entry: GroupApp; was?: GroupApp; set: (fn: (a: GroupApp) => void) => void }) {
  const on = entry.access;
  const mine = entry.rights;
  const rubrics = rubricsOf(decl);
  const real = rubrics.flatMap((r) => r.list);
  const given = real.filter((r) => mine.includes(r.id)).length;
  const all = given === real.length && rubrics.every((r) => !r.access || mine.includes(r.access.id));
  const put = (ids: string[]) => set((a) => void (a.rights = [...new Set(ids)]));
  const toggle = (id: string, v: boolean) => put(v ? [...mine, id] : mine.filter((x) => x !== id));
  const Icon = appIcon(app.icon ?? '');
  const changed = !!was && (was.access !== on || JSON.stringify([...was.rights].sort()) !== JSON.stringify([...mine].sort()));
  const box = (r: RightDecl, disabled = false) => <Checkbox key={r.id} checked={mine.includes(r.id)} disabled={disabled} label={r.name} onChange={(v) => toggle(r.id, v)} />;
  return (
    <div className={`rf-right${on ? '' : ' off'}`}>
      <div className="rf-right-h">
        <span className="rf-logo" style={{ width: 24, height: 24 }}>
          <Icon size={24} />
        </span>
        <b>{entry.name}</b>
        {on && real.length > 0 && (
          <span className="rf-count">
            {given} / {real.length}
          </span>
        )}
        {changed && <ChangeTag kind="changed" />}
        <span className="st-spacer" />
        {on && real.length > 0 && (
          <div className="st-segmented rf-bulk" role="group" aria-label={entry.name}>
            <button type="button" className={all ? 'on' : ''} onClick={() => put(decl.map((r) => r.id))}>
              {t('All')}
            </button>
            <button type="button" className={given === 0 ? 'on' : ''} onClick={() => put(rubrics.flatMap((r) => (r.access && mine.includes(r.access.id) ? [r.access.id] : [])))}>
              {t('None')}
            </button>
          </div>
        )}
        <Switch checked={on} title={t('Access')} onChange={(v) => set((a) => void (a.access = v))} />
      </div>
      {on && real.length > 0 && rubrics.length === 1 && <div className="rf-rubrics">{rubrics[0].list.map((r) => box(r))}</div>}
      {on && real.length > 0 && rubrics.length > 1 && (
        <div className="rf-rubrics">
          {rubrics.map((rb) => {
            const open = !rb.access || mine.includes(rb.access.id);
            const acc = rb.access;
            return (
              <div key={rb.name || '-'} className={`rf-rubric${open ? '' : ' off'}`}>
                <div className="rf-rubric-h">
                  <span>{rb.name || entry.name}</span>
                  {acc && <Switch checked={open} title={t('Access')} onChange={(v) => toggle(acc.id, v)} />}
                </div>
                {rb.list.map((r) => box(r, !open))}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function GroupDetail({ group, users, confs }: { group: GroupInfo; users: PublicUser[]; confs: Conf[] }) {
  const base = useMemo<GroupForm>(
    () => ({ name: group.name, directory: group.directory, members: users.filter((u) => u.groups.includes(group.id)).map((u) => u.id).sort() }),
    [group, users],
  );
  const d = usePending<GroupForm>('group', group.id, base, group.name);
  const { name, directory, members: ids } = d.view ?? base;
  const gone = !!d.view?.$delete;
  const rightsBase = useMemo<GroupRights>(() => ({ apps: confs.map(({ app, view }) => groupAppOf(app, view, group.id)) }), [confs, group.id]);
  const r = usePending<GroupRights>('group.rights', group.id, rightsBase, group.name);
  const rights = r.view ?? rightsBase;
  const members = users.filter((u) => ids.includes(u.id));
  const setMembers = (v: string[]) => d.set({ members: [...new Set(v)].sort() });
  const remove = async () => {
    if (gone) return d.edit((x) => void delete x.$delete);
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: group.name }), confirm: t('Delete'), danger: true }))) return;
    d.edit((x) => void (x.$delete = true));
  };
  const addMember = (e: MouseEvent) => {
    const free = users.filter((u) => !ids.includes(u.id) && !u.sso);
    if (!free.length) return toast(t('Everyone is already in this group.'));
    const entries: MenuEntry[] = free.map((u) => ({ label: u.displayName, side: u.username, onClick: () => setMembers([...ids, u.id]) }));
    const b = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenu({ clientX: b.left, clientY: b.bottom + 4 }, entries);
  };
  const withAccess = rights.apps.filter((a) => a.access).length;
  return (
    <div className="rf-stack">
      <div className="rf-grid2">
        <section className="st-card rf-block">
          <header>
            <span className="ppl-av sm sq">{initial(group.name)}</span>
            <h2>{t('Group')}</h2>
          </header>
          <div className="st-card-body rf-block-body">
            <Field label={t('Name')} className="rf-name" changed={d.mark('name').changed}>
              <input value={name} disabled={gone} onChange={(e) => d.set({ name: e.target.value })} />
            </Field>
            <Field label={t('Directory groups')} group changed={d.mark('directory').changed}>
              <TagInput value={directory} onChange={(v) => d.set({ directory: v })} placeholder="/Realisateurs" />
            </Field>
            <div className="rf-block-end">
              {gone ? (
                <Button className="core-dirty" icon={<Undo2 size={14} />} onClick={() => void remove()}>
                  {t('Keep')}
                </Button>
              ) : (
                <Button variant="danger" icon={<Trash2 size={14} />} onClick={() => void remove()}>
                  {t('Delete')}
                </Button>
              )}
            </div>
          </div>
        </section>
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
                  <div key={u.id} className={`ppl-member${u.disabled ? ' off' : ''}`}>
                    <span className="ppl-av">{initial(u.displayName)}</span>
                    <span className="ppl-txt">
                      <b>{u.displayName}</b>
                      <small className="st-mono">{u.username}</small>
                    </span>
                    <span className="ppl-badges">
                      {!base.members.includes(u.id) && <ChangeTag kind="new" />}
                      {u.admin && <Badge>{t('Administrator')}</Badge>}
                      {u.sso ? (
                        <Badge>{t('Directory')}</Badge>
                      ) : (
                        <IconButton tip={t('Take out of the group')} ghost icon={<UserMinus size={14} />} onClick={() => setMembers(ids.filter((x) => x !== u.id))} />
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
            {withAccess} / {rights.apps.length}
          </Tag>
        </header>
        <div className="st-card-body flush rf-rights">
          {confs.length === 0 && <div className="rf-right-h st-muted">{t('No plugin installed')}</div>}
          {confs.map(({ app, view }) => {
            const entry = rights.apps.find((a) => a.id === app.id);
            if (!entry) return null;
            return (
              <PluginRights
                key={app.id}
                app={app}
                decl={view.manifest.rights ?? []}
                entry={entry}
                was={rightsBase.apps.find((a) => a.id === app.id)}
                set={(fn) =>
                  r.edit((doc) => {
                    const a = doc.apps.find((x) => x.id === app.id);
                    if (a) fn(a);
                  })
                }
              />
            );
          })}
        </div>
      </section>
    </div>
  );
}

export function Groups() {
  const { groups, reload: reloadGroups } = useGroups();
  const usersRes = useResource<{ users: PublicUser[] }>('/api/users', ['users', 'groups']);
  const users = usersRes.data?.users ?? null;
  const confs = useConfs();
  const [sel, setSel] = useState('');
  const pending = usePendingStore((s) => s.list);
  const create = async () => {
    const name = (await promptDialog({ title: t('New group'), label: t('Name'), placeholder: t('Direction, Editing, Engineering…'), confirm: t('Create') }))?.trim();
    if (!name) return;
    try {
      const g = await api<GroupInfo>('POST', '/api/groups', { name, directory: [] });
      await reloadGroups();
      setSel(g.id);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const newGroup = (
    <Button variant="primary" className="wide" icon={<Plus size={14} />} onClick={() => void create()}>
      {t('New group')}
    </Button>
  );
  const narrow = <IconButton tip={t('New group')} primary size="md" icon={<Plus size={16} />} onClick={() => void create()} />;
  if (!groups || !users) return <PeopleHero which="groups" />;
  const group = groups.find((g) => g.id === sel) ?? groups[0];
  /** Les changements en attente d'un groupe (son nom, ses membres, ses droits). */
  const changes = (id: string) => pending.filter((c) => (c.kind === 'group' || c.kind === 'group.rights') && c.key === id).reduce((n, c) => n + c.edits.length, 0);
  const deleted = (id: string) => pending.some((c) => c.kind === 'group' && c.key === id && c.edits.some((e) => e.path[e.path.length - 1] === '$delete'));
  return (
    <>
      <PeopleHero which="groups" actions={newGroup} narrow={narrow} />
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
            {groups.map((g) => (
              <div key={g.id} role="button" tabIndex={0} className={`ppl-row${g.id === group?.id ? ' on' : ''}${deleted(g.id) ? ' off' : ''}`} onClick={() => setSel(g.id)} onKeyDown={(e) => e.key === 'Enter' && setSel(g.id)}>
                <span className="ppl-av sq">{initial(g.name)}</span>
                <span className="ppl-txt">
                  <b>{g.name}</b>
                  <small>{deleted(g.id) ? t('Deleted') : tn(g.members, '{n} member', '{n} members')}</small>
                </span>
                {changes(g.id) > 0 && <span className="st-pending">{changes(g.id)}</span>}
              </div>
            ))}
          </nav>
        </section>
        {group ? (
          confs ? (
            <GroupDetail key={group.id} group={group} users={users} confs={confs} />
          ) : (
            <span />
          )
        ) : (
          <Empty icon={UsersRound} text={t('No group yet')} />
        )}
      </div>
    </>
  );
}
