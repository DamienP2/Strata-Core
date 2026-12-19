// Maquette « audit UX » : Vue d'ensemble, Régies, MOS, Plugins (Bibliothèque, page d'un plugin),
// Surveillance (Alertes, Journal, Notifications) et Accès (Utilisateurs, Groupes, Annuaire).
import { useState, type ReactNode } from 'react';
import {
  ArrowRight,
  ArrowUpRight,
  Bell,
  Clapperboard,
  CloudOff,
  ExternalLink,
  HardDrive,
  KeyRound,
  LayoutDashboard,
  LayoutGrid,
  Mail,
  Newspaper,
  Plus,
  RefreshCw,
  ScrollText,
  Upload,
  UserRound,
  Users,
  Waypoints,
  Webhook,
} from 'lucide-react';
import { Card, ChangeTag, Dropdown, Empty, FieldGrid, Modal, Switch, TextInput, promptDialog, toast } from '@strata/ui';
import { appIcon } from '../src/icons';
import { PageHero } from '../src/settings/PageHero';
import { AlertRow, FlowState, Fold, Ico, Lnk, More, Pills, Setting } from './ux-shell';
import { ALERTS, DESTS, GROUPS, PLUGINS, RIGHTS, SOURCES, add, go, dstState, fullName, isNew, srcOf, srcState, useAdded, useCfg, useLive, useNav, usersOf, type PageId, type Plugin } from './ux-mock';

const m = (page: PageId, path: string, field: string) => ({
  page,
  path,
  field,
});
const yn = (v: unknown) => (v ? 'Oui' : 'Non');
function useTab(def: string) {
  const t = useNav((s) => s.go.tab);
  const [v, setV] = useState(t ?? def);
  return [v, setV] as const;
}

// ---------- Vue d'ensemble ----------
export function Overview() {
  const live = useLive();
  const badIn = SOURCES.filter((s) => ['warn', 'bad'].includes(srcState(live, s).tone)).length;
  const outs = DESTS.filter((d) => d.kind !== 'plugin');
  const badOut = outs.filter((d) => ['warn', 'bad'].includes(dstState(live, d).tone)).length;
  const kpi = (k: string, v: ReactNode, unit?: string) => (
    <div className="ux-kpi">
      <span>{k}</span>
      <b>
        {v}
        {unit && <small>{unit}</small>}
      </b>
    </div>
  );
  return (
    <>
      <PageHero icon={<LayoutDashboard size={26} />} title="Vue d'ensemble" />
      <div className="ux-kpis">
        {kpi('CPU', '34', '%')}
        {kpi('Mémoire', '52', '/ 128 Go')}
        {kpi('GPU', '22', '%')}
        {kpi('Réseau', '↓3,1 ↑2,4', 'Gb/s')}
      </div>
      <div className="ux-cols">
        <Card
          icon={<Bell size={16} />}
          title="Alertes en cours"
          actions={
            <button type="button" className="st-btn ghost small" onClick={() => go('alertes')}>
              Tout voir
            </button>
          }
        >
          <div style={{ margin: '-16px' }}>
            {ALERTS.slice(0, 4).map((a) => (
              <AlertRow key={a.id} a={a} />
            ))}
          </div>
        </Card>
        <div className="ux-stack">
          <Card icon={<Waypoints size={16} />} title="Flux">
            <div className="ux-kv" style={{ fontSize: 13 }}>
              <span>Entrées</span>
              <span>
                <Lnk to="entrees">
                  {SOURCES.length} · {badIn} en défaut
                </Lnk>
              </span>
              <span>Sorties</span>
              <span>
                <Lnk to="sorties">
                  {outs.length} · {badOut} en défaut
                </Lnk>
              </span>
            </div>
          </Card>
          <Card icon={<RefreshCw size={16} />} title="Mises à jour">
            <div className="ux-bar">
              <span className="st-badge accent">2 disponibles</span>
              <span className="st-spacer" />
              <Lnk to="maj">
                Mises à jour <ArrowRight size={12} />
              </Lnk>
            </div>
          </Card>
          <Card icon={<LayoutGrid size={16} />} title="Ce serveur">
            <div className="ux-kv">
              <span>Nom</span>
              <span>strata-01</span>
              <span>Version</span>
              <span>0.5.157</span>
              <span>Cluster</span>
              <span>Principal · 2 secondaires</span>
            </div>
          </Card>
        </div>
      </div>
    </>
  );
}

