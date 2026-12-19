// Les droits d'un plugin, et les serveurs de stockage où il envoie. Tout s'applique aussitôt (montré
// tout de suite, remis comme avant si refusé) et suit les changements faits ailleurs.
// - Droits : les groupes du Core à gauche, avec l'accès à l'appli à côté de leur nom ; les droits du
//   groupe choisi à droite (ceux que l'appli déclare, par rubrique ; l'accès d'une rubrique est son
//   interrupteur, ou implicite quand il n'y en a qu'une).
// - Envois (dans son onglet Stockage) : les serveurs de stockage où il envoie. Toutes les applis
//   voient toutes les sources ; un plugin prend ses sorties dans son onglet Sorties.
import { useMemo, useState } from 'react';
import { Copy, HardDrive, Users } from 'lucide-react';
import { Checkbox, Dropdown, Empty, Switch, t, toast, Table } from '@strata/ui';
import { api, revOf } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';
import { useConf, type AppConf, type ConfView, type RightDecl } from './AppSettings';
import { appIcon, plainName } from '../icons';
import { Tile } from './Bento';

type Reload = () => Promise<ConfView | void>;

/**
 * Les réglages de l'appli, changés aussitôt : relus, changés, envoyés. Le changement se voit tout de
 * suite ; les interrupteurs sont bloqués pendant l'envoi ; refusé, tout revient comme avant.
 */
function useConfApply(id: string, view: ConfView, reload: Reload) {
  const [over, setOver] = useState<AppConf | null>(null);
  const [busy, setBusy] = useState(false);
  const conf = over ?? view.conf;
  const apply = async (fn: (c: AppConf) => AppConf) => {
    setOver(fn(structuredClone(conf)));
    setBusy(true);
    try {
      const fresh = await reload();
      const base = fresh ? fresh.conf : view.conf;
      await api('PUT', `/api/apps/${id}/conf`, fn(structuredClone(base)), { rev: revOf(`/api/apps/${id}/conf`) });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
      await reload();
    }
    setOver(null);
    setBusy(false);
  };
  return { conf, busy, apply };
}

/** Qui voit l'appli : tous les groupes (liste vide, sans `restricted`) sauf ceux de `denied` (créés
 * après coup), ou ceux de `visible`. */
export function seesOf(conf: AppConf) {
  return (g: string) => (!conf.restricted && conf.visible.length === 0 && !(conf.denied ?? []).includes(g)) || conf.visible.includes(g);
}
export function withSees(c: AppConf, groups: string[], g: string, on: boolean): AppConf {
  const sees = seesOf(c);
  const cur = groups.filter(sees);
  const next = on ? [...new Set([...cur, g])] : cur.filter((x) => x !== g);
  // Tous les groupes : tout le monde (les comptes sans groupe aussi). Sinon l'accès est limité à
  // ceux cochés, même aucun : les administrateurs seuls.
  const { restricted: _, denied: _d, ...rest } = c;
  return next.length === groups.length ? { ...rest, visible: [] } : { ...rest, visible: next, restricted: true };
}

/** La liste des groupes (à gauche) : l'accès à côté du nom ; les administrateurs, toujours. */
function GroupList({ groups, sel, onSel, note, sees, setSees, busy }: {
  groups: { id: string; name: string }[];
  sel: string;
  onSel?: (id: string) => void;
  note: (id: string) => React.ReactNode;
  sees: (id: string) => boolean;
  setSees: (id: string, on: boolean) => void;
  busy: boolean;
}) {
  return (
    <nav className="acc-groups" aria-label={t('Groups')}>
      <div className="acc-group fixed" aria-disabled="true">
        <span className="acc-group-av">A</span>
        <span className="acc-group-txt">
          <b>{t('Administrators')}</b>
          <small>{t('Everything')}</small>
        </span>
        <span className="acc-group-always">{t('Always')}</span>
      </div>
      {groups.map((g) => {
        const on = sees(g.id);
        return (
          <div
            key={g.id}
            role={onSel ? 'button' : undefined}
            tabIndex={onSel ? 0 : undefined}
            className={`acc-group${g.id === sel ? ' on' : ''}${on ? '' : ' noacc'}${onSel ? '' : ' plain'}`}
            onClick={() => onSel?.(g.id)}
            onKeyDown={(e) => e.key === 'Enter' && onSel?.(g.id)}
          >
            <span className="acc-group-av">{g.name.slice(0, 1).toUpperCase()}</span>
            <span className="acc-group-txt">
              <b>{g.name}</b>
              <small>{on ? note(g.id) : t('No access')}</small>
            </span>
            <span onClick={(e) => e.stopPropagation()}>
              <Switch checked={on} disabled={busy} title={t('Access')} onChange={(v) => setSees(g.id, v)} />
            </span>
          </div>
        );
      })}
    </nav>
  );
}

