// Réglages › Accès › Groupes : les groupes du Core en liste à gauche ; à droite, en cartes, le groupe
// choisi (son nom), les groupes de l'annuaire qui le remplissent, ses membres, et ce qu'il peut faire
// dans chaque plugin (accès et droits, appliqués aussitôt). Un nouveau groupe n'a accès à rien.
import { useCallback, useMemo, useState } from 'react';
import { Check, LayoutGrid, Plus, Search, Trash2, UserMinus, UserPlus, Users as UsersIcon, UsersRound, KeyRound } from 'lucide-react';
import { Badge, ChangeTag, Dot, Empty, Field, Modal, Was, initial, t, tn, toast } from '@strata/ui';
import { RowTag } from '../changes/Marks';
import { api, type PublicUser } from '../api';
import { friendly } from '../errors';
import { usePending, usePendingStore } from '../changes/store';
import { useResource } from '../resource';
import { TagInput } from './TagInput';
import { PageHero } from './PageHero';
import { GroupPlugins } from './AppAccess';
import { Tile } from './Bento';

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

/** L'en-tête d'Utilisateurs ou de Groupes, avec leur nombre. */
export function PeopleHero({ which, users, groups, actions }: { which: 'users' | 'groups'; users?: number; groups?: number; actions?: React.ReactNode }) {
  void users;
  void groups;
  return <PageHero icon={<UsersIcon size={26} />} title={which === 'users' ? t('Users') : t('Groups')} actions={actions} />;
}

function NewGroup({ onClose, onCreated }: { onClose: () => void; onCreated: (g: GroupInfo) => void }) {
  const [name, setName] = useState('');
  const [directory, setDirectory] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    setBusy(true);
    try {
      onCreated(await api<GroupInfo>('POST', '/api/groups', { name, directory }));
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      size="s"
      title={t('New group')}
      icon={<Plus size={16} />}
      onClose={onClose}
      onSubmit={() => void submit()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!name.trim() || busy}>
            <Plus size={14} /> {t('Create')}
          </button>
        </>
      }
    >
      <Field label={t('Name')}>
        <input value={name} placeholder={t('Direction, Editing, Engineering…')} onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label={t('Directory groups')} group>
        <TagInput value={directory} onChange={setDirectory} placeholder="/Realisateurs" />
      </Field>
    </Modal>
  );
}

/** Choisir les comptes à faire entrer dans un groupe (ceux qui n'y sont pas). */
function AddMembers({ group, users, members, onClose, onAdd }: { group: GroupInfo; users: PublicUser[]; members: string[]; onClose: () => void; onAdd: (ids: string[]) => void }) {
  const [picked, setPicked] = useState<string[]>([]);
  const [q, setQ] = useState('');
  const outside = users.filter((u) => !members.includes(u.id));
  const words = q.trim().toLowerCase();
  const shown = outside.filter((u) => !words || `${u.displayName} ${u.username}`.toLowerCase().includes(words));
  return (
    <Modal
      size="m"
      title={t('Add members to {name}', { name: group.name })}
      icon={<UserPlus size={16} />}
      onClose={onClose}
      onSubmit={() => onAdd(picked)}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!picked.length}>
            <UserPlus size={14} /> {picked.length ? tn(picked.length, 'Add {n} member', 'Add {n} members') : t('Add')}
          </button>
        </>
      }
    >
      <label className="st-search ppl-search wide">
        <Search size={14} />
        <input value={q} autoFocus placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
      </label>
      {outside.length === 0 ? (
        <Empty icon={UsersRound} text={t('Everyone is already in this group.')} />
      ) : (
        <div className="ppl-pick">
          {shown.map((u) => {
            const on = picked.includes(u.id);
            return (
              <button
                key={u.id}
                type="button"
                className={`ppl-pick-row${on ? ' on' : ''}`}
                aria-pressed={on}
                disabled={u.sso}
                title={u.sso ? t('The groups of a directory account come from the directory, at each sign-in.') : undefined}
                onClick={() => setPicked(on ? picked.filter((x) => x !== u.id) : [...picked, u.id])}
              >
                <span className="ppl-av">{initial(u.displayName)}</span>
                <span className="ppl-txt">
                  <b>{u.displayName}</b>
                  <small>{u.username}</small>
                </span>
                {u.sso ? <Badge>{t('Directory')}</Badge> : <span className="ppl-tick">{on && <Check size={13} />}</span>}
              </button>
            );
          })}
          {shown.length === 0 && <div className="ppl-empty st-muted">{t('Nobody matches.')}</div>}
        </div>
      )}
    </Modal>
  );
}

