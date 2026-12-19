// Réglages › Personnes › Utilisateurs : les comptes en liste à gauche ; à droite le compte choisi, en
// rubriques comme les profils (Compte, Sécurité, Groupes), et ses actions (le désactiver, le supprimer).
// Un compte se crée avec ses groupes.
import { useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { Check, KeyRound, Search, ShieldCheck, Trash2, UserCheck, UserPlus, UserX, UsersRound } from 'lucide-react';
import { Badge, Dot, Empty, Field, FieldGrid, Modal, Switch, initial, promptDialog, t, tn, toast, type FieldChange } from '@strata/ui';
import { ChLabel, RowTag } from '../changes/Marks';
import { api, useApp, type PublicUser } from '../api';
import { friendly } from '../errors';
import { usePending, usePendingStore } from '../changes/store';
import { useResource } from '../resource';
import { navigate } from '../router';
import { PeopleHero, useGroups, type GroupInfo } from './Groups';

/** Les groupes à cocher : une tuile par groupe, cochée s'il en est. */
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
    <div className="ppl-chips" title={disabled ? t('The groups of a directory account come from the directory, at each sign-in.') : undefined}>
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
            <span className="ppl-txt">
              <b>{g.name}</b>
              <small>{tn(g.members, '{n} member', '{n} members')}</small>
            </span>
            <span className={`core-chk${on ? ' on' : ''}`}>{on && <Check size={11} />}</span>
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
      {u.admin && (
        <span className="ppl-admin" title={t('Administrator')} aria-label={t('Administrator')}>
          <ShieldCheck size={15} />
        </span>
      )}
      {u.sso && <Badge>{t('Directory')}</Badge>}
      {u.disabled && (
        <span className="ppl-state">
          <Dot />
          {t('Disabled')}
        </span>
      )}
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
      size="m"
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
      <Field label={t('Role')} group>
        <Switch checked={admin} onChange={setAdmin} label={t('Server administrator')} />
      </Field>
      <Field label={t('Groups')} group>
        <GroupPicker groups={groups} value={mine} onChange={setMine} />
      </Field>
    </Modal>
  );
}

/** Une ligne d'une rubrique : le libellé, le réglage à droite (comme les profils et les droits). */
const line = (label: ReactNode, control: ReactNode, key?: string, changed?: FieldChange) => (
  <div key={key ?? String(label)} className={`acc-line acc-ctl${changed ? ' core-dirty' : ''}`}>
    <ChLabel label={label} changed={changed} />
    <div>{control}</div>
  </div>
);
const rubric = (title: string, lines: ReactNode, right?: ReactNode) => (
  <div className="acc-rubric">
    <div className="acc-rubric-head">
      <b>{title}</b>
      <span className="st-spacer" />
      {right}
    </div>
    {lines}
  </div>
);

/** Le compte choisi : ce qui s'enregistre d'un coup (nom, rôle, groupes), et ses actions. */
/** Le compte en attente : ce qui se change ici (nom, rôle, groupes, désactivé, supprimé). */
export type UserForm = { displayName: string; admin: boolean; disabled: boolean; groups: string[]; $delete?: boolean };
export const userForm = (u: PublicUser): UserForm => ({ displayName: u.displayName, admin: u.admin, disabled: u.disabled, groups: [...u.groups].sort() });