function NoGroups() {
  return (
    <section className="st-card">
      <Empty icon={Users} text={t('No group yet')}>
        <button type="button" className="st-btn small" onClick={() => navigate('/reglages/groupes')}>
          {t('Groups')}
        </button>
      </Empty>
    </section>
  );
}

// ---------- Droits ----------

/** Le droit d'accès d'une rubrique : `<x>.access` (ou `access`), ou nommé « Accès » (comme le Core). */
export function isAccess(r: RightDecl): boolean {
  return r.id === 'access' || r.id.endsWith('.access') || ['accès', 'access'].includes(r.name.trim().toLowerCase());
}

/**
 * Les rubriques de l'appli, à l'écran. Une seule : ni en-tête ni droit d'accès (il suit l'accès du
 * groupe à l'appli, donné par le Core). Plusieurs : l'interrupteur de l'en-tête est l'accès à la
 * rubrique (sans droit d'accès : tous ses droits).
 */
export function rubricsOf(rights: RightDecl[]) {
  const out: { name: string; access?: RightDecl; list: RightDecl[] }[] = [];
  for (const r of rights) {
    const name = r.group ?? '';
    let g = out.find((x) => x.name === name);
    if (!g) out.push((g = { name, list: [] }));
    if (isAccess(r) && !g.access) g.access = r;
    else g.list.push(r);
  }
  return out;
}

export function RightsPage({ id, view, reload }: { id: string; appName: string; view: ConfView; reload: Reload }) {
  const { conf, busy, apply } = useConfApply(id, view, reload);
  const rights = view.manifest.rights ?? [];
  const defaults = rights.filter((r) => r.default).map((r) => r.id);
  const [sel, setSel] = useState(view.groups[0]?.id ?? '');
  const sees = seesOf(conf);
  const setSees = (g: string, on: boolean) => void apply((c) => withSees(c, view.groups.map((x) => x.id), g, on));
  const given = (g: string) => conf.rights[g] ?? defaults;
  const setGiven = (g: string, list: string[]) => void apply((c) => ({ ...c, rights: { ...c.rights, [g]: [...new Set(list)] } }));
  const rubrics = useMemo(() => rubricsOf(rights), [rights]);
  const single = rubrics.length === 1;
  // Ceux réglés ici (une seule rubrique : sans son accès).
  const shown = single ? rubrics[0].list : rights;
  if (view.groups.length === 0) return <NoGroups />;
  const list = (onSel?: (g: string) => void, selId = '') => (
    <GroupList
      groups={view.groups}
      sel={selId}
      onSel={onSel}
      busy={busy}
      sees={sees}
      setSees={setSees}
      note={(g) => (shown.length ? `${given(g).filter((r) => shown.some((x) => x.id === r)).length} / ${shown.length}` : '')}
    />
  );
  // Sans droits réglables : l'accès seul.
  if (shown.length === 0) return <div className="acc acc-solo">{list()}</div>;
  const group = view.groups.find((g) => g.id === sel) ?? view.groups[0];
  const mine = given(group.id);
  const others = view.groups.filter((g) => g.id !== group.id);
  const off = !sees(group.id) || busy;
  const line = (r: RightDecl, closed = false) => (
    <label key={r.id} className={`acc-line${closed ? ' off' : ''}`}>
      <span>{r.name}</span>
      <Switch checked={mine.includes(r.id)} disabled={off || closed} onChange={(on) => setGiven(group.id, on ? [...mine, r.id] : mine.filter((x) => x !== r.id))} />
    </label>
  );
  return (
    <div className="acc">
      {list(setSel, group.id)}
      <section className="acc-detail">
        <header className="acc-head">
          <h2>{group.name}</h2>
          <span className="st-spacer" />
          <button type="button" className="st-btn small" disabled={off} onClick={() => setGiven(group.id, rights.map((r) => r.id))}>
            {t('All')}
          </button>
          <button type="button" className="st-btn small" disabled={off} onClick={() => setGiven(group.id, [])}>
            {t('None')}
          </button>
          {others.length > 0 && (
            <Dropdown<string>
              className="acc-copy"
              value=""
              disabled={off}
              placeholder={t('Copy from…')}
              options={others.map((g) => ({ value: g.id, label: g.name, icon: <Copy size={13} /> }))}
              onChange={(from) => setGiven(group.id, given(from))}
            />
          )}
        </header>
        <div className={`acc-rubrics${sees(group.id) ? '' : ' dim'}`}>
          {single ? (
            <div className="acc-rubric">{shown.map((r) => line(r))}</div>
          ) : (
            rubrics.map((rb) => {
              const acc = rb.access;
              const open = !acc || mine.includes(acc.id);
              const all = rb.list.every((r) => mine.includes(r.id));
              return (
                <div key={rb.name || '-'} className="acc-rubric">
                  <div className="acc-rubric-head">
                    <b>{rb.name || t('Rights')}</b>
                    <span className="st-spacer" />
                    {acc ? (
                      <Switch checked={open} disabled={off} title={t('Access')} onChange={(on) => setGiven(group.id, on ? [...mine, acc.id] : mine.filter((x) => x !== acc.id))} />
                    ) : (
                      <Switch
                        checked={all}
                        disabled={off}
                        title={t('All')}
                        onChange={(on) => setGiven(group.id, on ? [...mine, ...rb.list.map((r) => r.id)] : mine.filter((x) => !rb.list.some((r) => r.id === x)))}
                      />
                    )}
                  </div>
                  {rb.list.map((r) => line(r, !open))}
                </div>
              );
            })
          )}
        </div>
      </section>
    </div>
  );
}