/** Les cartes du groupe choisi : son nom (et le supprimer), ses groupes de l'annuaire, ses membres. */
/** Le groupe en attente : son nom, ses groupes de l'annuaire, ses membres (supprimé : `$delete`). */
type GroupForm = { name: string; directory: string[]; members: string[]; $delete?: boolean };

/** Les cartes du groupe choisi : ses changements attendent l'enregistrement (en haut). */
function GroupDetail({ group, users, apps }: { group: GroupInfo; users: PublicUser[]; apps: { id: string; name: string; icon?: string }[] }) {
  const [adding, setAdding] = useState(false);
  const base = useMemo<GroupForm>(
    () => ({ name: group.name, directory: group.directory, members: users.filter((u) => u.groups.includes(group.id)).map((u) => u.id).sort() }),
    [group, users],
  );
  const d = usePending<GroupForm>('group', group.id, base, group.name);
  const { name, directory, members: ids } = d.view ?? base;
  const gone = !!d.view?.$delete;
  const members = users.filter((u) => ids.includes(u.id));
  const setMembers = (v: string[]) => d.set({ members: [...new Set(v)].sort() });
  const removeMember = (u: PublicUser) => setMembers(ids.filter((x) => x !== u.id));
  const remove = () =>
    d.edit((x) => {
      if (gone) delete x.$delete;
      else x.$delete = true;
    });
  return (
    <>
      <Tile icon={<span className="ppl-av sm sq">{initial(group.name)}</span>} title={t('Group')}>
        <Field label={t('Name')} changed={d.mark('name').changed}>
          <input value={name} onChange={(e) => d.set({ name: e.target.value })} />
        </Field>
        <div className="ppl-foot">
          <button type="button" className={`st-btn ghost small${gone ? ' on core-dirty' : ''}`} onClick={remove}>
            <Trash2 size={14} /> {gone ? t('Keep') : t('Delete the group')}
          </button>
        </div>
      </Tile>
      <Tile
        icon={<KeyRound size={15} />}
        title={t('Directory groups')}
        span={2}
      >
        <TagInput className={d.changed('directory') ? 'core-dirty' : undefined} value={directory} onChange={(v) => d.set({ directory: v })} placeholder="/Realisateurs" />
        {d.mark('directory').changed && <Was {...d.mark('directory').changed!} />}
      </Tile>
      <Tile
        icon={<UsersIcon size={15} />}
        title={t('Members')}
        span={3}
        right={
          <>
            <Badge>{members.length}</Badge>
            <button type="button" className="st-btn small" onClick={() => setAdding(true)}>
              <UserPlus size={14} /> {t('Add members')}
            </button>
          </>
        }
      >
        {members.length === 0 ? (
          <div className="ppl-empty st-muted">{t('No member yet.')}</div>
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
                  {u.disabled && (
                    <span className="ppl-state">
                      <Dot />
                      {t('Disabled')}
                    </span>
                  )}
                  {u.sso ? (
                    <Badge>{t('Directory')}</Badge>
                  ) : (
                    <button type="button" className="st-icon-btn ghost small" title={t('Take out of the group')} aria-label={t('Take {name} out of the group', { name: u.displayName })} onClick={() => removeMember(u)}>
                      <UserMinus size={15} />
                    </button>
                  )}
                </span>
              </div>
            ))}
          </div>
        )}
      </Tile>
      <Tile icon={<LayoutGrid size={15} />} title={t('Plugins')} span={4}>
        <GroupPlugins group={group.id} apps={apps} />
      </Tile>
      {adding && (
        <AddMembers
          group={group}
          users={users}
          members={ids}
          onClose={() => setAdding(false)}
          onAdd={(v) => {
            setAdding(false);
            setMembers([...ids, ...v]);
          }}
        />
      )}
    </>
  );
}

