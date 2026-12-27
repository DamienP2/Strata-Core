// Réglages › Accès › Groupes : la liste à gauche (les administrateurs, fixes, puis les groupes) ; à
// droite le groupe choisi : le bloc « Groupe » (son nom, les groupes de l'annuaire qui le remplissent,
// le supprimer), ses membres, et ses droits, un plugin par ligne (son accès, « Tous » ou « Aucun »,
// puis ses droits rangés par rubrique ; sans accès : replié, grisé). Tout attend l'« Enregistrer »
// du Core (les réglages `group` et `group.rights`, changes/kinds.ts) ; seul un nouveau groupe est
// créé aussitôt (le serveur donne son id), sans accès à rien.
import { useCallback, useEffect, useMemo, useState, type MouseEvent, type ReactNode } from 'react';
import { KeyRound, Plus, Trash2, Undo2, UserMinus, UserPlus, UsersRound } from 'lucide-react';
import { Badge, Button, ChangeTag, Empty, Field, IconButton, Switch, Tag, confirmDialog, initial, openContextMenu, promptDialog, t, tn, toast, type MenuEntry } from '@strata/ui';
import { api, type PublicUser } from '../api';
import { friendly } from '../errors';
import { usePending, usePendingStore } from '../changes/store';
import { useResource, useRevs } from '../resource';
import { appIcon } from '../icons';
import { TagInput } from './TagInput';
import { PageHero } from './PageHero';
import { givenOf, groupAppOf, readConfs, type GroupApp, type GroupRights } from './groupRights';
import { rubricsOf } from './rubrics';
import { RightsDetail } from './AppAccess';
import type { ConfView } from './AppSettings';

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

type GroupTab = 'general' | 'rights';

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

function GroupDetail({ group, groups, users, confs, tab, plug, setPlug }: { group: GroupInfo; groups: GroupInfo[]; users: PublicUser[]; confs: Conf[]; tab: GroupTab; plug: string; setPlug: (id: string) => void }) {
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
  const app = confs.find((c) => c.app.id === plug) ?? confs[0];
  const entry = (id: string) => rights.apps.find((a) => a.id === id);
  const edit = (id: string, fn: (a: GroupApp) => void) =>
    r.edit((doc) => {
      const a = doc.apps.find((x) => x.id === id);
      if (a) fn(a);
    });
  if (tab === 'rights') {
    if (!app) return <Empty icon={KeyRound} text={t('No plugin installed')} />;
    const cur = entry(app.app.id);
    const Logo = appIcon(app.app.icon ?? '');
    const decl = app.view.manifest.rights ?? [];
    return (
      <div className="grp-rights">
        <nav className="acc-groups" aria-label={t('Plugins')}>
          {confs.map(({ app: x, view }) => {
            const a = entry(x.id);
            if (!a) return null;
            const Icon = appIcon(x.icon ?? '');
            const real = rubricsOf(view.manifest.rights ?? []).flatMap((q) => q.list);
            const was = rightsBase.apps.find((q) => q.id === x.id);
            const changed = !!was && (was.access !== a.access || a.can.some((q) => q.given !== !!was.can.find((y) => y.id === q.id)?.given));
            return (
              <div key={x.id} role="button" tabIndex={0} className={`acc-group${x.id === app.app.id ? ' on' : ''}${a.access ? '' : ' noacc'}`} onClick={() => setPlug(x.id)} onKeyDown={(e) => e.key === 'Enter' && setPlug(x.id)}>
                <span className={`rf-logo${a.access ? '' : ' off'}`} style={{ width: 28, height: 28 }}>
                  <Icon size={28} />
                </span>
                <span className="acc-group-txt">
                  <b>{a.name}</b>
                  <small>{!a.access ? t('No access') : real.length ? `${real.filter((q) => givenOf(a).includes(q.id)).length} / ${real.length}` : t('Access')}</small>
                </span>
                {changed && <ChangeTag kind="changed" />}
                <span onClick={(e) => e.stopPropagation()}>
                  <Switch checked={a.access} disabled={gone} title={t('Access')} onChange={(v) => edit(x.id, (q) => void (q.access = v))} />
                </span>
              </div>
            );
          })}
        </nav>
        {cur && (
          <RightsDetail
            title={cur.name}
            icon={
              <span className="rf-logo" style={{ width: 24, height: 24 }}>
                <Logo size={24} />
              </span>
            }
            rights={decl}
            mine={givenOf(cur)}
            off={gone || !cur.access}
            dim={!cur.access}
            set={(l) => edit(app.app.id, (a) => a.can.forEach((q) => void (q.given = l.includes(q.id))))}
            copy={groups.filter((g) => g.id !== group.id).map((g) => ({ id: g.id, name: g.name, rights: givenOf(groupAppOf(app.app, app.view, g.id)) }))}
          />
        )}
      </div>
    );
  }
  return (
    <section className="acc-detail grp-general">
      <div className="grp-form">
        <Field label={t('Name')} changed={d.mark('name').changed}>
          <input value={name} disabled={gone} onChange={(e) => d.set({ name: e.target.value })} />
        </Field>
        <Field label={t('Directory groups')} group changed={d.mark('directory').changed}>
          <TagInput value={directory} onChange={(v) => d.set({ directory: v })} placeholder="/Realisateurs" />
        </Field>
      </div>
      <div className="acc-rubric">
        <div className="acc-rubric-head">
          <b>{t('Members')}</b>
          <Tag>{members.length}</Tag>
          <span className="st-spacer" />
          <Button size="sm" variant="ghost" icon={<UserPlus size={13} />} onClick={addMember}>
            {t('Add')}
          </Button>
        </div>
        {members.map((u) => (
          <div key={u.id} className={`acc-line grp-member${u.disabled ? ' off' : ''}`}>
            <span className="ppl-av">{initial(u.displayName)}</span>
            <span className="ppl-txt">
              <b>{u.displayName}</b>
              <small className="st-mono">{u.username}</small>
            </span>
            {!base.members.includes(u.id) && <ChangeTag kind="new" />}
            {u.admin && <Badge>{t('Administrator')}</Badge>}
            {u.sso ? <Badge>{t('Directory')}</Badge> : <IconButton tip={t('Take out of the group')} ghost icon={<UserMinus size={14} />} onClick={() => setMembers(ids.filter((x) => x !== u.id))} />}
          </div>
        ))}
        {members.length === 0 && <div className="acc-line st-muted">{t('No member')}</div>}
      </div>
      <div>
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
    </section>
  );
}