/** Le compte choisi : ses changements attendent l'enregistrement (en haut). */
function UserDetail({ user, self, groups }: { user: PublicUser; self: boolean; groups: GroupInfo[] }) {
  const base = useMemo(() => userForm(user), [user]);
  const d = usePending<UserForm>('user', user.id, base, user.displayName);
  const { displayName, admin, groups: mine, disabled } = d.view ?? base;
  const gone = !!d.view?.$delete;
  const mark = (k: string) => (d.changed(k) ? 'core-dirty' : undefined);
  const was = (k: string) => d.mark(k).changed;
  const setMine = (v: string[]) => d.set({ groups: [...v].sort() });
  const setDisabled = (v: boolean) => d.set({ disabled: v });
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
  const remove = () =>
    d.edit((x) => {
      if (gone) delete x.$delete;
      else x.$delete = true;
    });
  return (
    <section className="acc-detail">
      <header className="acc-head">
        <h2>
          {user.displayName}
          {self && <small className="ppl-you"> · {t('you')}</small>}
        </h2>
        {disabled && (
          <span className={`ppl-state ${mark('disabled') ?? ''}`}>
            <Dot />
            {t('Disabled')}
          </span>
        )}
        {gone && <span className="ppl-state core-dirty">{t('Deleted')}</span>}
        <span className="st-spacer" />
        {disabled ? (
          <button type="button" className="st-btn small" disabled={gone} onClick={() => setDisabled(false)}>
            <UserCheck size={13} /> {t('Enable')}
          </button>
        ) : (
          <button type="button" className="st-btn small" disabled={self || gone} title={self ? t('You cannot disable your own account') : undefined} onClick={() => setDisabled(true)}>
            <UserX size={13} /> {t('Disable')}
          </button>
        )}
        <button type="button" className={`st-btn small${gone ? ' on' : ' danger'}`} disabled={self} onClick={remove}>
          <Trash2 size={13} /> {gone ? t('Keep') : t('Delete')}
        </button>
      </header>
      <div className="acc-rubrics">
        {rubric(t('Account'), [
          <div key="name" className="acc-fld">
            <Field label={t('Display name')} changed={was('displayName')}>
              <input value={displayName} onChange={(e) => d.set({ displayName: e.target.value })} />
            </Field>
          </div>,
          line(t('User name'), <span className="st-mono st-muted">{user.username}</span>),
          line(t('Sign-in'), <span className="core-prof-pill">{user.sso ? t('Directory') : t('Local')}</span>),
        ])}
        {rubric(t('Security'), [
          line(
            t('Administrator'),
            <Switch checked={admin} disabled={self} title={self ? t('You cannot take away your own admin rights') : undefined} onChange={(v) => d.set({ admin: v })} />,
            undefined,
            was('admin'),
          ),
          !user.sso &&
            line(
              t('Password'),
              <button type="button" className="st-btn small" onClick={() => void changePassword()}>
                <KeyRound size={13} /> {t('Change')}
              </button>,
            ),
        ])}
        {rubric(
          t('Groups'),
          groups.length ? (
            groups.map((g) => {
              const on = mine.includes(g.id);
              const before = base.groups.includes(g.id);
              return (
                <label key={g.id} className={`acc-line${before !== on ? ' core-dirty' : ''}`} title={user.sso ? t('The groups of a directory account come from the directory, at each sign-in.') : undefined}>
                  <ChLabel label={g.name} changed={before !== on ? { old: before ? t('Yes') : t('No'), revert: () => setMine(before ? [...mine, g.id] : mine.filter((x) => x !== g.id)) } : undefined} />
                  <Switch checked={on} disabled={user.sso} onChange={(v) => setMine(v ? [...mine, g.id] : mine.filter((x) => x !== g.id))} />
                </label>
              );
            })
          ) : (
            line(
              <span className="st-muted">{t('No group yet')}</span>,
              <button type="button" className="st-btn small" onClick={() => navigate('/reglages/groupes')}>
                <UsersRound size={13} /> {t('Groups')}
              </button>,
              'none',
            )
          ),
          <Badge>{mine.length}</Badge>,
        )}
      </div>
    </section>
  );
}

export function Users() {
  const me = useApp((s) => s.auth?.user);
  const { groups, reload: reloadGroups } = useGroups();
  const res = useResource<{ users: PublicUser[] }>('/api/users', ['users', 'groups']);
  const users = res.data?.users ?? null;
  const [sel, setSel] = useState<string>('');
  const [q, setQ] = useState('');
  const [creating, setCreating] = useState(false);
  // Les changements d'un compte attendent l'enregistrement : on passe d'un compte à l'autre sans les perdre.
  const pick = (id: string) => setSel(id);
  const pending = usePendingStore((s) => s.list);
  const changedUser = (id: string) => pending.find((c) => c.kind === 'user' && c.key === id)?.edits;
  const refresh = async () => {
    await Promise.all([res.reload().catch(() => {}), reloadGroups()]);
  };

  const shown = useMemo(() => {
    const words = q.trim().toLowerCase();
    return (users ?? []).filter((u) => !words || `${u.displayName} ${u.username} ${u.groupNames.join(' ')}`.toLowerCase().includes(words));
  }, [users, q]);
  const newUser = (
    <button type="button" className="st-btn primary" onClick={() => setCreating(true)}>
      <UserPlus size={14} /> {t('New user')}
    </button>
  );
  if (!users) return <PeopleHero which="users" groups={groups?.length} actions={newUser} />;
  const user = users.find((u) => u.id === sel) ?? shown[0] ?? users[0];
  return (
    <>
      <PeopleHero which="users" users={users.length} groups={groups?.length} actions={newUser} />
      <div className="acc">
        <nav className="acc-groups" aria-label={t('Users')}>
          <label className="st-search acc-search">
            <Search size={14} />
            <input value={q} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setQ(e.target.value)} />
          </label>
          {shown.length === 0 && <div className="ppl-empty st-muted">{t('Nobody matches.')}</div>}
          {shown.map((u) => (
            <div
              key={u.id}
              role="button"
              tabIndex={0}
              className={`acc-group${u.id === user?.id ? ' on' : ''}${u.disabled ? ' noacc' : ''}`}
              onClick={() => u.id !== user?.id && pick(u.id)}
              onKeyDown={(e) => e.key === 'Enter' && u.id !== user?.id && pick(u.id)}
            >
              <span className="acc-group-av">{initial(u.displayName)}</span>
              <span className="acc-group-txt">
                <b>{u.displayName}</b>
                <small>{u.groupNames.join(' · ') || u.username}</small>
              </span>
              <RowTag edits={changedUser(u.id)} />
              <span className="ppl-badges">
                <UserBadges u={u} />
              </span>
            </div>
          ))}
        </nav>
        {user ? (
          <UserDetail
            key={user.id}
            user={user}
            self={user.id === me?.id}
            groups={groups ?? []}
          />
        ) : (
          <Empty icon={UsersRound} text={t('No user')} />
        )}
      </div>
      {creating && (
        <NewUser
          groups={groups ?? []}
          onClose={() => setCreating(false)}
          onCreated={(u) => {
            setCreating(false);
            setSel(u.id);
            void refresh();
          }}
        />
      )}
    </>
  );
}