// ---------- Envois (onglet Stockage) ----------

/** Les serveurs de stockage où elle peut envoyer (l'onglet Stockage, quand elle en déclare). */
export function SendsCard({ id, appName, view, reload }: { id: string; appName: string; view: ConfView; reload: Reload }) {
  const { conf, busy, apply } = useConfApply(id, view, reload);
  return (
    <Tile icon={<HardDrive size={15} />} title={view.manifest.sends?.name ?? t('Storage servers')} flush>
      {view.servers.length === 0 ? (
        <Empty icon={HardDrive} text={t('No storage server yet: add one in Storage servers.')} />
      ) : (
        <div className="acc-wrap">
          <Table className="acc-tbl">
            <thead>
              <tr>
                <th>{t('Server')}</th>
                <th className="l">{t('Address')}</th>
                <th>{appName}</th>
              </tr>
            </thead>
            <tbody>
              {view.servers.map((s) => (
                <tr key={s.id}>
                  <td>
                    <span className="acc-srcname">
                      <span className="acc-ico">
                        <HardDrive size={15} />
                      </span>
                      <b>{s.name}</b>
                    </span>
                  </td>
                  <td className="l st-mono st-muted acc-addr" title={s.address}>
                    {s.address}
                  </td>
                  <td>
                    <Switch
                      checked={conf.sends.includes(s.id)}
                      disabled={busy}
                      onChange={(on) => void apply((c) => ({ ...c, sends: on ? [...new Set([...c.sends, s.id])] : c.sends.filter((x) => x !== s.id) }))}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </Table>
        </div>
      )}
    </Tile>
  );
}

// ---------- Les droits d'un groupe, depuis le groupe ----------

/** Accès › Groupes : pour un groupe, chaque plugin (son accès, puis ses droits), réglés ici aussitôt
 * comme dans l'onglet Droits du plugin. */
export function GroupPlugins({ group, apps }: { group: string; apps: { id: string; name: string; icon?: string }[] }) {
  if (!apps.length) return <div className="ppl-empty st-muted">{t('No plugin installed')}</div>;
  return (
    <div className="acc-gp">
      {apps.map((a) => (
        <GroupPlugin key={a.id} group={group} app={a} />
      ))}
    </div>
  );
}

function GroupPlugin({ group, app }: { group: string; app: { id: string; name: string; icon?: string } }) {
  const { view, reload } = useConf(app.id);
  if (!view) return null;
  return <GroupPluginBody group={group} app={app} view={view} reload={reload} />;
}

function GroupPluginBody({ group, app, view, reload }: { group: string; app: { id: string; name: string; icon?: string }; view: ConfView; reload: Reload }) {
  const { conf, busy, apply } = useConfApply(app.id, view, reload);
  const rights = view.manifest.rights ?? [];
  const defaults = rights.filter((r) => r.default).map((r) => r.id);
  const on = seesOf(conf)(group);
  const mine = conf.rights[group] ?? defaults;
  const rubrics = rubricsOf(rights);
  const single = rubrics.length === 1;
  const shown = single ? rubrics[0].list : rights;
  const Icon = appIcon(app.icon ?? '');
  const setGiven = (list: string[]) => void apply((c) => ({ ...c, rights: { ...c.rights, [group]: [...new Set(list)] } }));
  return (
    <div className={`acc-gp-app${on ? '' : ' off'}`}>
      <div className="acc-gp-head">
        <span className="core-app-icon">
          <Icon size={16} />
        </span>
        <b>{plainName(app.name)}</b>
        <span className="st-spacer" />
        <Switch checked={on} disabled={busy} title={t('Access')} onChange={(v) => void apply((c) => withSees(c, view.groups.map((x) => x.id), group, v))} />
      </div>
      {on && shown.length > 0 && (
        <div className="acc-gp-rights">
          {shown.map((r) => (
            <Checkbox key={r.id} checked={mine.includes(r.id)} disabled={busy} label={single || !r.group ? r.name : `${r.group} · ${r.name}`} onChange={(v) => setGiven(v ? [...mine, r.id] : mine.filter((x) => x !== r.id))} />
          ))}
        </div>
      )}
    </div>
  );
}
