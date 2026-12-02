// Réglages › Personnes › Utilisateurs : les comptes, en liste à gauche et la fiche du compte choisi à
// droite (comme l'onglet Accès d'une appli). Un compte se crée avec ses groupes ; sa fiche règle son
// nom, son rôle et ses groupes, son mot de passe, l'active ou le supprime.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { KeyRound, Search, ShieldCheck, Trash2, UserCheck, UserPlus, UserX, UsersRound } from 'lucide-react';
import { Badge, Empty, Field, FieldGrid, Modal, PageHead, SaveBar, Switch, confirmDialog, initial, promptDialog, t, tn, toast } from '@strata/ui';
import { api, useApp, type PublicUser } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';
import { useGroups, type GroupInfo } from './Groups';

/** Les groupes à cocher : une pastille par groupe, cochée s'il en est. */
export function GroupPicker({ groups, value, onChange, disabled }: { groups: GroupInfo[]; value: string[]; onChange: (v: string[]) => void; disabled?: boolean }) {
  if (groups.length === 0) {
    return (
      <div className="ppl-none">
        <span className="st-muted">{t('No group yet')}</span>
        <button type="button" className="st-btn ghost" onClick={() => navigate('/reglages/groupes')}>
          <UsersRound size={14} /> {t('Groups')}
        </button>
      </div>
    );
  }
  return (
    <div className="ppl-chips">
      {groups.map((g) => {
        const on = value.includes(g.id);
        return (
          <button
            key={g.id}
            type="button"
            className={`ppl-chip${on ? ' on' : ''}`}
            aria-pressed={on}
            disabled={disabled}
            onClick={() => onChange(on ? value.filter((x) => x !== g.id) : [...value, g.id])}
          >
            <span className="ppl-av sq">{initial(g.name)}</span>
            <span>
              <b>{g.name}</b>
              <small>{tn(g.members, '{n} member', '{n} members')}</small>
            </span>
          </button>
        );
      })}
    </div>
  );
}

/** Ce qui distingue un compte : administrateur, annuaire, désactivé. */
function UserBadges({ u }: { u: PublicUser }) {
  return (
    <>
      {u.admin && <Badge tone="accent">{t('Administrator')}</Badge>}
      {u.sso && <Badge>{t('Directory')}</Badge>}
      {u.disabled && <Badge tone="bad">{t('Disabled')}</Badge>}
    </>
  );
}