export function Groups() {
  const { groups, reload: reloadGroups } = useGroups();
  const usersRes = useResource<{ users: PublicUser[] }>('/api/users', ['users', 'groups']);
  const users = usersRes.data?.users ?? null;
  const confs = useConfs();
  const [sel, setSel] = useState('');
  const [tab, setTab] = useState<GroupTab>('rights');
  const [plug, setPlug] = useState('');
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
      <PageHero
        title={t('Groups')}
        tabs={[
          { id: 'general', label: t('General') },
          { id: 'rights', label: t('Rights') },
        ]}
        value={tab}
        onTab={(x) => setTab(x as GroupTab)}
        actions={newGroup}
        narrow={narrow}
      />
      {!group ? (
        <Empty icon={UsersRound} text={t('No group yet')} />
      ) : (
        <div className="acc grp">
          <nav className="acc-groups" aria-label={t('Groups')}>
            <div className="acc-group fixed" aria-disabled="true">
              <span className="acc-group-av">A</span>
              <span className="acc-group-txt">
                <b>{t('Administrators')}</b>
                <small>{t('Everything')}</small>
              </span>
            </div>
            {groups.map((g) => (
              <div key={g.id} role="button" tabIndex={0} className={`acc-group${g.id === group.id ? ' on' : ''}`} onClick={() => setSel(g.id)} onKeyDown={(e) => e.key === 'Enter' && setSel(g.id)}>
                <span className="acc-group-av">{initial(g.name)}</span>
                <span className="acc-group-txt">
                  <b>{g.name}</b>
                  <small>{deleted(g.id) ? t('Deleted') : tn(g.members, '{n} member', '{n} members')}</small>
                </span>
                {changes(g.id) > 0 && <span className="st-pending">{changes(g.id)}</span>}
              </div>
            ))}
          </nav>
          {confs && <GroupDetail key={group.id} group={group} groups={groups} users={users} confs={confs} tab={tab} plug={plug} setPlug={setPlug} />}
        </div>
      )}
    </>
  );
}
