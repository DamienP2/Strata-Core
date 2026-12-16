// Maquette : les changements en suspens du Core (comme AZedit). Sur les pages des réglages du Core, rien
// n'est écrit tout de suite : chaque changement attend. En haut, « Enregistrer » (avec leur nombre) ouvre
// le récapitulatif, ligne par ligne, où l'on peut en retirer ; « Annuler » les abandonne tous. Les actions
// en direct (démarrer, arrêter, envoyer un essai) restent immédiates. Faite avec les vrais composants et le
// vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-enregistrer.mjs en un seul fichier : docs/maquettes/enregistrer.html.
import { StrictMode, createContext, useContext, useEffect, useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import {
  AlertTriangle, Archive, ArrowLeftRight, ArrowRight, BellRing, BrainCircuit, ChevronRight, CircleHelp, Copy, CircleStop, Clapperboard, Clock, CloudDownload, EthernetPort, FileCog, Gauge, Globe,
  Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, ListChecks, MonitorPlay, Moon, Network, Newspaper, Play, RotateCcw, Save, Send, Server as ServerIcon, ServerCog,
  Server as ServersIcon, Settings as SettingsIcon, Settings2, Sparkles, Square, ToggleRight, UserRound, ScrollText, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { DialogHost, Dropdown, Field, Modal, NavItem, NavSection, NumberField, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t, toast } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Bento, Tile } from '../src/settings/Bento';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { State } from '../src/settings/Rows';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type V = string | number | boolean;
type PageId = 'st2110' | 'stockage' | 'alertes' | 'serveur';
const PAGES: PageId[] = ['st2110', 'stockage', 'alertes', 'serveur'];
const PAGE_NAME: Record<PageId, string> = { st2110: '2110', stockage: t('Storage'), alertes: t('Alert sending'), serveur: t('Server') };

/** Ce qu'un réglage est : sa page, l'élément, le champ, et comment lire sa valeur. */
interface Def {
  page: PageId;
  item: string;
  field: string;
  show?: (v: V) => string;
}

const NET: Record<string, string> = { red: 'Rouge', blue: 'Bleu', both: 'Rouge + Bleu' };
const ZONES: Record<string, string> = { 'Europe/Paris': 'Europe/Paris', 'Europe/London': 'Europe/London', UTC: 'UTC', 'America/Montreal': 'America/Montreal' };
const LANG: Record<string, string> = { fr: 'Français', en: 'English' };
const onOff = (v: V) => (v ? 'Activé' : 'Désactivé');
const pct = (v: V) => `${v} %`;
const tb = (v: V) => `${String(v).replace('.', ',')} To`;

const RX = [
  { id: 'cam1', name: 'CAM 1', mc: '239.10.1.1', net: 'both', on: true },
  { id: 'cam2', name: 'CAM 2', mc: '239.10.1.2', net: 'both', on: true },
  { id: 'cam3', name: 'CAM 3', mc: '239.10.1.3', net: 'red', on: false },
  { id: 'reg', name: 'Régie audio', mc: '239.10.4.1', net: 'both', on: true },
];
const TX = [
  { id: 'pgm', name: 'PGM', mc: '239.20.1.1', net: 'both', on: true },
  { id: 'pvw', name: 'PVW', mc: '239.20.1.2', net: 'both', on: true },
  { id: 'aux', name: 'AUX 1', mc: '239.20.1.3', net: 'red', on: false },
];
const SPACES = [
  { id: 'prod', name: 'Production', vol: '/data', size: 16, used: 9.2, limit: 12 },
  { id: 'arch', name: 'Archives', vol: '/mnt/archives', size: 10, used: 6.1, limit: 8 },
  { id: 'proxy', name: 'Proxies', vol: '/data/proxies', size: 16, used: 0.7, limit: 2 },
];
const KINDS: [string, string][] = [
  ['system', 'Disques, mémoire, processeurs'],
  ['apps', 'Un plugin qui ne tourne plus'],
  ['hardware', 'Cartes DeckLink, REF, entrées SDI'],
  ['clock', 'PTP, heure du serveur'],
];

const SAVED: Record<string, V> = {};
const DEFS: Record<string, Def> = {};
const def = (k: string, v: V, d: Def) => {
  SAVED[k] = v;
  DEFS[k] = d;
};
for (const [dir, list] of [['rx', RX], ['tx', TX]] as const)
  for (const f of list) {
    def(`${dir}.${f.id}.name`, f.name, { page: 'st2110', item: f.name, field: t('Name') });
    def(`${dir}.${f.id}.net`, f.net, { page: 'st2110', item: f.name, field: 'Réseau', show: (v) => NET[String(v)] });
  }
for (const s of SPACES) def(`sto.${s.id}.limit`, s.limit, { page: 'stockage', item: s.name, field: 'Limite', show: tb });
def('sto.clean', true, { page: 'stockage', item: 'Nettoyage', field: 'Automatique', show: onOff });
def('sto.cleanAt', 90, { page: 'stockage', item: 'Nettoyage', field: 'Au-delà de', show: pct });
def('sto.keep', 30, { page: 'stockage', item: 'Nettoyage', field: 'Garder', show: (v) => `${v} jours` });
def('sto.copy', true, { page: 'stockage', item: 'Copie vers Archives', field: 'Active', show: onOff });
def('sto.copyAt', '02:00', { page: 'stockage', item: 'Copie vers Archives', field: 'Heure' });
def('al.enabled', true, { page: 'alertes', item: t('Sending'), field: 'Actif', show: onOff });
def('al.delay', 30, { page: 'alertes', item: t('Sending'), field: 'Délai', show: (v) => `${v} s` });
def('al.lang', 'fr', { page: 'alertes', item: t('Sending'), field: 'Langue', show: (v) => LANG[String(v)] });
def('al.warn', 85, { page: 'alertes', item: t('Fill thresholds'), field: 'Attention', show: pct });
def('al.crit', 95, { page: 'alertes', item: t('Fill thresholds'), field: 'Critique', show: pct });
def('al.stop', true, { page: 'alertes', item: t('Stop the recordings'), field: 'Actif', show: onOff });
def('al.stopAt', 98, { page: 'alertes', item: t('Stop the recordings'), field: 'À', show: pct });
for (const [k, label] of KINDS) def(`al.kind.${k}`, k !== 'clock', { page: 'alertes', item: t('What is sent'), field: label, show: onOff });
def('srv.name', 'strata-01', { page: 'serveur', item: t('Server'), field: t('Name') });
def('srv.dns', 'strata-01.regie.local', { page: 'serveur', item: t('Server'), field: t('DNS name') });
def('srv.tz', 'Europe/Paris', { page: 'serveur', item: t('Server'), field: t('Time zone'), show: (v) => ZONES[String(v)] });

/** Ce qu'un autre administrateur a changé entre-temps. */
const REMOTE: Record<string, { who: string; v: V }> = { 'al.warn': { who: 'Julie M.', v: 80 } };

/** Ce que le serveur refuse (la limite d'un espace plus grande que son volume). */
function refuse(k: string, v: V): string | null {
  const s = SPACES.find((x) => k === `sto.${x.id}.limit`);
  return s && Number(v) > s.size ? `Plus grand que le volume · ${tb(s.size)}` : null;
}

// Au départ, quelques changements déjà en suspens.
const START: Record<string, V> = { 'rx.cam1.name': 'CAM 1 Plateau', 'rx.cam2.net': 'red', 'sto.arch.limit': 12, 'al.warn': 90 };

const show = (k: string, v: V) => {
  const s = DEFS[k].show?.(v) ?? String(v);
  return s === '' ? '—' : s;
};

// ---------- Les changements en suspens ----------
interface Pend {
  get: (k: string) => V;
  set: (k: string, v: V) => void;
  dirty: (k: string) => boolean;
}
const Ctx = createContext<Pend>({ get: () => '', set: () => {}, dirty: () => false });
const usePend = () => useContext(Ctx);

/** La marque d'un champ changé : un point neutre (sa place est gardée). */
function Mk({ k }: { k: string }) {
  const { dirty } = usePend();
  return <span className={dirty(k) ? 'mq-mk on' : 'mq-mk'} />;
}

function Cell({ k, children }: { k: string; children: ReactNode }) {
  const { dirty } = usePend();
  return (
    <span className={dirty(k) ? 'mq-cell mq-dirty' : 'mq-cell'}>
      <Mk k={k} />
      {children}
    </span>
  );
}

function Text({ k, mono }: { k: string; mono?: boolean }) {
  const p = usePend();
  return <input className={mono ? 'st-mono' : undefined} value={String(p.get(k))} onChange={(e) => p.set(k, e.target.value)} />;
}

function Num({ k, suffix, step, precision, min, max }: { k: string; suffix?: string; step?: number; precision?: number; min?: number; max?: number }) {
  const p = usePend();
  return <NumberField value={Number(p.get(k))} suffix={suffix} step={step} precision={precision} min={min} max={max} onChange={(v) => p.set(k, precision ? Math.round(v * 10) / 10 : Math.round(v))} />;
}

function Sw({ k, label }: { k: string; label?: ReactNode }) {
  const p = usePend();
  return <Switch checked={!!p.get(k)} label={label} onChange={(v) => p.set(k, v)} />;
}

/** Un champ des cartes, avec la marque après son libellé. */
function F({ k, label, group, children }: { k: string; label: ReactNode; group?: boolean; children: ReactNode }) {
  const { dirty } = usePend();
  return (
    <Field label={label} group={group} className={dirty(k) ? 'mq-dirty' : undefined}>
      {children}
    </Field>
  );
}

// ---------- Les pages ----------
function Flows2110() {
  const p = usePend();
  const [tab, setTab] = useState<'receivers' | 'senders'>('receivers');
  const [run, setRun] = useState<Record<string, boolean>>(Object.fromEntries(TX.map((x) => [x.id, x.on])));
  const Icon = FLOW_ICON.st2110;
  const list = tab === 'receivers' ? RX : TX;
  const dir = tab === 'receivers' ? 'rx' : 'tx';
  const dot = (d: 'rx' | 'tx') => ((d === 'rx' ? RX : TX).some((x) => p.dirty(`${d}.${x.id}.name`) || p.dirty(`${d}.${x.id}.net`)) ? <span className="st-dot mq" /> : null);
  return (
    <>
      <PageHero
        icon={<Icon size={26} />}
        title={flowLabel('st2110')}
        tabs={[
          { id: 'receivers', label: <>Receivers {dot('rx')}</>, count: RX.length },
          { id: 'senders', label: <>Senders {dot('tx')}</>, count: TX.length },
        ]}
        value={tab}
        onTab={(v) => setTab(v as 'receivers' | 'senders')}
      />
      <div className="st-card mq-card">
        <table className="core-sys-table mq-tbl">
          <thead>
            <tr>
              <th>{t('Name')}</th>
              <th>Multicast</th>
              <th>Réseau</th>
              <th>État</th>
              {tab === 'senders' && <th />}
            </tr>
          </thead>
          <tbody>
            {list.map((f) => {
              const on = tab === 'senders' ? run[f.id] : f.on;
              return (
                <tr key={f.id}>
                  <td>
                    <Cell k={`${dir}.${f.id}.name`}>
                      <Text k={`${dir}.${f.id}.name`} />
                    </Cell>
                  </td>
                  <td className="st-mono mq-dim">{f.mc}</td>
                  <td>
                    <Cell k={`${dir}.${f.id}.net`}>
                      <Dropdown value={String(p.get(`${dir}.${f.id}.net`))} options={Object.entries(NET).map(([value, label]) => ({ value, label }))} onChange={(v) => p.set(`${dir}.${f.id}.net`, v)} />
                    </Cell>
                  </td>
                  <td>{tab === 'senders' ? <State tone={on ? 'ok' : undefined}>{on ? 'Envoie' : 'Arrêté'}</State> : <State tone={on ? 'ok' : undefined}>{on ? 'Reçoit' : 'Sans flux'}</State>}</td>
                  {tab === 'senders' && (
                    <td className="r">
                      <button type="button" className="st-btn small mq-run" onClick={() => setRun((r) => ({ ...r, [f.id]: !r[f.id] }))}>
                        {on ? <Square size={13} /> : <Play size={13} />} {on ? 'Arrêter' : 'Démarrer'}
                      </button>
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}

function Storage() {
  const p = usePend();
  const [copying, setCopying] = useState(false);
  return (
    <>
      <PageHero icon={<HardDrive size={26} />} title={t('Storage')} />
      <Bento>
        <Tile icon={<HardDrive size={15} />} title="Espaces" span={4}>
          <table className="core-sys-table mq-tbl mq-sto">
            <thead>
              <tr>
                <th>{t('Name')}</th>
                <th>Volume</th>
                <th className="r">Utilisé</th>
                <th>Limite</th>
              </tr>
            </thead>
            <tbody>
              {SPACES.map((s) => (
                <tr key={s.id}>
                  <td>
                    <b>{s.name}</b>
                  </td>
                  <td className="st-mono mq-dim">{s.vol}</td>
                  <td className="r mq-dim">
                    {tb(s.used)} / {tb(s.size)}
                  </td>
                  <td className="mq-lim">
                    <Cell k={`sto.${s.id}.limit`}>
                      <Num k={`sto.${s.id}.limit`} suffix="To" step={0.5} precision={1} min={0} />
                    </Cell>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Tile>
        <Tile
          icon={<Sparkles size={15} />}
          title="Nettoyage"
          span={2}
          className={p.get('sto.clean') ? undefined : 'mon-off'}
          right={
            <span className="mq-hsw">
              <Mk k="sto.clean" />
              <Sw k="sto.clean" />
            </span>
          }
        >
          <div className="mon-two">
            <F k="sto.cleanAt" label="Au-delà de (%)" group>
              <Num k="sto.cleanAt" min={50} max={99} />
            </F>
            <F k="sto.keep" label="Garder (jours)" group>
              <Num k="sto.keep" min={1} max={365} />
            </F>
          </div>
        </Tile>
        <Tile
          icon={<Copy size={15} />}
          title="Copie vers Archives"
          span={2}
          className={p.get('sto.copy') ? undefined : 'mon-off'}
          right={
            <span className="mq-hsw">
              <Mk k="sto.copy" />
              <Sw k="sto.copy" />
            </span>
          }
        >
          <div className="mon-two mq-copy">
            <F k="sto.copyAt" label="Heure">
              <Text k="sto.copyAt" mono />
            </F>
            {copying ? (
              <State tone="ok">Copie en cours</State>
            ) : (
              <button
                type="button"
                className="st-btn"
                onClick={() => {
                  setCopying(true);
                  setTimeout(() => setCopying(false), 3000);
                }}
              >
                <Play size={14} /> Copier maintenant
              </button>
            )}
          </div>
        </Tile>
      </Bento>
    </>
  );
}

function Alerts() {
  const p = usePend();
  const off = p.get('al.enabled') ? undefined : 'mon-off';
  const hsw = (k: string) => (
    <span className="mq-hsw">
      <Mk k={k} />
      <Sw k={k} />
    </span>
  );
  return (
    <>
      <PageHero
        icon={<BellRing size={26} />}
        title={t('Alert sending')}
        actions={
          <button type="button" className="st-btn primary" onClick={() => toast('Essai envoyé')}>
            <Send size={14} /> {t('Send a test')}
          </button>
        }
      />
      <Bento>
        <Tile icon={<Settings2 size={15} />} title={t('Sending')} right={hsw('al.enabled')}>
          <F k="al.delay" label={t('Delay before an alert (s)')} group>
            <Num k="al.delay" min={5} max={3600} />
          </F>
          <F k="al.lang" label={t('Language of the messages')} group>
            <Segmented
              value={String(p.get('al.lang'))}
              options={[
                { value: 'fr', label: 'Français' },
                { value: 'en', label: 'English' },
              ]}
              onChange={(v) => p.set('al.lang', v)}
            />
          </F>
        </Tile>
        <Tile icon={<HardDrive size={15} />} title={t('Fill thresholds')} className={off}>
          <F k="al.warn" label={t('Warning (%)')} group>
            <Num k="al.warn" min={1} max={98} />
          </F>
          <F k="al.crit" label={t('Critical (%)')} group>
            <Num k="al.crit" min={2} max={99} />
          </F>
        </Tile>
        <Tile icon={<CircleStop size={15} />} title={t('Stop the recordings')} className={p.get('al.stop') ? off : 'mon-off'} right={hsw('al.stop')}>
          <F k="al.stopAt" label={t('At (%)')} group>
            <Num k="al.stopAt" min={3} max={99} />
          </F>
        </Tile>
        <Tile icon={<ListChecks size={15} />} title={t('What is sent')} className={off}>
          <div className="mon-kinds">
            {KINDS.map(([k, label]) => (
              <span key={k} className="mq-kind">
                <Sw k={`al.kind.${k}`} label={label} />
                <Mk k={`al.kind.${k}`} />
              </span>
            ))}
          </div>
        </Tile>
      </Bento>
    </>
  );
}

function Server() {
  const p = usePend();
  return (
    <>
      <PageHero icon={<Globe size={26} />} title={t('Server')} />
      <Bento>
        <Tile icon={<ServerIcon size={15} />} title={t('Server')} span={2}>
          <F k="srv.name" label={t('Name')}>
            <Text k="srv.name" />
          </F>
          <F k="srv.dns" label={t('DNS name')}>
            <Text k="srv.dns" mono />
          </F>
          <F k="srv.tz" label={t('Time zone')} group>
            <Dropdown value={String(p.get('srv.tz'))} options={Object.keys(ZONES).map((value) => ({ value, label: value }))} onChange={(v) => p.set('srv.tz', v)} />
          </F>
        </Tile>
      </Bento>
    </>
  );
}

// ---------- Le récapitulatif ----------
function Recap({ keys, saved, errors, busy, onDrop, onSave, onClose }: {
  keys: string[];
  saved: Record<string, V>;
  errors: Record<string, string>;
  busy: boolean;
  onDrop: (k: string) => void;
  onSave: () => void;
  onClose: () => void;
}) {
  const p = usePend();
  const n = keys.length;
  return (
    <Modal
      title={
        <>
          Changements <span className="mq-count">{n}</span>
        </>
      }
      onClose={onClose}
      onSubmit={() => !busy && onSave()}
      footer={
        <button type="submit" className="st-btn primary" disabled={busy}>
          <Save size={14} /> Enregistrer {n} changement{n > 1 ? 's' : ''}
        </button>
      }
    >
      <div className="mq-recap">
        {keys.map((k) => {
          const d = DEFS[k];
          const remote = REMOTE[k];
          const err = errors[k];
          return (
            <div key={k} className={`mq-line${remote ? ' conflict' : ''}`}>
              <span className="mq-path">
                <span>{PAGE_NAME[d.page]}</span>
                <ChevronRight size={12} />
                {d.item !== PAGE_NAME[d.page] && (
                  <>
                    <span>{d.item}</span>
                    <ChevronRight size={12} />
                  </>
                )}
                <b>{d.field}</b>
              </span>
              <span className="mq-vals">
                <span className="mq-old">{show(k, saved[k])}</span>
                <ArrowRight size={13} />
                <span className="mq-new">{show(k, p.get(k))}</span>
              </span>
              {busy ? (
                <span className="mq-x">
                  <span className="mq-spin" />
                </span>
              ) : (
                <button type="button" className="st-icon-btn ghost mq-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(k)}>
                  <X size={14} />
                </button>
              )}
              {remote && (
                <span className="mq-sub">
                  <UserRound size={12} /> {remote.who} · {show(k, remote.v)}
                </span>
              )}
              {err && (
                <span className="mq-sub mq-err">
                  <AlertTriangle size={12} /> {err}
                </span>
              )}
            </div>
          );
        })}
      </div>
    </Modal>
  );
}

// ---------- Le menu ----------
const APPS = [
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'newsroom', name: 'Newsroom', icon: 'newspaper' },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid' },
];

function Nav({ page, setPage, marked }: { page: PageId; setPage: (p: PageId) => void; marked: Set<PageId> }) {
  const go = () => {};
  const item = (id: PageId, icon: typeof Globe, label: string) => <NavItem icon={icon} label={label} on={page === id} status={(marked.has(id) ? 'mq' : undefined) as never} onClick={() => setPage(id)} />;
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} />
        {FLOW_ORDER.map((k) =>
          k === 'st2110' ? <span key={k}>{item('st2110', FLOW_ICON[k], flowLabel(k))}</span> : <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} onClick={go} />,
        )}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        {item('alertes', BellRing, t('Alert sending'))}
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        {item('serveur', Globe, t('Server'))}
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        {item('stockage', HardDrive, t('Storage'))}
      </div>
    </>
  );
}

// ---------- L'appli ----------
function App() {
  const [page, setPage] = useState<PageId>('st2110');
  const [saved, setSaved] = useState(SAVED);
  const [pending, setPending] = useState<Record<string, V>>(START);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);

  const pend: Pend = {
    get: (k) => (k in pending ? pending[k] : saved[k]),
    set: (k, v) => {
      setPending((x) => {
        const next = { ...x };
        if (v === saved[k]) delete next[k];
        else next[k] = v;
        return next;
      });
      setErrors((e) => (k in e ? Object.fromEntries(Object.entries(e).filter(([x]) => x !== k)) : e));
    },
    dirty: (k) => k in pending,
  };
  const keys = Object.keys(pending).sort((a, b) => PAGES.indexOf(DEFS[a].page) - PAGES.indexOf(DEFS[b].page));
  const n = keys.length;
  const marked = new Set(keys.map((k) => DEFS[k].page));

  useEffect(() => {
    if (!n) setRecap(false);
  }, [n]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setRecap(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [n]);

  const drop = (k: string) => pend.set(k, saved[k]);
  const discard = () =>
    void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((ok) => {
      if (!ok) return;
      setPending({});
      setErrors({});
    });
  const save = () => {
    setBusy(true);
    setTimeout(() => {
      const ok: Record<string, V> = {};
      const left: Record<string, V> = {};
      const errs: Record<string, string> = {};
      for (const k of keys) {
        const why = refuse(k, pending[k]);
        if (why) {
          left[k] = pending[k];
          errs[k] = why;
        } else ok[k] = pending[k];
      }
      for (const k of Object.keys(ok)) delete REMOTE[k];
      setSaved((s) => ({ ...s, ...ok }));
      setPending(left);
      setErrors(errs);
      setBusy(false);
    }, 900);
  };

  return (
    <Ctx.Provider value={pend}>
      <div className="st-app">
        <TopBar
          module="Core"
          end={
            <>
              {n > 0 && (
                <span className="mq-bar">
                  <button type="button" className="st-btn mq-undo" onClick={discard}>
                    <RotateCcw size={14} /> Annuler
                  </button>
                  <button type="button" className="st-btn primary mq-save" onClick={() => setRecap(true)}>
                    <Save size={14} /> Enregistrer <span className="mq-n">{n}</span>
                  </button>
                </span>
              )}
              <ServerClock name={String(saved['srv.name'])} tz={String(saved['srv.tz'])} />
              <button type="button" className="st-help" title={t('Theme')}>
                <Moon size={17} />
              </button>
              <button type="button" className="st-help" title={t('Help')}>
                <CircleHelp size={17} />
              </button>
              <button type="button" className="st-help on" title={t('Server settings')}>
                <SettingsIcon size={17} />
              </button>
            </>
          }
        />
        <div className="st-content">
          <SidePage key={page} className="core-settings" nav={<Nav page={page} setPage={setPage} marked={marked} />}>
            {page === 'st2110' ? <Flows2110 /> : page === 'stockage' ? <Storage /> : page === 'alertes' ? <Alerts /> : <Server />}
          </SidePage>
        </div>
        {recap && n > 0 && <Recap keys={keys} saved={saved} errors={errors} busy={busy} onDrop={drop} onSave={save} onClose={() => !busy && setRecap(false)} />}
        <DialogHost />
        <Toasts />
      </div>
    </Ctx.Provider>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
