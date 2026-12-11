// Les droits et l'accès d'une appli, groupe par groupe : les groupes du Core à gauche, ce qu'a le
// groupe choisi à droite (plutôt qu'une grande grille droits × groupes).
// - Droits : ce que chaque groupe peut faire dans l'appli (les droits qu'elle déclare, par rubrique).
// - Accès : qui voit l'appli, les sources de chaque groupe ; puis, pour toute l'appli, les serveurs
//   de stockage et les destinations du Core qu'elle peut utiliser, et ses limites.
import { plainName } from '../icons';
import { useEffect, useMemo, useState } from 'react';
import { Cable, Cast, Cog, Copy, HardDrive, Lock, Radio, Users, Waves } from 'lucide-react';
import { Badge, Card, Dropdown, Empty, NumberField, SaveBar, Switch, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';
import { flowPath } from './FlowHead';
import { SourceLogo } from './SourceIdentity';
import type { AppConf, ConfView, RightDecl } from './AppSettings';

/** Le genre d'une source, en mots. */
function kindName(kind: string, key: string): string {
  if (key.startsWith('aes67/')) return 'AES67';
  return ({ sdi: 'SDI', '2110': 'ST 2110', ndi: 'NDI', stream: t('Network stream'), pattern: t('Test pattern'), audio: t('Sound'), mxl: 'MXL' } as Record<string, string>)[kind] ?? kind;
}

/** Les réglages de l'appli, gardés jusqu'à l'enregistrement. */
function useConfEdit(id: string, view: ConfView, reload: () => Promise<ConfView | void>) {
  const [conf, setConf] = useState<AppConf>(view.conf);
  const [saving, setSaving] = useState(false);
  useEffect(() => setConf(view.conf), [view]);
  const dirty = JSON.stringify(conf) !== JSON.stringify(view.conf);
  const save = async () => {
    setSaving(true);
    try {
      await api('PUT', `/api/apps/${id}/conf`, conf);
      await reload();
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  return { conf, setConf, dirty, saving, save, discard: () => setConf(view.conf) };
}

/** Les administrateurs, en tête de la liste des accès : ils voient toujours l'appli (ce n'est pas un
 * groupe qu'on règle), la ligne est grisée. */
function AdminsRow() {
  return (
    <div className="acc-group fixed" aria-disabled="true" title={t('Administrators always have access: they have everything.')}>
      <span className="acc-group-av">A</span>
      <span className="acc-group-txt">
        <b>{t('Administrators')}</b>
        <small>{t('Always')}</small>
      </span>
      <Switch checked disabled title={t('Administrators always have access: they have everything.')} onChange={() => {}} />
    </div>
  );
}

/** La liste des groupes (à gauche) : leur nom, ce qu'ils ont, le choisi. */
function GroupList({ groups, sel, onSel, note, side, admins }: { groups: { id: string; name: string }[]; sel: string; onSel: (id: string) => void; note: (id: string) => React.ReactNode; side?: (id: string) => React.ReactNode; admins?: boolean }) {
  return (
    <nav className="acc-groups" aria-label={t('Groups')}>
      {admins && <AdminsRow />}
      {groups.map((g) => (
        <div key={g.id} role="button" tabIndex={0} className={`acc-group${g.id === sel ? ' on' : ''}`} onClick={() => onSel(g.id)} onKeyDown={(e) => e.key === 'Enter' && onSel(g.id)}>
          <span className="acc-group-av">{g.name.slice(0, 1).toUpperCase()}</span>
          <span className="acc-group-txt">
            <b>{g.name}</b>
            <small>{note(g.id)}</small>
          </span>
          {side && <span onClick={(e) => e.stopPropagation()}>{side(g.id)}</span>}
        </div>
      ))}
    </nav>
  );
}

function NoGroups() {
  return (
    <Card title={t('No group yet')}>
      <p className="st-muted core-note">{t('Make groups in People › Groups, then give them rights and access here. Administrators have everything.')}</p>
      <button type="button" className="st-btn small" onClick={() => navigate('/reglages/groupes')}>
        <Users size={13} /> {t('Groups')}
      </button>
    </Card>
  );
}

// ---------- Droits ----------

export function RightsPage({ id, view, reload }: { id: string; appName: string; view: ConfView; reload: () => Promise<ConfView | void> }) {
  const e = useConfEdit(id, view, reload);
  const rights = view.manifest.rights ?? [];
  const defaults = rights.filter((r) => r.default).map((r) => r.id);
  const [sel, setSel] = useState(view.groups[0]?.id ?? '');
  const given = (g: string) => e.conf.rights[g] ?? defaults;
  const setGiven = (g: string, list: string[]) => e.setConf((c) => ({ ...c, rights: { ...c.rights, [g]: [...new Set(list)] } }));
  const rubrics = useMemo(() => {
    const out: { name: string; list: RightDecl[] }[] = [];
    for (const r of rights) {
      const name = r.group ?? '';
      const g = out.find((x) => x.name === name);
      if (g) g.list.push(r);
      else out.push({ name, list: [r] });
    }
    return out;
  }, [rights]);
  if (view.groups.length === 0) return <NoGroups />;
  const group = view.groups.find((g) => g.id === sel) ?? view.groups[0];
  const mine = given(group.id);
  const others = view.groups.filter((g) => g.id !== group.id);
  return (
    <>
      <div className="acc">
        <GroupList groups={view.groups} sel={group.id} onSel={setSel} note={(g) => t('{n} of {all} rights', { n: given(g).filter((r) => rights.some((x) => x.id === r)).length, all: rights.length })} />
        <section className="acc-detail">
          <header className="acc-head">
            <h2>{group.name}</h2>
            <span className="st-spacer" />
            <button type="button" className="st-btn small" onClick={() => setGiven(group.id, rights.map((r) => r.id))}>
              {t('All')}
            </button>
            <button type="button" className="st-btn small" onClick={() => setGiven(group.id, [])}>
              {t('None')}
            </button>
            {others.length > 0 && (
              <Dropdown<string>
                className="acc-copy"
                value=""
                placeholder={t('Copy from…')}
                options={others.map((g) => ({ value: g.id, label: g.name, icon: <Copy size={13} /> }))}
                onChange={(from) => setGiven(group.id, given(from))}
              />
            )}
          </header>
          <div className="acc-rubrics">
            {rubrics.map((rb) => {
              const all = rb.list.every((r) => mine.includes(r.id));
              return (
                <div key={rb.name || '-'} className="acc-rubric">
                  <div className="acc-rubric-head">
                    <b>{rb.name || t('Rights')}</b>
                    <span className="st-spacer" />
                    <Switch
                      checked={all}
                      label={t('All')}
                      onChange={(on) => setGiven(group.id, on ? [...mine, ...rb.list.map((r) => r.id)] : mine.filter((x) => !rb.list.some((r) => r.id === x)))}
                    />
                  </div>
                  {rb.list.map((r) => (
                    <label key={r.id} className="acc-line">
                      <span>{r.name}</span>
                      <Switch checked={mine.includes(r.id)} onChange={(on) => setGiven(group.id, on ? [...mine, r.id] : mine.filter((x) => x !== r.id))} />
                    </label>
                  ))}
                </div>
              );
            })}
          </div>
          <p className="st-muted acc-foot">{t('Administrators have every right.')}</p>
        </section>
      </div>
      <SaveBar dirty={e.dirty} saving={e.saving} onSave={() => void e.save()} onDiscard={e.discard} />
    </>
  );
}

// ---------- Accès ----------

interface Quota {
  allowed: string[];
  maxSources: number;
  maxCores: number;
}

/** Les sources de toute l'appli (`pick`) et ses plafonds (Core › Sources › quotas) : enregistrés à part. */
function AppSources({ id, appName, sources, pick }: { id: string; appName: string; sources: ConfView['sources']; pick: boolean }) {
  const [q, setQ] = useState<Quota | null>(null);
  const [first, setFirst] = useState<string>('');
  useEffect(() => {
    api<{ quotas: Record<string, Quota> }>('GET', '/api/sources/quotas')
      .then((r) => {
        const v: Quota = { ...{ allowed: [], maxSources: 0, maxCores: 0 }, ...(r.quotas[id] ?? {}) };
        // Sans choix des sources ici (elles sont par groupe) : pas de liste pour l'appli.
        if (!pick) v.allowed = [];
        setQ(v);
        setFirst(JSON.stringify(v));
      })
      .catch(() => setQ(null));
  }, [id, pick]);
  if (!q) return null;
  const save = async () => {
    try {
      await api('PUT', '/api/sources/quotas', { app: id, ...q });
      setFirst(JSON.stringify(q));
      toast(t('Saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const dirty = JSON.stringify(q) !== first;
  const all = q.allowed.length === 0;
  const has = (k: string) => all || q.allowed.includes(k);
  const toggle = (k: string, on: boolean) => {
    const cur = all ? sources.map((s) => s.key) : q.allowed;
    const next = on ? [...cur, k] : cur.filter((x) => x !== k);
    setQ({ ...q, allowed: next.length >= sources.length ? [] : next });
  };
  return (
    <Card
      title={pick ? t('Sources') : t('Limits')}
      actions={
        pick ? <Switch checked={all} label={t('All the sources')} onChange={(on) => setQ({ ...q, allowed: on ? [] : sources.slice(0, 1).map((s) => s.key) })} /> : undefined
      }
    >
      {pick &&
        (sources.length === 0 ? (
          <Empty text={t('No source on this server yet.')} />
        ) : (
          <>
            <div className="acc-sources">
              {sources.map((s) => {
                const on = has(s.key);
                return (
                  <button key={s.key} type="button" className={`acc-src${on ? ' on' : ''}`} aria-pressed={on} onClick={() => toggle(s.key, !on)}>
                    <SourceLogo s={{ label: s.label }} size={24} />
                    <span>
                      <b>{s.label}</b>
                      <small>{kindName(s.kind, s.key)}</small>
                    </span>
                  </button>
                );
              })}
            </div>
            <p className="st-muted acc-foot">{t('{app} sees only these sources, for everyone who uses it.', { app: appName })}</p>
          </>
        ))}
      <div className="acc-limits">
        <label>
          <span>{t('Sources read at once, at most')}</span>
          <NumberField value={q.maxSources} min={0} max={1000} onChange={(v) => setQ({ ...q, maxSources: Math.round(v) })} />
        </label>
        <label>
          <span>{t('Cores taken by {app}, at most', { app: appName })}</span>
          <NumberField value={q.maxCores} min={0} max={1024} step={0.5} precision={1} onChange={(v) => setQ({ ...q, maxCores: v })} />
        </label>
        <small className="st-muted">{t('0: no limit.')}</small>
        <span className="st-spacer" />
        <button type="button" className="st-btn small primary" disabled={!dirty} onClick={() => void save()}>
          {t('Save')}
        </button>
      </div>
    </Card>
  );
}

export function AccessTab({ id, appName, view, reload }: { id: string; appName: string; view: ConfView; reload: () => Promise<ConfView | void> }) {
  const e = useConfEdit(id, view, reload);
  const m = view.manifest;
  const { conf, setConf } = e;
  const scoped = !!m.scopes?.sources;
  const appSrc = !scoped && !!m.scopes?.app_sources;
  const [sel, setSel] = useState(view.groups[0]?.id ?? '');
  const everyone = !conf.restricted && conf.visible.length === 0;
  const sees = (g: string) => everyone || conf.visible.includes(g);
  const setSees = (g: string, on: boolean) =>
    setConf((c) => {
      const cur = !c.restricted && c.visible.length === 0 ? view.groups.map((x) => x.id) : c.visible;
      const next = on ? [...new Set([...cur, g])] : cur.filter((x) => x !== g);
      // Tous les groupes : tout le monde (les comptes sans groupe aussi). Sinon l'accès est limité à
      // ceux cochés, même aucun : les administrateurs seuls.
      const all = next.length === view.groups.length;
      const { restricted: _, ...rest } = c;
      return all ? { ...rest, visible: [] } : { ...rest, visible: next, restricted: true };
    });
  const allSources = (g: string) => !conf.sources[g] || conf.sources[g].includes('*');
  const hasSource = (g: string, key: string) => allSources(g) || conf.sources[g].includes(key);
  const setSource = (g: string, key: string, on: boolean) =>
    setConf((c) => {
      const cur = !c.sources[g] || c.sources[g].includes('*') ? view.sources.map((s) => s.key) : c.sources[g];
      const next = on ? [...cur, key] : cur.filter((x) => x !== key);
      return { ...c, sources: { ...c.sources, [g]: next.length >= view.sources.length ? ['*'] : next } };
    });
  const group = view.groups.find((g) => g.id === sel) ?? view.groups[0];
  const appWide = !!m.sends || !!m.outputs || scoped || appSrc;
  return (
    <>
      {view.groups.length === 0 ? (
        !everyone && <NoGroups />
      ) : scoped && group ? (
        <div className="acc">
          <GroupList
            groups={view.groups}
            sel={group.id}
            onSel={setSel}
            admins
            note={(g) => (!sees(g) ? t('No access') : allSources(g) ? t('All sources') : t('{n} sources', { n: conf.sources[g].length }))}
            side={(g) => <Switch checked={sees(g)} title={t('Sees the app')} onChange={(on) => setSees(g, on)} />}
          />
          <section className="acc-detail">
            <header className="acc-head">
              <h2>{group.name}</h2>
              <span className="st-spacer" />
              <Switch checked={allSources(group.id)} label={t('All the sources')} onChange={(on) => setConf((c) => ({ ...c, sources: { ...c.sources, [group.id]: on ? ['*'] : [] } }))} />
            </header>
            {!sees(group.id) && <p className="core-warn acc-warn">{t('This group does not see the app: its sources are kept for when it does.')}</p>}
            {view.sources.length === 0 ? (
              <Empty text={t('No source on this server yet.')} />
            ) : (
              <div className="acc-sources">
                {view.sources.map((s) => {
                  const on = hasSource(group.id, s.key);
                  return (
                    <button key={s.key} type="button" className={`acc-src${on ? ' on' : ''}`} aria-pressed={on} onClick={() => setSource(group.id, s.key, !on)}>
                      <SourceLogo s={{ label: s.label }} size={24} />
                      <span>
                        <b>{s.label}</b>
                        <small>{kindName(s.kind, s.key)}</small>
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
            <p className="st-muted acc-foot">{t('A new source goes to the groups that have all the sources.')}</p>
          </section>
        </div>
      ) : (
        <div className="acc acc-solo">
          <GroupList
            groups={view.groups}
            sel=""
            admins
            onSel={(g) => setSees(g, !sees(g))}
            note={(g) => (sees(g) ? t('Sees the app') : t('No access'))}
            side={(g) => <Switch checked={sees(g)} title={t('Sees the app')} onChange={(on) => setSees(g, on)} />}
          />
        </div>
      )}
      {appWide && <h3 className="acc-section">{t('For the whole app')}</h3>}
      {m.sends && (
        <Card
          icon={<HardDrive size={16} />}
          title={m.sends.name}
          actions={
            <button type="button" className="st-btn small ghost" onClick={() => navigate('/reglages/serveurs-stockage')}>
              <Cog size={13} /> {t('Storage servers')}
            </button>
          }
        >
          {view.servers.length === 0 ? (
            <Empty icon={HardDrive} text={t('No storage server yet: add one in Storage servers.')} />
          ) : (
            view.servers.map((s) => (
              <label key={s.id} className="acc-line">
                <span>
                  <span className="acc-name">
                    <b>{s.name}</b> <Badge>{s.kind.toUpperCase()}</Badge>
                  </span>
                  <small className="st-mono st-muted">{s.address}</small>
                </span>
                <Switch checked={conf.sends.includes(s.id)} onChange={(on) => setConf((c) => ({ ...c, sends: on ? [...c.sends, s.id] : c.sends.filter((x) => x !== s.id) }))} />
              </label>
            ))
          )}
        </Card>
      )}
      {m.outputs && (
        <Card
          icon={<Cast size={16} />}
          title={m.outputs.name || t('Destinations')}
          actions={
            <button type="button" className="st-btn small ghost" onClick={() => navigate(flowPath('ip', 'destinations'))}>
              <Cog size={13} /> {t('Destinations')}
            </button>
          }
        >
          {view.outputs.length === 0 ? (
            <Empty icon={Cast} text={t('No destination')} />
          ) : (
            view.outputs.map((o) => {
              // Une sortie NDI, SDI ou ST 2110 n'est pilotée que par une appli : prise par une autre, grisée.
              const kind: string = o.kind ?? 'stream';
              const other = kind !== 'stream' ? (o.heldBy ?? []).filter((h) => h.id !== id) : [];
              return (
                <label key={o.id} className={other.length ? 'acc-line off' : 'acc-line'} title={other.length ? t('Reserved for {app}', { app: other.map((h) => plainName(h.name)).join(', ') }) : undefined}>
                  <span className="acc-dest">
                    {kind === 'ndi' ? <Radio size={15} /> : kind === 'sdi' ? <Cable size={15} /> : kind === '2110' ? <Waves size={15} /> : <Cast size={15} />}
                    <b>{o.name}</b>
                    <small className="st-mono st-muted">{kind === 'ndi' ? 'NDI' : kind === 'sdi' ? t('SDI output') : kind === '2110' ? 'ST 2110' : o.url}</small>
                    {other.length > 0 && (
                      <Badge>
                        <Lock size={11} /> {t('Reserved for {app}', { app: other.map((h) => plainName(h.name)).join(', ') })}
                      </Badge>
                    )}
                  </span>
                  <Switch checked={(conf.outputs ?? []).includes(o.id)} disabled={other.length > 0} onChange={(on) => setConf((c) => ({ ...c, outputs: on ? [...(c.outputs ?? []), o.id] : (c.outputs ?? []).filter((x) => x !== o.id) }))} />
                </label>
              );
            })
          )}
        </Card>
      )}
      {(scoped || appSrc) && <AppSources id={id} appName={appName} sources={view.sources} pick={appSrc} />}
      <SaveBar dirty={e.dirty} saving={e.saving} onSave={() => void e.save()} onDiscard={e.discard} />
    </>
  );
}
