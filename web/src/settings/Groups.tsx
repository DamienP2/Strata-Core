// Réglages › Personnes › Groupes : les groupes du Core en liste à gauche ; à droite, en cartes, le
// groupe choisi (son nom), les groupes de l'annuaire qui le remplissent et ses membres.
import { useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { Check, Plus, Search, Trash2, UserMinus, UserPlus, Users as UsersIcon, UsersRound, KeyRound } from 'lucide-react';
import { Badge, Dot, Empty, Field, Modal, confirmDialog, initial, t, tn, toast } from '@strata/ui';
import { api, type PublicUser } from '../api';
import { friendly } from '../errors';
import { TagInput } from './TagInput';
import { HeroTabs, PageHero } from './PageHero';
import { Tile } from './Bento';

export interface GroupInfo {
  id: string;
  name: string;
  directory: string[];
  members: number;
}

/** Les groupes du Core (administrateurs). */
export function useGroups() {
  const [groups, setGroups] = useState<GroupInfo[] | null>(null);
  const reload = useCallback(async () => {
    try {
      setGroups((await api<{ groups: GroupInfo[] }>('GET', '/api/groups')).groups);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  }, []);
  useEffect(() => {
    void reload();
  }, [reload]);
  return { groups, reload };
}

/** L'en-tête de Personnes : ses onglets (donnés par le menu) avec le nombre de comptes et de groupes. */
export function PeopleHero({ users, groups, actions }: { users?: number; groups?: number; actions?: React.ReactNode }) {
  const group = useContext(HeroTabs);
  const count = (id: string) => (id === 'utilisateurs' ? users : id === 'groupes' ? groups : undefined);
  return (
    <PageHero
      icon={<UsersIcon size={26} />}
      title={t('People')}
      actions={actions}
      tabs={group?.tabs.map((x) => ({ ...x, count: count(x.id) ?? x.count }))}
      value={group?.value}
      onTab={group?.onTab}
      tabsLabel={group?.label}
    />
  );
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
      wide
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
function AddMembers({ group, users, onClose, onAdded }: { group: GroupInfo; users: PublicUser[]; onClose: () => void; onAdded: () => void }) {
  const [picked, setPicked] = useState<string[]>([]);
  const [q, setQ] = useState('');
  const [busy, setBusy] = useState(false);
  const outside = users.filter((u) => !u.groups.includes(group.id));
  const words = q.trim().toLowerCase();
  const shown = outside.filter((u) => !words || `${u.displayName} ${u.username}`.toLowerCase().includes(words));
  const submit = async () => {
    setBusy(true);
    try {
      await api('PUT', `/api/groups/${group.id}/members`, { add: picked });
      toast(tn(picked.length, '{n} member added', '{n} members added'));
      onAdded();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      wide
      title={t('Add members to {name}', { name: group.name })}
      icon={<UserPlus size={16} />}
      onClose={onClose}
      onSubmit={() => void submit()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!picked.length || busy}>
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
function GroupDetail({ group, users, reload }: { group: GroupInfo; users: PublicUser[]; reload: () => Promise<void> }) {
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState(group.name);
  const [directory, setDirectory] = useState<string[]>(group.directory);
  useEffect(() => {
    setName(group.name);
    setDirectory(group.directory);
  }, [group]);
  const members = users.filter((u) => u.groups.includes(group.id));
  const dirChanged = directory.join('\n') !== group.directory.join('\n');
  const patch = async (body: { name?: string; directory?: string[] }) => {
    try {
      await api('PATCH', `/api/groups/${group.id}`, body);
      await reload();
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  // Le nom s'enregistre en quittant la case (ou par Entrée) ; vide, il revient.
  const rename = () => {
    const v = name.trim();
    if (!v) setName(group.name);
    else if (v !== group.name) void patch({ name: v });
  };
  const removeMember = async (u: PublicUser) => {
    try {
      await api('PUT', `/api/groups/${group.id}/members`, { remove: [u.id] });
      toast(t('{group}: {name} is no longer a member', { name: u.displayName, group: group.name }));
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const remove = async () => {
    const message = members.length ? tn(members.length, '{n} member leaves it', '{n} members leave it') : undefined;
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: group.name }), message, confirm: t('Delete the group'), danger: true }))) return;
    try {
      await api('DELETE', `/api/groups/${group.id}`);
      toast(t('{name} deleted', { name: group.name }));
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <>
      <Tile icon={<span className="ppl-av sm sq">{initial(group.name)}</span>} title={t('Group')}>
        <Field label={t('Name')}>
          <input value={name} onChange={(e) => setName(e.target.value)} onBlur={rename} onKeyDown={(e) => e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur()} />
        </Field>
        <div className="ppl-foot">
          <button type="button" className="st-btn ghost small" onClick={() => void remove()}>
            <Trash2 size={14} /> {t('Delete the group')}
          </button>
        </div>
      </Tile>
      <Tile
        icon={<KeyRound size={15} />}
        title={t('Directory groups')}
        span={2}
        right={
          dirChanged && (
            <>
              <button type="button" className="st-btn ghost small" onClick={() => setDirectory(group.directory)}>
                {t('Cancel')}
              </button>
              <button type="button" className="st-btn primary small" onClick={() => void patch({ directory })}>
                {t('Save')}
              </button>
            </>
          )
        }
      >
        <TagInput value={directory} onChange={setDirectory} placeholder="/Realisateurs" />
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
                    <button type="button" className="st-icon-btn ghost small" title={t('Take out of the group')} aria-label={t('Take {name} out of the group', { name: u.displayName })} onClick={() => void removeMember(u)}>
                      <UserMinus size={15} />
                    </button>
                  )}
                </span>
              </div>
            ))}
          </div>
        )}
      </Tile>
      {adding && (
        <AddMembers
          group={group}
          users={users}
          onClose={() => setAdding(false)}
          onAdded={() => {
            setAdding(false);
            void reload();
          }}
        />
      )}
    </>
  );
}

