// Maquette « refonte » : quatre pages du Core refaites, avec les vrais composants et le vrai CSS.
// - Vue d'ensemble : de l'information seulement, chaque carte mène à sa page ; une interface réseau
//   par ligne ; l'utilisation de chaque plugin (son logo), toutes les lignes ; la mise à jour
//   disponible en information, vers la page Mises à jour.
// - Régies : le nom et la suppression dans un bloc « Régie », plus dans l'en-tête.
// - Groupes : le nom et la suppression dans un bloc « Groupe » ; les droits rangés par plugin.
// - Mises à jour : le Core, le système (fichiers, pilote, noyau), les plugins, l'historique.
// Données factices, sans serveur. Construite par docs/maquettes/build-refonte.mjs :
// docs/maquettes/refonte.html.
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, BellRing, BrainCircuit, Clock, CloudDownload, EthernetPort, FileCog, FlaskConical, Gauge, Globe, Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, LogIn, LogOut, Mail,
  Moon, Newspaper, RotateCcw, Save, ScrollText, Server as ServersIcon, Settings as SettingsIcon, Sun, ToggleRight, UserRound, Users as UsersIcon, Waypoints, Clapperboard,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import './refonte.css';
import {
  ContextMenuHost, DialogHost, Dropdown, Launcher, NavItem, NavSection, NavToggle, ServerClock, SidePage, Toasts, TopBar, UserMenu, addTranslations, confirmDialog, installEscape, installTooltips,
  setLang, setTheme, t, toast, useTheme, type CockpitData,
} from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { FLOW_ICON } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { APPS, VIEWS, discardAll, go, pendingUpdates, saveAll, useNav, usePending, useTick, useUpd, wobble } from './refonte-data';
import { OverviewPage, UpdatesPage } from './refonte-info';
import { GroupsPage, RoomsPage } from './refonte-edit';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();
// Pour les essais automatiques (Playwright) : changer de page et de thème.
Object.assign(window, { __go: go, __theme: setTheme });

// ---------- La barre du haut ----------
const COCKPIT: CockpitData = {
  admin: true,
  apps: APPS.filter((a) => a.on).map((a) => ({ id: a.id, name: a.name, icon: appIcon(a.icon) })),
  servers: [{ id: 's1', name: 'Strata 01', host: 'strata-core', up: true, master: true }],
  instances: APPS.filter((a) => a.on).map((a) => ({ app: a.id, server: 's1', url: '#' })),
};

/** Les jauges de la barre du haut (les vraies classes, des valeurs qui bougent). */
function Gauges() {
  const k = useTick();
  const one = (label: string, p: number, text: string) => (
    <span className="core-gauge">
      <span className="core-gauge-l">{label}</span>
      <span className={`core-gauge-bar${p >= 90 ? ' bad' : p >= 70 ? ' warn' : ''}`}>
        <i style={{ width: `${p}%` }} />
      </span>
      <span className="core-gauge-v">{text}</span>
    </span>
  );
  const cpu = wobble(38, 0.12, k);
  const gpu = wobble(46, 0.1, k, 2);
  const rx = wobble(9.6, 0.05, k, 1).toFixed(1).replace('.', ',');
  const tx = wobble(6.5, 0.05, k, 4).toFixed(1).replace('.', ',');
  return (
    <button type="button" className="core-gauges" onClick={() => go('serveur')}>
      {one('CPU', cpu, `${Math.round(cpu)}%`)}
      {one('RAM', 32, '32%')}
      {one('GPU', gpu, `${Math.round(gpu)}%`)}
      {one(t('Network'), 38, `↓${rx} ↑${tx} Gb/s`)}
    </button>
  );
}

function SaveButtons() {
  const n = usePending((s) => s.undo.length);
  if (!n) return null;
  const discard = async () => {
    if (await confirmDialog({ title: n > 1 ? `Annuler ${n} changements ?` : 'Annuler 1 changement ?', confirm: t('Discard all'), cancel: t('Keep'), danger: true })) discardAll();
  };
  return (
    <span className="core-save">
      <button type="button" className="st-btn" aria-label={t('Cancel')} onClick={() => void discard()}>
        <RotateCcw size={14} /> <span className="core-save-l">{t('Cancel')}</span>
      </button>
      <button
        type="button"
        className="st-btn save"
        onClick={() => {
          saveAll();
          toast(t('Saved'));
        }}
      >
        <Save size={14} /> <span className="core-save-l">{t('Save')}</span> ({n})
      </button>
    </span>
  );
}

