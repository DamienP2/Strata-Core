// Les réglages du serveur (administrateurs), rangés par tâches : Vue d'ensemble ; Exploitation
// (Entrées, Sorties, Mires, Routage, Régies, MOS) ; Plugins (la Bibliothèque, puis une page par plugin) ;
// Surveillance (Alertes, Journal, Notifications : envoi et SNMP) ; Accès (Utilisateurs, Groupes,
// Annuaire) ; Système (Serveur, Réseau, Synchro, Cartes vidéo, Stockage, GPU, Profils d'encodage,
// Fonctions, IA, Capacités, Mises à jour, Sauvegardes, Cluster). Chaque réglage n'a qu'une page ; les
// anciennes adresses (les pages par type de flux, Gestion des flux…) y mènent (nav.ts).
import { Archive, AudioWaveform, BellRing, BrainCircuit, Clock, DoorOpen, Gpu as GpuIcon, Server as ServersIcon, CloudDownload, ScrollText, EthernetPort as Ethernet, Gauge, Globe, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, LogIn, LogOut, Mail, Newspaper, Clapperboard, FileCog, ToggleRight, UserRound, Users as UsersIcon, Waves, Waypoints } from 'lucide-react';
import { Suspense, lazy, useEffect, useState } from 'react';
import { NavItem, NavSection, SidePage, t } from '@strata/ui';
import { HeroTabs } from './PageHero';
import { navigate, useRoute } from '../router';
import { Library, countPluginUpdates, useApps, usePluginUpdates } from './Library';
import { AppScope } from './AppScope';
import { PageGuard } from './PageGuard';
import { appIcon, plainName } from '../icons';
import { Directory } from './Directory';
import { Groups } from './Groups';
import { Users } from './Users';
import { Addresses, Https } from './Server';
import { Updates, updateCount, type UpdatesInfo } from './Updates';
import { Backups } from './Backups';
import { StoragePage } from './Disks';
import { GatePage } from './Gate';
import { StorageServersPage } from './Storage';
import { Servers } from './Servers';
import { FeaturesPage, loadFeatures } from './Features';
import { FLOW_ICON } from './FlowHead';
import { ROUTING } from './routing/model';
import { GEN_PATH, IN_PATH, OUT_PATH, filtersOf, listPath, netTabOf, parseList, redirectOf, type ListId } from './nav';
// Le matériel (et three.js, pour ses cartes en 3D) n'est chargé qu'en ouvrant ses pages.
const hw = () => import('./hardware/Hardware');
const SdiPage = lazy(() => hw().then((m) => ({ default: m.SdiPage })));
const NetworkPage = lazy(() => hw().then((m) => ({ default: m.NetworkPage })));
const ClockPage = lazy(() => hw().then((m) => ({ default: m.ClockPage })));
const FlowListPage = lazy(() => import('./FlowList').then((m) => ({ default: m.FlowListPage })));
const GpuPage = lazy(() => import('./hardware/Gpu').then((m) => ({ default: m.GpuPage })));
const AiPage = lazy(() => import('./Ai').then((m) => ({ default: m.AiPage })));
const TestsPage = lazy(() => import('./Tests').then((m) => ({ default: m.TestsPage })));
// La vue d'ensemble et la santé (et leurs courbes) aussi.
const OverviewPage = lazy(() => import('./health/Overview').then((m) => ({ default: m.OverviewPage })));
const AlertsPage = lazy(() => import('./health/Alerts').then((m) => ({ default: m.AlertsPage })));
const SnmpPage = lazy(() => import('./health/Snmp').then((m) => ({ default: m.SnmpPage })));
const MosPage = lazy(() => import('./Mos').then((m) => ({ default: m.MosPage })));
const StationsPage = lazy(() => import('./stations/Stations').then((m) => ({ default: m.StationsPage })));
const RoutingPage = lazy(() => import('./routing/Routing').then((m) => ({ default: m.RoutingPage })));
/** Les onglets de Système › Profils d'encodage (/reglages/profils/<onglet>). */
const PROFILE_SLUGS = ['video', 'image', 'son'];
/** Les onglets de Surveillance › Journal (/reglages/journal/<onglet>) ; `alertes` : la page Alertes. */
const JOURNAL_TABS = ['direct', 'actions', 'alertes'] as const;
const ProfilesPage = lazy(() => import('./Profiles').then((m) => ({ default: m.ProfilesPage })));
const JournalPage = lazy(() => import('./health/Journal').then((m) => ({ default: m.JournalPage })));
import { api } from '../api';
import { useRevs } from '../resource';
import { useRepeat } from '../poll';
import { recall, remember } from '../remember';
import { usePendingAt } from '../changes/store';

