// Réglages › Accès › Annuaire : la connexion par l'annuaire de l'entreprise (OpenID Connect), puis qui
// elle laisse entrer : administrateurs, domaines, groupes, comptes locaux ; en bento.
import { useEffect, useState } from 'react';
import { AtSign, Copy, KeyRound, LockKeyhole, Send, ShieldCheck, Users as UsersIcon } from 'lucide-react';
import { Dot, Dropdown, Field, SaveBar, Segmented, Switch, t, tn, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { TagInput } from './TagInput';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';

type LocalAccounts = 'none' | 'adminOnly' | 'all';

interface Sso {
  enabled: boolean;
  provider: string;
  issuer: string;
  clientId: string;
  clientSecret: string;
  groupsClaim: string;
  adminGroups: string[];
  allowAny: boolean;
  localAccounts: LocalAccounts;
  domains: string[];
}

interface SsoAnswer {
  sso: Sso;
  redirectUri: string;
  buttonName: string;
}

const PROVIDERS = [
  { value: 'entra', label: 'Microsoft Entra' },
  { value: 'okta', label: 'Okta' },
  { value: 'keycloak', label: 'Keycloak' },
  { value: 'google', label: 'Google' },
  { value: 'other', label: 'Other' },
];

export function Directory() {
  const [saved, setSaved] = useState<SsoAnswer | null>(null);
  const [sso, setSso] = useState<Sso | null>(null);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);

  useEffect(() => {
    api<SsoAnswer>('GET', '/api/sso')
      .then((a) => {
        setSaved(a);
        setSso(a.sso);
      })
      .catch((e) => toast(friendly(e), 'error'));
  }, []);
  const icon = <KeyRound size={26} />;
  if (!saved || !sso) return <PageHero icon={icon} title={t('Directory')} />;

  const set = <K extends keyof Sso>(k: K, v: Sso[K]) => setSso({ ...sso, [k]: v });
  const dirty = JSON.stringify(sso) !== JSON.stringify(saved.sso);
  const save = async () => {
    setSaving(true);
    try {
      const a = await api<SsoAnswer>('PUT', '/api/sso', sso);
      setSaved(a);
      setSso(a.sso);
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  const test = async () => {
    setTesting(true);
    try {
      const r = await api<{ issuer: string; keys: number }>('POST', '/api/sso/test', { issuer: sso.issuer });
      toast(`${t('{issuer} answers', { issuer: r.issuer })} · ${tn(r.keys, '{n} key', '{n} keys')}`);
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setTesting(false);
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(saved.redirectUri);
      toast(t('Copied'));
    } catch {
      /* le champ reste sélectionnable */
    }
  };

  return (
    <>
      <PageHero
        icon={icon}
        title={t('Directory')}
        actions={
          <button type="button" className="st-btn primary" disabled={!sso.issuer.trim() || testing} onClick={() => void test()}>
            <Send size={14} /> {t('Test')}
          </button>
        }
      />
      <Bento>
        <Tile
          icon={<KeyRound size={15} />}
          title="OpenID Connect"
          span={4}
          right={
            <>
              <span className="mon-state">
                <Dot tone={saved.sso.enabled ? 'ok' : undefined} />
                {saved.sso.enabled ? t('Enabled') : t('Off')}
              </span>
              <Switch checked={sso.enabled} onChange={(v) => set('enabled', v)} title={t('Sign in with the directory')} />
            </>
          }
        >
          <div className="dir-oidc">
            <Field label={t('Provider')} group>
              <Dropdown value={sso.provider} onChange={(v) => set('provider', v)} options={PROVIDERS.map((p) => ({ ...p, label: p.value === 'other' ? t('Other') : p.label }))} />
            </Field>
            <Field label={t('Issuer')} className="dir-2">
              <input className="st-mono" value={sso.issuer} placeholder="https://" spellCheck={false} onChange={(e) => set('issuer', e.target.value)} />
            </Field>
            <Field label={t('Client id')}>
              <input className="st-mono" value={sso.clientId} spellCheck={false} onChange={(e) => set('clientId', e.target.value)} />
            </Field>
            <Field label={t('Client secret')}>
              <input type="password" value={sso.clientSecret} autoComplete="off" onChange={(e) => set('clientSecret', e.target.value)} />
            </Field>
            <Field label={t('Redirect address')} group className="dir-3">
              <div className="core-copy">
                <input className="st-mono" value={saved.redirectUri} readOnly aria-label={t('Redirect address')} />
                <button type="button" className="st-btn" onClick={() => void copy()}>
                  <Copy size={14} /> {t('Copy')}
                </button>
              </div>
            </Field>
          </div>
        </Tile>
        <Tile icon={<ShieldCheck size={15} />} title={t('Administrators')}>
          <Field label={t('Directory groups')} group>
            <TagInput value={sso.adminGroups} onChange={(v) => set('adminGroups', v)} placeholder="/it-admins" />
          </Field>
        </Tile>
        <Tile icon={<AtSign size={15} />} title={t('Domains')}>
          <Field label={t('Allowed e-mail')} group>
            <TagInput value={sso.domains} onChange={(v) => set('domains', v)} placeholder="exemple.fr" />
          </Field>
        </Tile>
        <Tile icon={<UsersIcon size={15} />} title={t('Groups')}>
          <Field label={t('Groups claim')}>
            <input className="st-mono" value={sso.groupsClaim} spellCheck={false} onChange={(e) => set('groupsClaim', e.target.value)} />
          </Field>
          <Switch checked={sso.allowAny} onChange={(v) => set('allowAny', v)} label={t('Accept accounts in no known group')} />
        </Tile>
        <Tile icon={<LockKeyhole size={15} />} title={t('Local accounts')}>
          <Segmented<LocalAccounts>
            value={sso.localAccounts}
            onChange={(v) => set('localAccounts', v)}
            options={[
              { value: 'none', label: t('None') },
              { value: 'adminOnly', label: t('Administrators') },
              { value: 'all', label: t('All') },
            ]}
            className="dir-seg"
          />
        </Tile>
      </Bento>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setSso(saved.sso)} />
    </>
  );
}
