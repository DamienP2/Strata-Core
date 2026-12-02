// Réglages › Personnes › Groupes : les groupes du Core en liste à gauche, la fiche du groupe choisi à
// droite : ses membres (en ajouter, en retirer), les groupes de l'annuaire qui le remplissent, son nom.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Check, Pencil, Plus, Search, Trash2, UserMinus, UserPlus, UsersRound } from 'lucide-react';
import { Badge, Empty, Field, Modal, PageHead, confirmDialog, initial, promptDialog, t, tn, toast } from '@strata/ui';
import { api, type PublicUser } from '../api';
import { friendly } from '../errors';
import { TagInput } from './TagInput';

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
      <Field label={t('Directory groups')} group hint={t('The directory accounts in these groups join this one when they sign in. Optional.')}>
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

function GroupDetail({ group, users, reload }: { group: GroupInfo; users: PublicUser[]; reload: () => Promise<void> }) {
  const [adding, setAdding] = useState(false);
  const [directory, setDirectory] = useState<string[]>(group.directory);
  useEffect(() => setDirectory(group.directory), [group]);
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
  const rename = async () => {
    const name = await promptDialog({ title: t('Rename the group'), label: t('Name'), value: group.name, confirm: t('Save') });
    if (name && name.trim() !== group.name) await patch({ name: name.trim() });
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
    <section className="ppl-detail">
      <header className="ppl-head">
        <span className="ppl-av big sq">{initial(group.name)}</span>
        <div className="ppl-who">
          <h2>{group.name}</h2>
          <span className="st-muted">{tn(members.length, '{n} member', '{n} members')}</span>
        </div>
        <span className="st-spacer" />
        <button type="button" className="st-btn ghost" onClick={() => void rename()}>
          <Pencil size={14} /> {t('Rename')}
        </button>
        <button type="button" className="st-icon-btn ghost danger" title={t('Delete the group')} aria-label={t('Delete the group')} onClick={() => void remove()}>
          <Trash2 size={15} />
        </button>
      </header>
      <div className="ppl-body">
        <div className="ppl-block">
          <h3>
            {t('Members')} <span className="ppl-count">{members.length}</span>
            <span className="st-spacer" />
            <button type="button" className="st-btn" onClick={() => setAdding(true)}>
              <UserPlus size={14} /> {t('Add members')}
            </button>
          </h3>
          {members.length === 0 ? (
            <div className="ppl-none">
              <span className="st-muted">{t('No member yet.')}</span>
            </div>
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
                    {u.admin && <Badge tone="accent">{t('Administrator')}</Badge>}
                    {u.disabled && <Badge tone="bad">{t('Disabled')}</Badge>}
                  </span>
                  {u.sso ? (
                    <Badge>{t('Directory')}</Badge>
                  ) : (
                    <button type="button" className="st-icon-btn ghost" title={t('Take out of the group')} aria-label={t('Take {name} out of the group', { name: u.displayName })} onClick={() => void removeMember(u)}>
                      <UserMinus size={15} />
                    </button>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
        <div className="ppl-block">
          <h3>
            {t('Directory groups')}
            <span className="st-spacer" />
            {dirChanged && (
              <>
                <button type="button" className="st-btn ghost" onClick={() => setDirectory(group.directory)}>
                  {t('Cancel')}
                </button>
                <button type="button" className="st-btn primary" onClick={() => void patch({ directory })}>
                  {t('Save')}
                </button>
              </>
            )}
          </h3>
          <p className="st-muted ppl-note">{t('The directory accounts in these groups join this one when they sign in.')}</p>
          <TagInput value={directory} onChange={setDirectory} placeholder="/Realisateurs" />
        </div>
      </div>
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
    </section>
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

  if (!groups || !users) return null;
  const group = groups.find((g) => g.id === sel) ?? shown[0] ?? groups[0];
  return (
    <>
      <PageHead title={t('Groups')} sub={tn(groups.length, '{n} group', '{n} groups')}>
        <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
          <Plus size={14} /> {t('New group')}
        </button>
      </PageHead>
      {groups.length === 0 ? (
        <div className="core-empty">
          <Empty icon={UsersRound} text={t('No group yet')}>
            <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
              <Plus size={14} /> {t('New group')}
            </button>
          </Empty>
        </div>
      ) : (
        <div className="ppl">
          <nav className="ppl-list" aria-label={t('Groups')}>
            <label className="st-search ppl-search">
              <Search size={14} />
              <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
            </label>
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