export function Groups() {
  const { groups, reload: reloadGroups } = useGroups();
  const usersRes = useResource<{ users: PublicUser[] }>('/api/users', ['users', 'groups']);
  const users = usersRes.data?.users ?? null;
  const appsRes = useResource<{ apps: { id: string; name: string; icon?: string }[] }>('/api/apps', 'apps', { quiet: true });
  const [sel, setSel] = useState('');
  // Les changements d'un groupe attendent l'enregistrement : on passe d'un groupe à l'autre sans les perdre.
  const pick = (id: string) => setSel(id);
  const pending = usePendingStore((s) => s.list);
  const [q, setQ] = useState('');
  const [creating, setCreating] = useState(false);
  const reload = async () => {
    await Promise.all([reloadGroups(), usersRes.reload().catch(() => {})]);
  };
  const shown = useMemo(() => {
    const words = q.trim().toLowerCase();
    return (groups ?? []).filter((g) => !words || g.name.toLowerCase().includes(words));
  }, [groups, q]);

  const newGroup = (
    <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
      <Plus size={14} /> {t('New group')}
    </button>
  );
  if (!groups || !users) return <PeopleHero which="groups" />;
  const group = groups.find((g) => g.id === sel) ?? shown[0] ?? groups[0];
  return (
    <>
      <PeopleHero which="groups" users={users.length} groups={groups.length} actions={newGroup} />
      {groups.length === 0 ? (
        <div className="core-empty">
          <Empty icon={UsersRound} text={t('No group yet')} />
        </div>
      ) : (
        <div className="core-bento ppl-bento">
          <Tile icon={<UsersIcon size={15} />} title={t('Groups')} className="ppl-list-tile">
            <label className="st-search ppl-search">
              <Search size={14} />
              <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
            </label>
            <nav className="ppl-list" aria-label={t('Groups')}>
              {shown.length === 0 && <div className="ppl-empty st-muted">{t('Nothing matches.')}</div>}
              {shown.map((g) => (
                <div key={g.id} role="button" tabIndex={0} className={`ppl-row${g.id === group?.id ? ' on' : ''}`} onClick={() => g.id !== group?.id && pick(g.id)} onKeyDown={(e) => e.key === 'Enter' && g.id !== group?.id && pick(g.id)}>
                  <span className="ppl-av sq">{initial(g.name)}</span>
                  <span className="ppl-txt">
                    <b>{g.name}</b>
                    <small>{tn(g.members, '{n} member', '{n} members')}</small>
                  </span>
                  <RowTag edits={pending.find((c) => c.kind === 'group' && c.key === g.id)?.edits} />
                  {g.directory.length > 0 && (
                    <span className="ppl-badges">
                      <Badge>{t('Directory')}</Badge>
                    </span>
                  )}
                </div>
              ))}
            </nav>
          </Tile>
          {group && (
            <GroupDetail
              key={group.id}
              group={group}
              users={users}
              apps={appsRes.data?.apps ?? []}
            />
          )}
        </div>
      )}
      {creating && (
        <NewGroup
          onClose={() => setCreating(false)}
          onCreated={(g) => {
            setCreating(false);
            setSel(g.id);
            void reload();
          }}
        />
      )}
    </>
  );
}
