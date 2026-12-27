// Les droits d'un plugin, et les serveurs de fichiers où il lit et où il envoie. Les droits
// s'appliquent aussitôt (montrés tout de suite, remis comme avant si refusés) et suivent les
// changements faits ailleurs ; les serveurs attendent « Enregistrer » (changes/), comme le reste du Core.
// - Droits : les groupes du Core à gauche, avec l'accès à l'appli à côté de leur nom ; les droits du
//   groupe choisi à droite (ceux que l'appli déclare, par rubrique ; l'accès d'une rubrique est son
//   interrupteur, ou implicite quand il n'y en a qu'une).
// - Fichiers : les serveurs de fichiers où il lit (`[reads]`) et ceux où il envoie (`[sends]`), deux
//   listes. Toutes les applis voient toutes les sources ; un plugin prend ses sorties dans son onglet Flux.
import { useMemo, useState, type ReactNode } from 'react';
import { Copy, HardDrive, Users } from 'lucide-react';
import { ChangeTag, Dropdown, Empty, Switch, t, toast, Table } from '@strata/ui';
import { api, revOf } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';
import { usePending } from '../changes/store';
import { type AppConf, type ConfView, type RightDecl } from './AppSettings';
import { seesOf, withSees } from './groupRights';
import { rubricsOf } from './rubrics';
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

/** Les droits d'un groupe dans un plugin, par rubrique (aussi dans Accès › Groupes). `copy` : les
 * autres groupes, et leurs droits dans ce plugin. */
export function RightsDetail({ title, icon, rights, mine, off, dim, set, copy }: {
  title: string;
  icon?: ReactNode;
  rights: RightDecl[];
  mine: string[];
  off: boolean;
  dim: boolean;
  set: (list: string[]) => void;
  copy: { id: string; name: string; rights: string[] }[];
}) {
  const rubrics = useMemo(() => rubricsOf(rights), [rights]);
  const one = (id: string, on: boolean) => set(on ? [...mine, id] : mine.filter((x) => x !== id));
  const line = (r: RightDecl, closed = false) => (
    <label key={r.id} className={`acc-line${closed ? ' off' : ''}`}>
      <span>{r.name}</span>
      <Switch checked={mine.includes(r.id)} disabled={off || closed} onChange={(on) => one(r.id, on)} />
    </label>
  );
  return (
    <section className="acc-detail">
      <header className="acc-head">
        {icon}
        <h2>{title}</h2>
        <span className="st-spacer" />
        <button type="button" className="st-btn small" disabled={off} onClick={() => set(rights.map((r) => r.id))}>
          {t('All')}
        </button>
        <button type="button" className="st-btn small" disabled={off} onClick={() => set([])}>
          {t('None')}
        </button>
        {copy.length > 0 && (
          <Dropdown<string>
            className="acc-copy"
            value=""
            disabled={off}
            placeholder={t('Copy from…')}
            options={copy.map((g) => ({ value: g.id, label: g.name, icon: <Copy size={13} /> }))}
            onChange={(from) => set(copy.find((g) => g.id === from)?.rights ?? [])}
          />
        )}
      </header>
      <div className={`acc-rubrics${dim ? ' dim' : ''}`}>
        {rubrics.length === 1 ? (
          <div className="acc-rubric">{rubrics[0].list.map((r) => line(r))}</div>
        ) : (
          rubrics.map((rb) => {
            const acc = rb.access;
            const open = !acc || mine.includes(acc.id);
            const ids = rb.list.map((r) => r.id);
            const all = ids.every((r) => mine.includes(r));
            return (
              <div key={rb.name || '-'} className="acc-rubric">
                <div className="acc-rubric-head">
                  <b>{rb.name || t('Rights')}</b>
                  <span className="st-spacer" />
                  {acc ? (
                    <Switch checked={open} disabled={off} title={t('Access')} onChange={(on) => one(acc.id, on)} />
                  ) : (
                    <Switch checked={all} disabled={off} title={t('All')} onChange={(on) => set(on ? [...mine, ...ids] : mine.filter((x) => !ids.includes(x)))} />
                  )}
                </div>
                {rb.list.map((r) => line(r, !open))}
              </div>
            );
          })
        )}
      </div>
    </section>
  );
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
  return (
    <div className="acc">
      {list(setSel, group.id)}
      <RightsDetail
        title={group.name}
        rights={rights}
        mine={mine}
        off={off}
        dim={!sees(group.id)}
        set={(l) => setGiven(group.id, l)}
        copy={others.map((g) => ({ id: g.id, name: g.name, rights: given(g.id) }))}
      />
    </div>
  );
}

// ---------- Fichiers : lecture et envoi ----------

/** Les deux listes du plugin : les serveurs de fichiers où il lit (ce que ses lecteurs parcourent)
 * et ceux où il envoie (ses enregistrements, ses envois). En attente jusqu'à « Enregistrer ». */
export function FilesCard({ id, appName, view }: { id: string; appName: string; view: ConfView }) {
  const m = view.manifest;
  const server = useMemo(() => ({ reads: [...(view.conf.reads ?? view.conf.sends)].sort(), sends: [...view.conf.sends].sort() }), [view.conf.reads, view.conf.sends]);
  const p = usePending('app.files', id, server, appName);
  const cur = p.view ?? server;
  const flip = (list: 'reads' | 'sends', sid: string, on: boolean) =>
    p.edit((d) => {
      d[list] = on ? [...new Set([...d[list], sid])].sort() : d[list].filter((x) => x !== sid);
    });
  const cols: ['reads' | 'sends', string][] = [
    ...(m.reads ? [['reads', t('Read')] as ['reads', string]] : []),
    ...(m.sends ? [['sends', t('Sending')] as ['sends', string]] : []),
  ];
  return (
    <Tile icon={<HardDrive size={15} />} title={t('File servers')} flush>
      {view.servers.length === 0 ? (
        <Empty icon={HardDrive} text={t('No file server yet: add one in File servers.')} />
      ) : (
        <div className="acc-wrap">
          <Table className="acc-tbl">
            <thead>
              <tr>
                <th>{t('Server')}</th>
                <th className="l">{t('Address')}</th>
                {cols.map(([k, label]) => (
                  <th key={k} title={(k === 'reads' ? m.reads?.name : m.sends?.name) ?? undefined}>
                    {label}
                  </th>
                ))}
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
                      {cols.some(([k]) => cur[k].includes(s.id) !== server[k].includes(s.id)) && <ChangeTag kind="changed" />}
                    </span>
                  </td>
                  <td className="l st-mono st-muted acc-addr" title={s.address}>
                    {s.address}
                  </td>
                  {cols.map(([k, label]) => (
                    <td key={k}>
                      <Switch checked={cur[k].includes(s.id)} title={label} onChange={(on) => flip(k, s.id, on)} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </Table>
        </div>
      )}
    </Tile>
  );
}