/** `path` : ce qui suit /reglages/ (« serveur », « entrees/sdi », « bibliotheque », « applis/livecut »…). */
export function Settings({ path }: { path: string }) {
  const { apps, core, jobs, reload, setActive, restart, dismiss } = useApps();
  // Le nombre de mises à jour qui attendent (dernière recherche).
  const [pending, setPending] = useState(0);
  // Les alertes en cours.
  const [problems, setProblems] = useState(0);
  const pluginUpdates = usePluginUpdates();
  // Relus dès que les mises à jour, les plugins ou les alertes changent sur le serveur, et de temps en
  // temps (la recherche de chaque jour ne le dit pas).
  const counts = useRevs(['updates', 'alerts', 'apps']);
  useRepeat(counts, 60000, async (alive) => {
    await Promise.allSettled([
      api<UpdatesInfo>('GET', '/api/updates').then((u) => {
        if (!alive()) return;
        setPending(updateCount(u));
        countPluginUpdates(u);
      }),
      api<{ active: unknown[] }>('GET', '/api/health/alerts').then((a) => alive() && setProblems(a.active.length)),
    ]);
  });
  useEffect(() => {
    void loadFeatures();
  }, []);
  const hash = useRoute((s) => s.hash);
  // Une ancre qui nomme un bloc de la page (une alerte y mène : `#seuils`) : il est montré, éclairé.
  useEffect(() => {
    const id = location.hash.slice(1);
    if (!/^[a-z][a-z0-9-]*$/.test(id)) return;
    let n = 0;
    const timer = setInterval(() => {
      const el = document.getElementById(id);
      if (el || ++n > 20) clearInterval(timer);
      if (!el) return;
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      el.classList.add('core-lit');
      setTimeout(() => el.classList.remove('core-lit'), 2400);
    }, 150);
    return () => clearInterval(timer);
  }, [path, hash]);
  // `applis/<id>` et `applis/<id>/<section>` : les réglages d'un plugin.
  const [appId, appSection] = path.startsWith('applis/') ? [path.split('/')[1], path.split('/').slice(2).join('/')] : [null, ''];
  const app = appId ? apps?.find((a) => a.id === appId) : undefined;
  // Entrées et Sorties, filtrées par type (/reglages/entrees/<filtre>).
  const list = parseList(path);
  // /reglages/reseau[/<onglet>]
  const netTab = netTabOf(path);
  // /reglages/journal/<onglet>
  const journalTab = JOURNAL_TABS.find((x) => path === `journal/${x}`) ?? null;
  useEffect(() => {
    if (journalTab && journalTab !== 'alertes') remember('journal', journalTab);
  }, [journalTab]);
  // /reglages/profils/<onglet>
  const profileTab = PROFILE_SLUGS.find((x) => path === `profils/${x}`) ?? null;
  useEffect(() => {
    if (profileTab) remember('profils', profileTab);
  }, [profileTab]);
  const fixed = isFixed(path);
  // Les entrées à onglets : chaque onglet garde son adresse d'avant (les anciens liens y mènent).
  const groups: Record<string, { title: string; tabs: { path: string; label: string; count?: number }[] }> = {
    server: { title: t('Server'), tabs: [{ path: 'adresses', label: t('Name and addresses') }, { path: 'https', label: 'HTTPS' }] },
    storage: { title: t('Storage'), tabs: [{ path: 'stockage', label: t('Volumes') }, { path: 'serveurs-stockage', label: t('File servers') }] },
    notify: { title: t('Notifications'), tabs: [{ path: 'envoi-alertes', label: t('Sending') }, { path: 'snmp', label: 'SNMP' }] },
  };
  const group = Object.keys(groups).find((k) => groups[k].tabs.some((x) => x.path === path)) ?? null;
  useEffect(() => {
    if (group) remember(`grp.${group}`, path);
  }, [group, path]);
  const goGroup = (k: string) => {
    const last = recall(`grp.${k}`, '');
    navigate(`/reglages/${groups[k].tabs.some((x) => x.path === last) ? last : groups[k].tabs[0].path}`);
  };
  // Les changements pas encore enregistrés de chaque page (une pastille ambre), et de chaque section.
  const at = usePendingAt();
  const P = (...pages: string[]) => at(pages.map((x) => `/reglages/${x}`));
  const item = (k: string, icon: typeof Waves, label: string, count?: number) => <NavItem icon={icon} label={label} on={group === k} onClick={() => goGroup(k)} count={count || undefined} pending={P(...groups[k].tabs.map((x) => x.path))} />;
  const page1 = (icon: typeof Waves, label: string, to: string, on: boolean, extra?: { count?: number; pending?: number }) => (
    <NavItem icon={icon} label={label} on={on} onClick={() => navigate(to)} count={extra?.count || undefined} pending={extra?.pending} />
  );
  // Le dernier filtre de chaque liste, s'il en est encore un.
  const lastList = (side: ListId) => {
    const f = recall(`list.${side}`, 'all');
    return listPath(side, (filtersOf(side) as readonly string[]).includes(f) ? f : 'all');
  };
  const nav = (
    <>
      <div>{page1(LayoutDashboard, t('Overview'), '/reglages/serveur', path === 'serveur')}</div>
      <div>
        <NavSection title={t('Operation')} pending={P('postes', 'mos', 'entrees', 'generateur', 'sorties')} />
        {page1(LogIn, t('Inputs'), lastList('in'), list?.side === 'in', { pending: P('entrees') })}
        {page1(LogOut, t('Outputs'), lastList('out'), list?.side === 'out', { pending: P('sorties') })}
        {page1(AudioWaveform, t('Test patterns'), lastList('gen'), list?.side === 'gen', { pending: P('generateur') })}
        {page1(Waypoints, t('Routing'), ROUTING, path === 'flux/routage')}
        {page1(Clapperboard, t('Stations'), '/reglages/postes', path === 'postes', { pending: P('postes') })}
        {page1(Newspaper, 'MOS', '/reglages/mos', path === 'mos', { pending: P('mos') })}
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} on={!appId && !fixed} onClick={() => navigate('/reglages/bibliotheque')} count={pluginUpdates || undefined} />
        {(apps ?? []).map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={plainName(a.name)} on={appId === a.id} pending={P(`applis/${a.id}`)} onClick={() => { const s = recall(`app.${a.id}`, ''); navigate(`/reglages/applis/${a.id}${s ? `/${s}` : ''}`); }} />
        ))}
      </div>
      <div>
        <NavSection title={t('Monitoring')} pending={P('envoi-alertes', 'snmp')} />
        {page1(BellRing, t('Alerts'), '/reglages/journal/alertes', journalTab === 'alertes', { count: problems })}
        {page1(ScrollText, t('Journal'), `/reglages/journal/${recall('journal', 'direct') === 'actions' ? 'actions' : 'direct'}`, journalTab === 'direct' || journalTab === 'actions')}
        {item('notify', Mail, t('Notifications'))}
      </div>
      <div>
        <NavSection title={t('Access')} pending={P('utilisateurs', 'groupes', 'annuaire')} />
        {page1(UserRound, t('Users'), '/reglages/utilisateurs', path === 'utilisateurs', { pending: P('utilisateurs') })}
        {page1(UsersIcon, t('Groups'), '/reglages/groupes', path === 'groupes', { pending: P('groupes') })}
        {page1(KeyRound, t('Directory'), '/reglages/annuaire', path === 'annuaire', { pending: P('annuaire') })}
      </div>
      <div>
        <NavSection title={t('System')} pending={P('adresses', 'https', 'serveurs', 'reseau', 'gate', 'cartes', 'gpu', 'horloge', 'profils', 'fonctions', 'ia', 'tests', 'mises-a-jour', 'sauvegardes', 'stockage', 'serveurs-stockage')} />
        {item('server', Globe, t('Server'))}
        {page1(Ethernet, t('Network'), '/reglages/reseau', netTab !== null, { pending: P('reseau') })}
        {page1(DoorOpen, 'Gate', '/reglages/gate', path === 'gate', { pending: P('gate') })}
        {page1(Clock, t('Synchro'), '/reglages/horloge', path === 'horloge', { pending: P('horloge') })}
        {page1(FLOW_ICON.sdi, t('Video cards'), '/reglages/cartes', path === 'cartes', { pending: P('cartes') })}
        {item('storage', HardDrive, t('Storage'))}
        {page1(GpuIcon, 'GPU', '/reglages/gpu', path === 'gpu', { pending: P('gpu') })}
        {page1(FileCog, t('Encoding profiles'), '/reglages/profils', path === 'profils' || path.startsWith('profils/'), { pending: P('profils') })}
        {page1(ToggleRight, t('Features'), '/reglages/fonctions', path === 'fonctions')}
        {page1(BrainCircuit, t('AI'), '/reglages/ia', path === 'ia')}
        {page1(Gauge, t('Capacities'), '/reglages/tests', path === 'tests')}
        {page1(CloudDownload, t('Updates'), '/reglages/mises-a-jour', path === 'mises-a-jour', { count: pending, pending: P('mises-a-jour') })}
        {page1(Archive, t('Backups'), '/reglages/sauvegardes', path === 'sauvegardes', { pending: P('sauvegardes') })}
        {page1(ServersIcon, t('Cluster'), '/reglages/serveurs', path === 'serveurs')}
      </div>
    </>
  );
  if (apps && app) {
    return <AppScope app={app} section={appSection} nav={nav} core={core} job={jobs.find((j) => j.app === app.id)} setActive={setActive} restart={restart} reload={reload} />;
  }

  let page: React.ReactNode = null;
  // Une ancienne adresse : la page qui y répond maintenant.
  let redirect: string | null = redirectOf(path, location.hash);
  // Les studios se règlent dans leur plugin.
  if (path === 'studios' && apps) redirect = `/reglages/${apps.some((a) => a.studios) ? `applis/${apps.find((a) => a.studios)?.id}/studios` : 'bibliotheque'}`;
  if (redirect) page = null;
  else if (path === 'serveur') page = <OverviewPage apps={apps} />;
  else if (path === 'adresses') page = <Addresses />;
  else if (path === 'https') page = <Https />;
  else if (path === 'serveurs') page = <Servers />;
  else if (path === 'fonctions') page = <FeaturesPage />;
  else if (path === 'ia') page = <AiPage />;
  else if (path === 'tests') page = <TestsPage />;
  // Le routage : les sources, les plugins, les destinations et leurs liens.
  else if (path === 'flux/routage') page = <RoutingPage />;
  // Entrées, Sorties et Mires : une liste, filtrée par type.
  else if (list) page = <FlowListPage key={list.side} side={list.side} filter={list.filter} />;
  else if (path === 'entrees' || path.startsWith('entrees/')) redirect = IN_PATH;
  else if (path === 'sorties' || path.startsWith('sorties/')) redirect = OUT_PATH;
  else if (path.startsWith('generateur/')) redirect = GEN_PATH;
  else if (netTab) page = <NetworkPage tab={netTab} />;
  else if (path.startsWith('reseau/')) redirect = '/reglages/reseau';
  else if (path === 'gate') page = <GatePage />;
  else if (path === 'horloge') page = <ClockPage />;
  else if (path === 'cartes') page = <SdiPage only="settings" />;
  else if (path === 'gpu') page = <GpuPage />;
  // Le journal : un onglet par adresse (/reglages/journal/<onglet>), celui laissé par défaut.
  else if (journalTab) page = <JournalPage tab={journalTab} />;
  else if (path === 'journal' || path.startsWith('journal/')) redirect = `/reglages/journal/${recall('journal', '') === 'actions' ? 'actions' : 'direct'}`;
  else if (path === 'envoi-alertes') page = <AlertsPage onCount={setProblems} />;
  else if (path === 'snmp') page = <SnmpPage />;
  else if (path === 'mos') page = <MosPage />;
  else if (profileTab) page = <ProfilesPage tab={profileTab} />;
  else if (path === 'profils' || path.startsWith('profils/')) redirect = `/reglages/profils/${PROFILE_SLUGS.find((x) => x === recall('profils', '')) ?? 'video'}`;
  else if (path === 'serveurs-stockage') page = <StorageServersPage />;
  else if (path === 'postes') page = <StationsPage />;
  else if (path === 'mises-a-jour') page = <Updates apps={apps} jobs={jobs} reloadApps={reload} onCount={setPending} />;
  else if (path === 'sauvegardes') page = <Backups />;
  else if (path === 'stockage') page = <StoragePage />;
  else if (path === 'utilisateurs') page = <Users />;
  else if (path === 'groupes') page = <Groups />;
  else if (path === 'annuaire') page = <Directory />;
  else if (apps) page = <Library apps={apps} jobs={jobs} setActive={setActive} reload={reload} dismiss={dismiss} />;

  // Une entrée à onglets : ses onglets, que la page affiche sous son en-tête, et son titre.
  const tabs = group
    ? { tabs: groups[group].tabs.map((x) => ({ id: x.path, label: x.label, count: x.count, pending: P(x.path) })), value: path, onTab: (v: string) => navigate(`/reglages/${v}`), label: groups[group].title, title: groups[group].title }
    : null;
  return (
    <SidePage nav={nav} className="core-settings">
      {redirect && <Redirect to={redirect} />}
      <HeroTabs.Provider value={tabs}>
        <PageGuard key={path}>
          <Suspense fallback={null}>{page}</Suspense>
        </PageGuard>
      </HeroTabs.Provider>
    </SidePage>
  );
}

/** Va à une autre page (une fois affichée). */
function Redirect({ to }: { to: string }) {
  useEffect(() => navigate(to, true), [to]);
  return null;
}

/** Les pages qui ne sont pas celles d'un plugin (le reste mène à la Bibliothèque). */
function isFixed(path: string): boolean {
  if (/^(flux|sources|destinations|redaction|mos|profils|journal|entrees|sorties|generateur|reseau)(\/|$)/.test(path)) return true;
  return ['postes', 'studios', 'regies', 'sdi', 'ndi', 'dante', 'st2110', 'reseau', 'gate', 'gpu', 'horloge', 'cartes', 'ressources', 'alertes', 'envoi-alertes', 'snmp', 'serveurs', 'serveurs-stockage', 'fonctions', 'ia', 'tests', 'serveur', 'adresses', 'https', 'mises-a-jour', 'sauvegardes', 'stockage', 'disques', 'utilisateurs', 'groupes', 'annuaire'].includes(path);
}