export function Groups() {
  const { groups, reload: reloadGroups } = useGroups();
  const [users, setUsers] = useState<PublicUser[] | null>(null);
  const [sel, setSel] = useState('');
  const [q, setQ] = useState('');
  const [creating, setCreating] = useState(false);
  const reloadUsers = useCallback(async () => {
    try {
      setUsers((await api<{ users: PublicUser[] }>('GET', '/api/users')).users);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  }, []);
  useEffect(() => {
    void reloadUsers();
  }, [reloadUsers]);
  const reload = async () => {
    await Promise.all([reloadGroups(), reloadUsers()]);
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
  if (!groups || !users) return <PeopleHero />;
  const group = groups.find((g) => g.id === sel) ?? shown[0] ?? groups[0];
  return (
    <>
      <PeopleHero users={users.length} groups={groups.length} actions={newGroup} />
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
                <div key={g.id} role="button" tabIndex={0} className={`ppl-row${g.id === group?.id ? ' on' : ''}`} onClick={() => setSel(g.id)} onKeyDown={(e) => e.key === 'Enter' && setSel(g.id)}>
                  <span className="ppl-av sq">{initial(g.name)}</span>
                  <span className="ppl-txt">
                    <b>{g.name}</b>
                    <small>{tn(g.members, '{n} member', '{n} members')}</small>
                  </span>
                  {g.directory.length > 0 && (
                    <span className="ppl-badges">
                      <Badge>{t('Directory')}</Badge>
                    </span>
                  )}
                </div>
              ))}
            </nav>
          </Tile>
          {group && <GroupDetail key={group.id} group={group} users={users} reload={reload} />}
        </div>
      )}
      {creating && (
        <NewGroup
          onClose={() => setCreating(false)}
          onCreated={(g) => {
            setCreating(false);
            toast(t('{name} created', { name: g.name }));
            setSel(g.id);
            void reload();
          }}
        />
      )}
    </>
  );
}