// ---------- Régies, MOS ----------
export function Regies() {
  return (
    <>
      <PageHero
        icon={<Clapperboard size={26} />}
        title="Régies"
        actions={
          <button type="button" className="st-btn primary">
            <Plus size={14} /> Nouvelle régie
          </button>
        }
      />
      <section className="st-card">
        {[
          {
            name: 'Régie A',
            plugins: ['livecut', 'graphics', 'air'],
            seats: 6,
          },
          { name: 'Régie B', plugins: ['livecut', 'air'], seats: 4 },
        ].map((r) => (
          <div key={r.name} className="ux-alert click">
            <span className="ux-ico">
              <Clapperboard size={14} />
            </span>
            <div>
              <b>{r.name}</b>
              <small>{r.seats} postes</small>
            </div>
            <div className="ux-links">
              {r.plugins.map((p) => (
                <Ico key={p} kind="plugin" plugin={p} />
              ))}
            </div>
          </div>
        ))}
      </section>
    </>
  );
}

export function Mos() {
  return (
    <>
      <PageHero icon={<Newspaper size={26} />} title="MOS" />
      <section className="st-card" style={{ minHeight: 240, display: 'flex' }}>
        <Empty icon={Newspaper} text="Aucune rédaction">
          <button type="button" className="st-btn primary">
            <Plus size={14} /> Nouvelle rédaction
          </button>
        </Empty>
      </section>
    </>
  );
}

// ---------- Plugins ----------
function Archive({ primary }: { primary?: boolean }) {
  return (
    <button type="button" className={`st-btn${primary ? ' primary' : ''}`} onClick={() => toast('Choisir une archive .tar.gz')}>
      <Upload size={14} /> Installer depuis une archive
    </button>
  );
}