function NewUser({ groups, onClose, onCreated }: { groups: GroupInfo[]; onClose: () => void; onCreated: (u: PublicUser) => void }) {
  const [username, setUsername] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [password, setPassword] = useState('');
  const [repeat, setRepeat] = useState('');
  const [admin, setAdmin] = useState(false);
  const [mine, setMine] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (password !== repeat) return toast(t('The passwords do not match.'), 'error');
    setBusy(true);
    try {
      onCreated(await api<PublicUser>('POST', '/api/users', { username: username.trim(), displayName: displayName.trim(), password, admin, groups: mine }));
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  const empty = !username.trim() || !password || !repeat;
  return (
    <Modal
      wide
      title={t('New user')}
      icon={<UserPlus size={16} />}
      onClose={onClose}
      onSubmit={() => void submit()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={empty || busy}>
            <UserPlus size={14} /> {t('Create')}
          </button>
        </>
      }
    >
      <FieldGrid two>
        <Field label={t('User name')}>
          <input value={username} autoComplete="off" autoCapitalize="none" spellCheck={false} onChange={(e) => setUsername(e.target.value)} />
        </Field>
        <Field label={t('Display name')}>
          <input value={displayName} placeholder={t('Optional')} onChange={(e) => setDisplayName(e.target.value)} />
        </Field>
        <Field label={t('Password')}>
          <input type="password" value={password} autoComplete="new-password" onChange={(e) => setPassword(e.target.value)} />
        </Field>
        <Field label={t('Repeat the password')} hint={t('At least 8 characters.')}>
          <input type="password" value={repeat} autoComplete="new-password" onChange={(e) => setRepeat(e.target.value)} />
        </Field>
      </FieldGrid>
      <Field label={t('Role')} group hint={t('An administrator has every right, in the Core and in each app.')}>
        <Switch checked={admin} onChange={setAdmin} label={t('Server administrator')} />
      </Field>
      <Field label={t('Groups')} group hint={t('Its groups give it its rights and its access in the apps.')}>
        <GroupPicker groups={groups} value={mine} onChange={setMine} />
      </Field>
    </Modal>
  );
}

/** La fiche d'un compte : ce qui se règle d'un coup (nom, rôle, groupes), puis les actions. */
function UserDetail({ user, self, groups, reload }: { user: PublicUser; self: boolean; groups: GroupInfo[]; reload: () => Promise<void> }) {
  const [displayName, setDisplayName] = useState(user.displayName);
  const [admin, setAdmin] = useState(user.admin);
  const [mine, setMine] = useState<string[]>(user.groups);
  const [saving, setSaving] = useState(false);
  const dirty = displayName !== user.displayName || admin !== user.admin || [...mine].sort().join() !== [...user.groups].sort().join();
  const discard = () => {
    setDisplayName(user.displayName);
    setAdmin(user.admin);
    setMine(user.groups);
  };
  useEffect(discard, [user]); // eslint-disable-line react-hooks/exhaustive-deps
  const save = async () => {
    setSaving(true);
    try {
      // Les groupes d'un compte de l'annuaire viennent de l'annuaire, à chaque connexion.
      await api('PATCH', `/api/users/${user.id}`, user.sso ? { displayName, admin } : { displayName, admin, groups: mine });
      await reload();
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  const setDisabled = async (disabled: boolean) => {
    try {
      await api('PATCH', `/api/users/${user.id}`, { disabled });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const changePassword = async () => {
    const password = await promptDialog({ title: t('Change the password'), message: user.displayName, label: t('New password'), password: true, confirm: t('Save') });
    if (!password) return;
    try {
      await api('POST', `/api/users/${user.id}/password`, { password });
      toast(t('Password changed'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const remove = async () => {
    if (!(await confirmDialog({ title: t('Delete {name}?', { name: user.displayName }), message: user.username, confirm: t('Delete the account'), danger: true }))) return;
    try {
      await api('DELETE', `/api/users/${user.id}`);
      toast(t('{name} deleted', { name: user.displayName }));
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <section className="ppl-detail">
      <header className="ppl-head">
        <span className="ppl-av big">{initial(user.displayName)}</span>
        <div className="ppl-who">
          <h2>
            {user.displayName}
            {self && <small> · {t('you')}</small>}
          </h2>
          <span className="st-mono st-muted">{user.username}</span>
        </div>
        <span className="ppl-badges">
          <UserBadges u={user} />
        </span>
        <span className="st-spacer" />
        {!user.sso && (
          <button type="button" className="st-btn ghost" onClick={() => void changePassword()}>
            <KeyRound size={14} /> {t('Password')}
          </button>
        )}
        {user.disabled ? (
          <button type="button" className="st-btn ghost" onClick={() => void setDisabled(false)}>
            <UserCheck size={14} /> {t('Enable')}
          </button>
        ) : (
          <button type="button" className="st-btn ghost" disabled={self} title={self ? t('You cannot disable your own account') : undefined} onClick={() => void setDisabled(true)}>
            <UserX size={14} /> {t('Disable')}
          </button>
        )}
        <button type="button" className="st-icon-btn ghost danger" disabled={self} title={t('Delete the account')} aria-label={t('Delete the account')} onClick={() => void remove()}>
          <Trash2 size={15} />
        </button>
      </header>
      <div className="ppl-body">
        <div className="ppl-block">
          <h3>{t('Identity')}</h3>
          <FieldGrid two>
            <Field label={t('Display name')}>
              <input value={displayName} onChange={(e) => setDisplayName(e.target.value)} />
            </Field>
            <Field label={t('User name')}>
              <input value={user.username} readOnly />
            </Field>
          </FieldGrid>
        </div>
        <div className="ppl-block">
          <h3>{t('Role')}</h3>
          <div className="ppl-role">
            <ShieldCheck size={16} />
            <span>
              <b>{t('Server administrator')}</b>
              <small>{t('An administrator has every right, in the Core and in each app.')}</small>
            </span>
            <Switch checked={admin} disabled={self} title={self ? t('You cannot take away your own admin rights') : undefined} onChange={setAdmin} />
          </div>
        </div>
        <div className="ppl-block">
          <h3>
            {t('Groups')} <span className="ppl-count">{mine.length}</span>
          </h3>
          {user.sso && <p className="st-muted ppl-note">{t('The groups of a directory account come from the directory, at each sign-in.')}</p>}
          <GroupPicker groups={groups} value={mine} onChange={setMine} disabled={user.sso} />
        </div>
      </div>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={discard} />
    </section>
  );
}

export function Users() {
  const me = useApp((s) => s.auth?.user);
  const { groups, reload: reloadGroups } = useGroups();
  const [users, setUsers] = useState<PublicUser[] | null>(null);
  const [sel, setSel] = useState<string>('');
  const [q, setQ] = useState('');
  const [creating, setCreating] = useState(false);

  const reload = useCallback(async () => {
    try {
      setUsers((await api<{ users: PublicUser[] }>('GET', '/api/users')).users);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  }, []);
  useEffect(() => {
    void reload();
  }, [reload]);
  const refresh = async () => {
    await Promise.all([reload(), reloadGroups()]);
  };

  const shown = useMemo(() => {
    const words = q.trim().toLowerCase();
    return (users ?? []).filter((u) => !words || `${u.displayName} ${u.username} ${u.groupNames.join(' ')}`.toLowerCase().includes(words));
  }, [users, q]);
  if (!users) return null;
  const user = users.find((u) => u.id === sel) ?? shown[0] ?? users[0];
  const admins = users.filter((u) => u.admin).length;
  return (
    <>
      <PageHead title={t('Users')} sub={`${tn(users.length, '{n} user', '{n} users')} · ${tn(admins, '{n} administrator', '{n} administrators')}`}>
        <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
          <UserPlus size={14} /> {t('New user')}
        </button>
      </PageHead>
      <div className="ppl">
        <nav className="ppl-list" aria-label={t('Users')}>
          <label className="st-search ppl-search">
            <Search size={14} />
            <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
          </label>
          {shown.length === 0 && <div className="ppl-empty st-muted">{t('Nobody matches.')}</div>}
          {shown.map((u) => (
            <div key={u.id} role="button" tabIndex={0} className={`ppl-row${u.id === user?.id ? ' on' : ''}${u.disabled ? ' off' : ''}`} onClick={() => setSel(u.id)} onKeyDown={(e) => e.key === 'Enter' && setSel(u.id)}>
              <span className="ppl-av">{initial(u.displayName)}</span>
              <span className="ppl-txt">
                <b>{u.displayName}</b>
                <small>{u.groupNames.join(' · ') || u.username}</small>
              </span>
              <span className="ppl-badges">
                <UserBadges u={u} />
              </span>
            </div>
          ))}
        </nav>
        {user ? <UserDetail key={user.id} user={user} self={user.id === me?.id} groups={groups ?? []} reload={refresh} /> : <Empty icon={UsersRound} text={t('No user')} />}
      </div>
      {creating && (
        <NewUser
          groups={groups ?? []}
          onClose={() => setCreating(false)}
          onCreated={(u) => {
            setCreating(false);
            toast(t('{name} created', { name: u.displayName }));
            setSel(u.id);
            void refresh();
          }}
        />
      )}
    </>
  );
}