function Bar() {
  const theme = useTheme((s) => s.theme);
  const dark = theme === 'dark' || (theme === 'system' && matchMedia('(prefers-color-scheme: dark)').matches);
  const page = useNav((s) => s.page);
  return (
    <TopBar
      module="Core"
      start={
        <>
          <NavToggle />
          <Launcher data={COCKPIT} onOpen={() => {}} onCockpit={() => {}} />
        </>
      }
      end={
        <>
          <span className="mq-sc" data-tip="Maquette">
            <FlaskConical size={13} />
            <Dropdown value={VIEWS.some((v) => v.id === page) ? page : ''} options={[...(VIEWS.some((v) => v.id === page) ? [] : [{ value: '', label: '—' }]), ...VIEWS.map((v) => ({ value: v.id, label: v.label }))]} onChange={(v) => v && go(v)} />
          </span>
          <SaveButtons />
          <Gauges />
          <ServerClock name="Strata 01" title={t('Server time')} />
          <button type="button" className="st-help core-hide-sm" data-tip={t('Theme')} aria-label={t('Theme')} onClick={() => setTheme(dark ? 'light' : 'dark')}>
            {dark ? <Sun size={17} /> : <Moon size={17} />}
          </button>
          <button type="button" className="st-help on" data-tip={t('Server settings')} aria-label={t('Server settings')}>
            <SettingsIcon size={17} />
          </button>
          <UserMenu name="Karim Haddad" role={t('Server administrator')} named onTheme={(x) => setTheme(x)} onSignOut={() => {}} />
        </>
      }
    />
  );
}

// ---------- Le menu des réglages (celui de Settings.tsx) ----------
function Nav() {
  const page = useNav((s) => s.page);
  const at = usePending((s) => s.at);
  const upd = pendingUpdates(useUpd());
  const P = (...pages: string[]) => pages.reduce((n, p) => n + (at[p] ?? 0), 0) || undefined;
  const item = (icon: typeof Globe, label: string, id: string, extra?: { count?: number }) => (
    <NavItem icon={icon} label={label} on={page === id} onClick={() => go(id)} count={extra?.count || undefined} pending={P(id)} />
  );
  return (
    <>
      <div>{item(LayoutDashboard, t('Overview'), 'serveur')}</div>
      <div>
        <NavSection title={t('Operation')} pending={P('regies')} />
        {item(Waypoints, t('Routing'), 'routage')}
        {item(LogIn, t('Inputs'), 'entrees')}
        {item(LogOut, t('Outputs'), 'sorties')}
        {item(Clapperboard, t('Control rooms'), 'regies')}
        {item(Newspaper, 'MOS', 'mos')}
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        {item(LayoutGrid, t('Library'), 'bibliotheque', { count: upd.apps.length })}
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} on={page === `app:${a.id}`} onClick={() => go(`app:${a.id}`)} />
        ))}
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        {item(BellRing, t('Alerts'), 'alertes', { count: 3 })}
        {item(ScrollText, t('Journal'), 'journal')}
        {item(Mail, t('Notifications'), 'notifications')}
      </div>
      <div>
        <NavSection title={t('Access')} pending={P('groupes')} />
        {item(UserRound, t('Users'), 'utilisateurs')}
        {item(UsersIcon, t('Groups'), 'groupes')}
        {item(KeyRound, t('Directory'), 'annuaire')}
      </div>
      <div>
        <NavSection title={t('System')} pending={P('mises-a-jour')} />
        {item(Globe, t('Server'), 'adresses')}
        {item(EthernetPort, t('Network'), 'reseau')}
        {item(Clock, t('Synchro'), 'horloge')}
        {item(FLOW_ICON.sdi, t('Video cards'), 'cartes')}
        {item(HardDrive, t('Storage'), 'stockage')}
        {item(GpuIcon, 'GPU', 'gpu')}
        {item(FileCog, t('Encoding profiles'), 'profils')}
        {item(ToggleRight, t('Features'), 'fonctions')}
        {item(BrainCircuit, t('AI'), 'ia')}
        {item(Gauge, t('Capacities'), 'tests')}
        {item(CloudDownload, t('Updates'), 'mises-a-jour', { count: upd.n })}
        {item(Archive, t('Backups'), 'sauvegardes')}
        {item(ServersIcon, t('Cluster'), 'serveurs')}
      </div>
    </>
  );
}

/** Le titre d'une page que la maquette ne montre pas. */
const TITLES: Record<string, () => string> = {
  routage: () => t('Routing'),
  entrees: () => t('Inputs'),
  sorties: () => t('Outputs'),
  mos: () => 'MOS',
  bibliotheque: () => t('Library'),
  alertes: () => t('Alerts'),
  journal: () => t('Journal'),
  notifications: () => t('Notifications'),
  utilisateurs: () => t('Users'),
  annuaire: () => t('Directory'),
  adresses: () => t('Server'),
  reseau: () => t('Network'),
  horloge: () => t('Synchro'),
  cartes: () => t('Video cards'),
  stockage: () => t('Storage'),
  gpu: () => 'GPU',
  profils: () => t('Encoding profiles'),
  fonctions: () => t('Features'),
  ia: () => t('AI'),
  tests: () => t('Capacities'),
  sauvegardes: () => t('Backups'),
  serveurs: () => t('Cluster'),
};

function Page() {
  const page = useNav((s) => s.page);
  if (page === 'serveur') return <OverviewPage />;
  if (page === 'regies') return <RoomsPage />;
  if (page === 'groupes') return <GroupsPage />;
  if (page === 'mises-a-jour') return <UpdatesPage />;
  const app = page.startsWith('app:') ? APPS.find((a) => `app:${a.id}` === page) : null;
  return <PageHero title={app ? app.name : (TITLES[page]?.() ?? page)} />;
}

function App() {
  return (
    <div className="st-app">
      <Bar />
      <div className="st-content">
        <SidePage nav={<Nav />} className="core-settings">
          <Page />
        </SidePage>
      </div>
      <ContextMenuHost />
      <DialogHost />
      <Toasts />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