export function Bibliotheque() {
  const [tab, setTab] = useTab('installes');
  return (
    <>
      <PageHero
        icon={<LayoutGrid size={26} />}
        title="Bibliothèque"
        actions={<Archive primary />}
        tabs={[
          { id: 'installes', label: 'Installés', count: PLUGINS.length },
          { id: 'catalogue', label: 'Catalogue' },
        ]}
        value={tab}
        onTab={setTab}
      />
      {tab === 'installes' ? (
        <section className="st-card">
          <div className="ux-scroll">
            <table className="ux-table">
              <tbody>
                {PLUGINS.map((p) => (
                  <tr key={p.id} className="click" onClick={() => go(`plugin/${p.id}` as PageId)}>
                    <td>
                      <div className="ux-name">
                        <Ico kind="plugin" plugin={p.id} />
                        <div>
                          <b>{p.name}</b>
                          <small>{p.version}</small>
                        </div>
                      </div>
                    </td>
                    <td>
                      <FlowState s={{ tone: 'ok', label: 'Lancé' }} />
                    </td>
                    <td>
                      {p.update && (
                        <Lnk to="maj">
                          <span className="st-badge accent">{p.update}</span>
                        </Lnk>
                      )}
                    </td>
                    <td className="act" onClick={(e) => e.stopPropagation()}>
                      <div className="ux-act">
                        <Switch checked={p.on} onChange={() => toast(`${p.name} arrêté`)} />
                        <More
                          items={[
                            {
                              label: 'Ouvrir',
                              icon: <ExternalLink size={14} />,
                              onClick: () => {},
                            },
                            {
                              label: 'Redémarrer',
                              icon: <RefreshCw size={14} />,
                              onClick: () => toast(`${p.name} redémarré`),
                            },
                            {
                              label: 'Journal',
                              icon: <ScrollText size={14} />,
                              onClick: () => go('journal'),
                            },
                            'sep',
                            {
                              label: 'Désinstaller',
                              danger: true,
                              onClick: () => {},
                            },
                          ]}
                        />
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      ) : (
        <section className="st-card" style={{ minHeight: 260, display: 'flex' }}>
          <Empty icon={CloudOff} text="Catalogue injoignable">
            <div className="ux-bar" style={{ justifyContent: 'center' }}>
              <button type="button" className="st-btn">
                <RefreshCw size={14} /> Réessayer
              </button>
              <Archive />
            </div>
          </Empty>
        </section>
      )}
    </>
  );
}

/** Les plugins et droits d'un groupe : la même ligne dans Groupes et dans Plugin › Accès. */
function RightsRow({ g, p, label }: { g: string; p: Plugin; label: ReactNode }) {
  const page: PageId = label === p.name ? 'groupes' : (`plugin/${p.id}` as PageId);
  const gname = GROUPS.find((x) => x.id === g)?.name ?? g;
  const on = useCfg((s) => !!s.vals[`grp.${g}.${p.id}`]);
  return (
    <tr>
      <td style={{ width: 220 }}>{label}</td>
      <td style={{ width: 80 }}>
        <Setting<boolean> k={`grp.${g}.${p.id}`} meta={{ ...m(page, gname, `${p.name} · accès`), show: yn }} label="">
          {(v, set) => <Switch checked={!!v} onChange={set} />}
        </Setting>
      </td>
      <td>
        <div className="ux-chips">
          {RIGHTS[p.id].map((r) => (
            <Right key={r} k={`grp.${g}.${p.id}.${r}`} meta={{ ...m(page, gname, `${p.name} · ${r}`), show: yn }} label={r} off={!on} />
          ))}
        </div>
      </td>
    </tr>
  );
}
function Right({ k, meta, label, off }: { k: string; meta: ReturnType<typeof m> & { show: typeof yn }; label: string; off: boolean }) {
  return (
    <Setting<boolean> k={k} meta={meta} label="">
      {(v, set) => (
        <button type="button" disabled={off} style={off ? { opacity: 0.4 } : undefined} className={`core-chip${v ? ' on' : ''}`} aria-pressed={!!v} onClick={() => set(!v)}>
          {label}
        </button>
      )}
    </Setting>
  );
}

export function PluginPage({ id }: { id: Plugin['id'] }) {
  const p = PLUGINS.find((x) => x.id === id)!;
  const I = appIcon(p.icon);
  const [tab, setTab] = useTab('general');
  const live = useLive();
  const groups = useGroups();
  return (
    <>
      <PageHero
        app
        icon={<I size={26} />}
        title={p.name}
        side={<Switch checked={p.on} onChange={() => {}} />}
        actions={
          <button type="button" className="st-btn primary">
            <ArrowUpRight size={14} /> Ouvrir
          </button>
        }
        tabs={[
          { id: 'general', label: 'Général' },
          { id: 'acces', label: 'Accès' },
          { id: 'stockage', label: 'Stockage' },
          { id: 'flux', label: 'Flux' },
        ]}
        value={tab}
        onTab={setTab}
      />
      {tab === 'general' && (
        <>
          <div className="ux-line">
            <span className="st-dot ok" />
            <b>Lancé</b>
            <span className="ux-none">depuis 3 j · {p.version}</span>
            <span className="st-spacer" />
            {p.update && (
              <Lnk to="maj">
                <span className="st-badge accent">{p.update}</span>
              </Lnk>
            )}
          </div>
          <Fold title="Détails techniques">
            <div className="ux-kv">
              <span>Port interne</span>
              <span>{8100 + PLUGINS.indexOf(p)}</span>
              <span>Commande</span>
              <span>
                /opt/strata/apps/{p.id}/bin/{p.id}
              </span>
              <span>Versions du Core</span>
              <span>&gt;= 0.5, &lt; 1</span>
              <span>Installé</span>
              <span>{p.archive ? 'depuis une archive' : 'depuis le catalogue'}</span>
            </div>
          </Fold>
        </>
      )}
      {tab === 'acces' && (
        <section className="st-card">
          <div className="ux-scroll">
            <table className="ux-table">
              <tbody>
                {groups.map((g) => (
                  <RightsRow
                    key={g.id}
                    g={g.id}
                    p={p}
                    label={
                      <div className="ux-name">
                        <span className="ux-ico">
                          <Users size={14} />
                        </span>
                        <div>
                          <b>{g.name}</b>
                          <small>{g.members.length} membres</small>
                        </div>
                      </div>
                    }
                  />
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
      {tab === 'stockage' && <StorageSummary p={p} />}
      {tab === 'flux' && (
        <section className="st-card">
          <div className="ux-scroll">
            <table className="ux-table">
              <thead>
                <tr>
                  <th>Entrée</th>
                  <th>Source</th>
                </tr>
              </thead>
              <tbody>
                {DESTS.filter((d) => d.plugin === id).map((d) => (
                  <tr key={d.id}>
                    <td>{d.name}</td>
                    <td>{srcOf(live.routes[d.id]) ? fullName(srcOf(live.routes[d.id])!) : <span className="ux-none">—</span>}</td>
                  </tr>
                ))}
              </tbody>
              <thead>
                <tr>
                  <th>Sortie</th>
                  <th>Destinations</th>
                </tr>
              </thead>
              <tbody>
                {SOURCES.filter((s) => s.plugin === id).map((s) => (
                  <tr key={s.id}>
                    <td>{s.name}</td>
                    <td>{usersOf(live, s.id).map(fullName).join(', ') || <span className="ux-none">—</span>}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div style={{ padding: '12px 14px', borderTop: '1px solid var(--line)' }}>
            <Lnk to={{ page: 'routage', open: `plugin:${id}` }}>
              <Waypoints size={13} /> Routage
            </Lnk>
          </div>
        </section>
      )}
    </>
  );
}
function StorageSummary({ p }: { p: Plugin }) {
  const lim = useCfg((s) => s.saved[`sto.${p.id}.limit`]) as number;
  const place = useCfg((s) => s.saved[`sto.${p.id}.place`]) as string;
  const used = { air: 120, livecut: 610, graphics: 8 }[p.id];
  const pct = Math.round((used / lim) * 100);
  return (
    <div className="ux-line">
      <HardDrive size={16} />
      <b>{{ data: '/data', nas: 'NAS production', arch: 'Archives' }[place]}</b>
      <div className="ux-meter" style={{ width: 160 }}>
        <i style={{ width: `${pct}%` }} />
      </div>
      <span className="ux-none">
        {used} Go / {lim} Go
      </span>
      <span className="st-spacer" />
      <Lnk to={{ page: 'stockage', field: `sto.${p.id}.limit` }}>
        Stockage <ArrowUpRight size={12} />
      </Lnk>
    </div>
  );
}

// ---------- Surveillance ----------
export function Alertes() {
  const [tab, setTab] = useTab('cours');
  return (
    <>
      <PageHero
        icon={<Bell size={26} />}
        title="Alertes"
        tabs={[
          { id: 'cours', label: 'En cours', count: ALERTS.length },
          { id: 'historique', label: 'Historique' },
        ]}
        value={tab}
        onTab={setTab}
      />
      {tab === 'cours' ? (
        <section className="st-card">
          {ALERTS.map((a) => (
            <AlertRow key={a.id} a={a} />
          ))}
        </section>
      ) : (
        <section className="st-card">
          <div className="ux-scroll">
            <table className="ux-table">
              <tbody>
                {[
                  ['19/12 07:58', 'bad', 'Correspondant Lyon : rien n’arrive', '4 min'],
                  ['18/12 22:10', 'warn', 'Disque / rempli à 76 %', '11 h'],
                  ['18/12 14:31', 'warn', 'strata-03 injoignable', '2 min'],
                  ['17/12 09:02', 'bad', 'PTP perdu', '18 s'],
                ].map(([t, tone, w, d]) => (
                  <tr key={t + w}>
                    <td className="ux-mono" style={{ width: 120 }}>
                      {t}
                    </td>
                    <td style={{ width: 20 }}>
                      <span className={`st-dot ${tone}`} />
                    </td>
                    <td>{w}</td>
                    <td className="act ux-none">{d}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
    </>
  );
}

const JOURNAL: [string, boolean, string, string][] = [
  ['10:21:04', true, 'Admin', 'Retour plateau ← Duplex'],
  ['10:20:12', true, 'Système', 'CAM 3 : rien n’arrive sur A ni B'],
  ['10:03:40', true, 'Julie Martin', 'YouTube arrêtée'],
  ['09:58:02', false, 'Système', 'Air : 12 fichiers indexés'],
  ['09:12:30', true, 'Système', 'Disque / rempli à 93 %'],
  ['08:47:11', false, 'Système', 'Capture de DeckLink Quad 2 · SDI 1 démarrée'],
  ['08:30:00', true, 'Système', 'Strata Core démarré · 0.5.157'],
  ['08:29:58', false, 'Système', 'MTL chargé'],
];
export function Journal() {
  const [f, setF] = useState<'imp' | 'all'>('imp');
  return (
    <>
      <PageHero icon={<ScrollText size={26} />} title="Journal" />
      <Pills
        items={[
          {
            id: 'imp',
            label: 'Important',
            n: JOURNAL.filter((j) => j[1]).length,
          },
          { id: 'all', label: 'Tout', n: JOURNAL.length },
        ]}
        value={f}
        onChange={setF}
      />
      <section className="st-card">
        <div className="ux-scroll">
          <table className="ux-table">
            <tbody>
              {JOURNAL.filter((j) => f === 'all' || j[1]).map(([t, , who, what]) => (
                <tr key={t}>
                  <td className="ux-mono" style={{ width: 90 }}>
                    {t}
                  </td>
                  <td className="ux-none ux-hide-m" style={{ width: 130 }}>
                    {who}
                  </td>
                  <td>{what}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </>
  );
}

export function Notifications() {
  const P: PageId = 'notifications';
  return (
    <>
      <PageHero icon={<Mail size={26} />} title="Notifications" />
      <Card icon={<Bell size={16} />} title="Envoi">
        <Setting<string>
          k="notif.level"
          meta={{
            ...m(P, '', 'À partir de'),
            show: (v) => (v === 'warn' ? 'Attention' : 'Erreur'),
          }}
          label="À partir de"
        >
          {(v, set) => (
            <Dropdown
              value={v}
              options={[
                { value: 'warn', label: 'Attention' },
                { value: 'bad', label: 'Erreur' },
              ]}
              onChange={set}
            />
          )}
        </Setting>
      </Card>
      <div className="ux-cols">
        <Card icon={<Mail size={16} />} title="E-mail" actions={<SwitchSetting k="notif.mail" path="E-mail" />}>
          <FieldGrid two>
            <Setting<string> k="notif.smtp" meta={m(P, 'E-mail', 'Serveur SMTP')} label="Serveur SMTP">
              {(v, set) => <TextInput value={v} onChange={set} />}
            </Setting>
            <Setting<string> k="notif.to" meta={m(P, 'E-mail', 'Destinataires')} label="Destinataires">
              {(v, set) => <TextInput value={v} onChange={set} />}
            </Setting>
          </FieldGrid>
        </Card>
        <Card icon={<Webhook size={16} />} title="Webhook" actions={<SwitchSetting k="notif.hook" path="Webhook" />}>
          <Setting<string> k="notif.hookUrl" meta={m(P, 'Webhook', 'Adresse')} label="Adresse">
            {(v, set) => <TextInput value={v} onChange={set} placeholder="https://" />}
          </Setting>
        </Card>
      </div>
      <Card icon={<KeyRound size={16} />} title="SNMP" actions={<SwitchSetting k="notif.snmp" path="SNMP" />}>
        <FieldGrid two>
          <Setting<string> k="notif.community" meta={m(P, 'SNMP', 'Communauté')} label="Communauté">
            {(v, set) => <TextInput value={v} onChange={set} />}
          </Setting>
          <div className="st-field">
            <span className="st-field-label">Machines autorisées</span>
            <div className="ux-chips">
              <span className="core-chip">10.0.0.0/24</span>
              <span className="core-chip">nms.regie.local</span>
            </div>
          </div>
        </FieldGrid>
        <div className="st-field">
          <span className="st-field-label">Traps vers</span>
          <div className="ux-chips">
            <span className="core-chip">nms.regie.local:162</span>
            <button type="button" className="core-chip">
              <Plus size={12} />
            </button>
          </div>
        </div>
        <Fold title="Valeurs exposées" n={112}>
          <div className="ux-kv">
            <span>strataCoreVersion</span>
            <span>.1.3.6.1.4.1.61234.1.1</span>
            <span>strataFlowState</span>
            <span>.1.3.6.1.4.1.61234.2.1.4</span>
            <span>strataPtpOffset</span>
            <span>.1.3.6.1.4.1.61234.3.2</span>
            <span>…</span>
            <span>MIB : STRATA-CORE-MIB.txt</span>
          </div>
        </Fold>
      </Card>
    </>
  );
}
function SwitchSetting({ k, path }: { k: string; path: string }) {
  return (
    <Setting<boolean> k={k} meta={{ ...m('notifications', path, 'Actif'), show: yn }} label="">
      {(v, set) => <Switch checked={v} onChange={set} />}
    </Setting>
  );
}

// ---------- Accès ----------
const USERS = [
  { name: 'Admin', login: 'admin', groups: ['technique'], last: 'maintenant' },
  {
    name: 'Julie Martin',
    login: 'jmartin',
    groups: ['realisation'],
    last: '10:03',
  },
  {
    name: 'Marc Dubois',
    login: 'mdubois',
    groups: ['realisation'],
    last: 'hier',
  },
  {
    name: 'Léa Morel',
    login: 'lmorel',
    groups: ['journalistes'],
    last: '09:41',
  },
  {
    name: 'Hugo Lefèvre',
    login: 'hlefevre',
    groups: ['technique'],
    last: 'lundi',
  },
];
function useGroups() {
  const added = useAdded((a) => a.list).filter((x) => x.page === 'groupes');
  return [
    ...GROUPS,
    ...added.map((a) => ({
      id: a.key.slice(4),
      name: a.label,
      members: [] as string[],
    })),
  ];
}
function newGroup(name: string) {
  const id = `n${Date.now() % 100000}`;
  add({ key: `grp.${id}`, page: 'groupes', path: name, label: name });
  return id;
}

export function Utilisateurs() {
  const [neo, setNeo] = useState(false);
  const groups = useGroups();
  const added = useAdded((a) => a.list).filter((x) => x.page === 'utilisateurs');
  const rows = [
    ...USERS.map((u) => ({ ...u, key: u.login })),
    ...added.map((a) => ({
      name: a.label,
      login: a.path,
      groups: [] as string[],
      last: '—',
      key: a.key,
    })),
  ];
  return (
    <>
      <PageHero
        icon={<UserRound size={26} />}
        title="Utilisateurs"
        actions={
          <button type="button" className="st-btn primary" onClick={() => setNeo(true)}>
            <Plus size={14} /> Nouvel utilisateur
          </button>
        }
      />
      <section className="st-card">
        <div className="ux-scroll">
          <table className="ux-table">
            <thead>
              <tr>
                <th>Nom</th>
                <th>Groupes</th>
                <th className="ux-hide-m">Dernière connexion</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {rows.map((u) => (
                <tr key={u.key} className="click">
                  <td>
                    <div className="ux-name">
                      <div>
                        <b>
                          {u.name} {isNew(u.key) && <ChangeTag kind="new" />}
                        </b>
                        <small>{u.login}</small>
                      </div>
                    </div>
                  </td>
                  <td>
                    <div className="ux-links">
                      {u.groups.map((g) => (
                        <Lnk key={g} to={{ page: 'groupes', open: g }}>
                          {groups.find((x) => x.id === g)?.name}
                        </Lnk>
                      ))}
                    </div>
                  </td>
                  <td className="ux-none ux-hide-m">{u.last}</td>
                  <td className="act">
                    <More
                      items={[
                        {
                          label: 'Réinitialiser le mot de passe',
                          onClick: () => {},
                        },
                        'sep',
                        { label: 'Supprimer', danger: true, onClick: () => {} },
                      ]}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      {neo && <NewUser onClose={() => setNeo(false)} />}
    </>
  );
}
function NewUser({ onClose }: { onClose: () => void }) {
  const groups = useGroups();
  const [name, setName] = useState('');
  const [login, setLogin] = useState('');
  const [pw, setPw] = useState('');
  const [sel, setSel] = useState<string[]>([]);
  const [typing, setTyping] = useState<string | null>(null);
  return (
    <Modal
      title="Nouvel utilisateur"
      onClose={onClose}
      onSubmit={() => {
        add({
          key: `user.${login || name}`,
          page: 'utilisateurs',
          path: login,
          label: name || login || 'Utilisateur',
        });
        onClose();
      }}
      footer={
        <button type="submit" className="st-btn primary">
          Ajouter
        </button>
      }
    >
      <FieldGrid two>
        <label className="st-field">
          <span className="st-field-label">Nom</span>
          <TextInput value={name} onChange={setName} />
        </label>
        <label className="st-field">
          <span className="st-field-label">Identifiant</span>
          <TextInput value={login} onChange={setLogin} />
        </label>
      </FieldGrid>
      <label className="st-field">
        <span className="st-field-label">Mot de passe</span>
        <TextInput type="password" value={pw} onChange={setPw} />
      </label>
      <div className="st-field">
        <span className="st-field-label">Groupes</span>
        <div className="ux-chips">
          {groups.map((g) => (
            <button key={g.id} type="button" className={`core-chip${sel.includes(g.id) ? ' on' : ''}`} onClick={() => setSel(sel.includes(g.id) ? sel.filter((x) => x !== g.id) : [...sel, g.id])}>
              {g.name}
            </button>
          ))}
          {typing === null ? (
            <button type="button" className="core-chip" onClick={() => setTyping('')}>
              <Plus size={12} /> Nouveau groupe
            </button>
          ) : (
            <input
              autoFocus
              className="core-chip"
              style={{ width: 160, cursor: 'text' }}
              placeholder="Nom du groupe"
              value={typing}
              onChange={(e) => setTyping(e.target.value)}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === 'Enter') {
                  e.preventDefault();
                  if (typing.trim()) setSel([...sel, newGroup(typing.trim())]);
                  setTyping(null);
                }
                if (e.key === 'Escape') setTyping(null);
              }}
            />
          )}
        </div>
      </div>
    </Modal>
  );
}

export function Groupes() {
  const groups = useGroups();
  const open = useNav((s) => (s.go.page === 'groupes' ? s.go.open : undefined));
  const [cur, setCur] = useState(open ?? 'realisation');
  const g = groups.find((x) => x.id === cur) ?? groups[0];
  return (
    <>
      <PageHero
        icon={<Users size={26} />}
        title="Groupes"
        actions={
          <button
            type="button"
            className="st-btn primary"
            onClick={() =>
              void promptDialog({
                title: 'Nouveau groupe',
                label: 'Nom',
                confirm: 'Ajouter',
              }).then((n) => {
                if (n?.trim()) setCur(newGroup(n.trim()));
              })
            }
          >
            <Plus size={14} /> Nouveau groupe
          </button>
        }
      />
      <div className="ux-split">
        <section className="st-card">
          <div className="ux-list">
            {groups.map((x) => (
              <button key={x.id} type="button" className={x.id === g.id ? 'on' : ''} onClick={() => setCur(x.id)}>
                <Users size={14} /> {x.name}
                {isNew(`grp.${x.id}`) && <ChangeTag kind="new" />}
                <small>{x.members.length}</small>
              </button>
            ))}
          </div>
        </section>
        <div className="ux-stack">
          <Card icon={<Users size={16} />} title="Membres">
            <div className="ux-chips">
              {g.members.map((u) => (
                <span key={u} className="core-chip">
                  {u}
                </span>
              ))}
              <button type="button" className="core-chip">
                <Plus size={12} /> Ajouter
              </button>
            </div>
          </Card>
          <Card icon={<LayoutGrid size={16} />} title="Plugins et droits">
            <div className="ux-scroll" style={{ margin: '-16px' }}>
              <table className="ux-table">
                <tbody>
                  {PLUGINS.map((p) => (
                    <RightsRow
                      key={`${g.id}${p.id}`}
                      g={g.id}
                      p={p}
                      label={
                        <div className="ux-name">
                          <Ico kind="plugin" plugin={p.id} />
                          <b>{p.name}</b>
                        </div>
                      }
                    />
                  ))}
                </tbody>
              </table>
            </div>
          </Card>
        </div>
      </div>
    </>
  );
}

export function Annuaire() {
  const P: PageId = 'annuaire';
  return (
    <>
      <PageHero icon={<KeyRound size={26} />} title="Annuaire" />
      <Card
        icon={<KeyRound size={16} />}
        title="OpenID Connect"
        actions={
          <Setting<boolean> k="dir.on" meta={{ ...m(P, 'OpenID Connect', 'Actif'), show: yn }} label="">
            {(v, set) => <Switch checked={v} onChange={set} />}
          </Setting>
        }
      >
        <FieldGrid two>
          <Setting<string> k="dir.url" meta={m(P, 'OpenID Connect', 'Adresse')} label="Adresse">
            {(v, set) => <TextInput value={v} onChange={set} />}
          </Setting>
          <Setting<string> k="dir.client" meta={m(P, 'OpenID Connect', 'Client')} label="Client">
            {(v, set) => <TextInput value={v} onChange={set} />}
          </Setting>
        </FieldGrid>
        <div>
          <button type="button" className="st-btn" onClick={() => toast('Connexion réussie')}>
            Tester
          </button>
        </div>
      </Card>
    </>
  );
}

export const OTHER_PAGES: Partial<Record<PageId, () => ReactNode>> = {
  overview: () => <Overview />,
  regies: () => <Regies />,
  mos: () => <Mos />,
  bibliotheque: () => <Bibliotheque />,
  'plugin/air': () => <PluginPage key="air" id="air" />,
  'plugin/livecut': () => <PluginPage key="livecut" id="livecut" />,
  'plugin/graphics': () => <PluginPage key="graphics" id="graphics" />,
  alertes: () => <Alertes />,
  journal: () => <Journal />,
  notifications: () => <Notifications />,
  utilisateurs: () => <Utilisateurs />,
  groupes: () => <Groupes />,
  annuaire: () => <Annuaire />,
};
