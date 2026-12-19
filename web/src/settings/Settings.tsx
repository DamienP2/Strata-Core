// Les réglages du serveur (administrateurs) : Vue d'ensemble ; Production (Régies, MOS, Profils,
// Serveurs de stockage) ; Flux (2110, SDI, NDI, IP, Mires, Gestion des flux) ; Plugins (la Bibliothèque, puis une page par plugin installé) ; Matériel (Cartes SDI, Réseau,
// GPU, Synchro) ; Surveillance (Journal : direct, actions, alertes ; Envoi des alertes ; SNMP) ; Accès (Personnes, Annuaire) ; Système (Serveur,
// Serveurs, Fonctions, IA, Tests, Mises à jour, Sauvegardes, Stockage). Les entrées à onglets gardent les adresses d'avant.
import { Archive, ArrowLeftRight, BellRing, BrainCircuit, Network as NetworkIcon, Clock, Gpu as GpuIcon, Server as ServersIcon, CloudDownload, ScrollText, ServerCog, EthernetPort as Ethernet, Gauge, Globe, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, Newspaper, MonitorPlay, Clapperboard, FileCog, ToggleRight, Users as UsersIcon, Waves } from 'lucide-react';
import { Suspense, lazy, useEffect, useState } from 'react';
import { NavItem, NavSection, SidePage, t } from '@strata/ui';
import { HeroTabs } from './PageHero';
import { navigate } from '../router';
import { Library, useApps, usePluginUpdates } from './Library';
import { AppScope } from './AppScope';
import { PageGuard } from './PageGuard';
import { appIcon, plainName } from '../icons';
import { Directory } from './Directory';
import { Groups } from './Groups';
import { Users } from './Users';
import { Addresses, Https, Overview } from './Server';
import { Updates, coreUpdateCount, type UpdatesInfo } from './Updates';
import { Backups } from './Backups';
import { StoragePage } from './Disks';
import { StorageServersPage } from './Storage';
import { Servers } from './Servers';
import { FeaturesPage, featureOn, loadFeatures, useFeatures } from './Features';
import { FLOW_ICON, FLOW_KINDS, FLOW_ORDER, flowLabel, flowPath, type FlowKind } from './FlowHead';
import { FLOW_OF, resolveManage, type ManageKind } from './manage';
// Le matériel (et three.js, pour ses cartes en 3D) n'est chargé qu'en ouvrant ses pages.
const hw = () => import('./hardware/Hardware');
const SdiPage = lazy(() => hw().then((m) => ({ default: m.SdiPage })));
const NdiPage = lazy(() => hw().then((m) => ({ default: m.NdiPage })));
// La page ST 2110 et celle de Dante (AES67) : à part.
const st2110 = () => import('./hardware/St2110');
const St2110Page = lazy(() => st2110().then((m) => ({ default: m.St2110Page })));
const PatternsPage = lazy(() => import('./Patterns').then((m) => ({ default: m.PatternsPage })));
const NetworkPage = lazy(() => hw().then((m) => ({ default: m.NetworkPage })));
const ClockPage = lazy(() => hw().then((m) => ({ default: m.ClockPage })));
const StreamsPage = lazy(() => import('./Streams').then((m) => ({ default: m.StreamsPage })));
const GpuPage = lazy(() => import('./hardware/Gpu').then((m) => ({ default: m.GpuPage })));
const AiPage = lazy(() => import('./Ai').then((m) => ({ default: m.AiPage })));
const TestsPage = lazy(() => import('./Tests').then((m) => ({ default: m.TestsPage })));
// La santé (et ses courbes) aussi.
const ResourcesPage = lazy(() => import('./health/Resources').then((m) => ({ default: m.ResourcesPage })));
const AlertsPage = lazy(() => import('./health/Alerts').then((m) => ({ default: m.AlertsPage })));
const SnmpPage = lazy(() => import('./health/Snmp').then((m) => ({ default: m.SnmpPage })));
const MosPage = lazy(() => import('./Mos').then((m) => ({ default: m.MosPage })));
const RoomsPage = lazy(() => import('./Rooms').then((m) => ({ default: m.RoomsPage })));
const ManagePage = lazy(() => import('./Manage').then((m) => ({ default: m.ManagePage })));
/** Les onglets de Production › Profils (/reglages/profils/<onglet>). */
const PROFILE_SLUGS = ['video', 'image', 'son'];
/** Les onglets de Surveillance › Journal (/reglages/journal/<onglet>). */
const JOURNAL_TABS = ['direct', 'actions', 'alertes'] as const;
const ProfilesPage = lazy(() => import('./Profiles').then((m) => ({ default: m.ProfilesPage })));
const JournalPage = lazy(() => import('./health/Journal').then((m) => ({ default: m.JournalPage })));
import { api } from '../api';
import { useRevs } from '../resource';
import { recall, remember } from '../remember';
import { usePendingAt } from '../changes/store';

/** `path` : ce qui suit /reglages/ (« serveur », « adresses », « https », « bibliotheque », « applis/livecut », « utilisateurs »…). */
export function Settings({ path }: { path: string }) {
  const { apps, core, jobs, reload, setActive, restart, dismiss } = useApps();
  // Le nombre de mises à jour qui attendent (dernière recherche), relu à chaque page.
  const [pending, setPending] = useState(0);
  // Les alertes en cours (Journal › Alertes).
  const [problems, setProblems] = useState(0);
  const pluginUpdates = usePluginUpdates(path);
  // Relus à chaque page, et dès que les mises à jour ou les alertes changent sur le serveur.
  const counts = useRevs(['updates', 'alerts']);
  useEffect(() => {
    api<UpdatesInfo>('GET', '/api/updates')
      .then((u) => setPending(coreUpdateCount(u)))
      .catch(() => {});
    api<{ active: unknown[] }>('GET', '/api/health/alerts')
      .then((a) => setProblems(a.active.length))
      .catch(() => {});
  }, [path, counts]);
  // Les fonctions coupées n'ont plus leur page.
  const features = useFeatures((s) => s.list);
  useEffect(() => {
    void loadFeatures();
  }, []);
  // `applis/<id>` et `applis/<id>/<section>` : les réglages d'une appli.
  const [appId, appSection] = path.startsWith('applis/') ? [path.split('/')[1], path.split('/').slice(2).join('/')] : [null, ''];
  const app = appId ? apps?.find((a) => a.id === appId) : undefined;
  // Les flux, par type (ceux dont la fonction est coupée n'y sont pas).
  const kinds = FLOW_ORDER.filter((k) => !FLOW_KINDS[k].feature || featureOn(features, FLOW_KINDS[k].feature!));
  // /reglages/flux/<type>/<onglet>
  const fm = /^flux\/([a-z0-9]+)(?:\/([a-z]+))?$/.exec(path);
  const flowKind = fm && (FLOW_ORDER as string[]).includes(fm[1]) ? (fm[1] as FlowKind) : null;
  const flowTab = flowKind ? (fm![2] ?? null) : null;
  useEffect(() => {
    if (flowKind && flowTab) remember(`flux.${flowKind}`, flowTab);
  }, [flowKind, flowTab]);
  // /reglages/flux/gestion/<entrees|sorties>/<type> (et l'ancienne /reglages/flux/sorties) : les
  // types dont la fonction est en marche.
  const manageKinds: ManageKind[] = ['all', ...(Object.keys(FLOW_OF) as (keyof typeof FLOW_OF)[]).filter((k) => kinds.includes(FLOW_OF[k])), 'plugin'];
  const managed = resolveManage(path, manageKinds, { side: recall('gestion', ''), in: recall('gestion.in', ''), out: recall('gestion.out', '') });
  // /reglages/journal/<onglet>
  const journalTab = JOURNAL_TABS.find((x) => path === `journal/${x}`) ?? null;
  useEffect(() => {
    if (journalTab) remember('journal', journalTab);
  }, [journalTab]);
  // /reglages/profils/<onglet>
  const profileTab = PROFILE_SLUGS.find((x) => path === `profils/${x}`) ?? null;
  useEffect(() => {
    if (profileTab) remember('profils', profileTab);
  }, [profileTab]);
  const fixed = isFixed(path);
  // Les entrées à onglets : chaque onglet garde son adresse d'avant (les anciens liens y mènent).
  const groups: Record<string, { title: string; tabs: { path: string; label: string; count?: number }[] }> = {
    network: {
      title: t('Network'),
      tabs: [
        { path: 'reseau', label: t('Interfaces') },
        ...(featureOn(features, 'st2110') ? [{ path: 'st2110', label: 'ST 2110' }] : []),
        ...(featureOn(features, 'ndi') ? [{ path: 'ndi', label: 'NDI' }] : []),
      ],
    },
    people: { title: t('People'), tabs: [{ path: 'utilisateurs', label: t('Users') }, { path: 'groupes', label: t('Groups') }] },
    server: { title: t('Server'), tabs: [{ path: 'adresses', label: t('Name and addresses') }, { path: 'https', label: 'HTTPS' }] },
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
  const nav = (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} on={path === 'serveur'} onClick={() => navigate('/reglages/serveur')} />
      </div>
      <div>
        <NavSection title={t('Production')} pending={P('regies', 'mos', 'profils', 'serveurs-stockage')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} on={path === 'regies'} onClick={() => navigate('/reglages/regies')} pending={P('regies')} />
        <NavItem icon={Newspaper} label="MOS" on={path === 'mos' || path.startsWith('mos/')} onClick={() => navigate('/reglages/mos')} pending={P('mos')} />
        <NavItem icon={FileCog} label={t('Profiles')} on={path === 'profils' || path.startsWith('profils/')} onClick={() => navigate('/reglages/profils')} pending={P('profils')} />
        <NavItem icon={ServerCog} label={t('Storage servers')} on={path === 'serveurs-stockage'} onClick={() => navigate('/reglages/serveurs-stockage')} pending={P('serveurs-stockage')} />
      </div>
      <div>
        <NavSection title={t('Flows')} pending={P('flux')} />
        {kinds.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} on={flowKind === k} onClick={() => navigate(flowPath(k))} pending={P(`flux/${k}`)} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} on={path === 'flux/gestion' || path.startsWith('flux/gestion/')} onClick={() => navigate('/reglages/flux/gestion')} pending={P('flux/gestion')} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} on={!appId && !fixed} onClick={() => navigate('/reglages/bibliotheque')} count={pluginUpdates || undefined} />
        {(apps ?? []).map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={plainName(a.name)} on={appId === a.id} onClick={() => { const s = recall(`app.${a.id}`, ''); navigate(`/reglages/applis/${a.id}${s ? `/${s}` : ''}`); }} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} pending={P('sdi', 'reseau', 'st2110', 'ndi', 'gpu', 'horloge')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} on={path === 'sdi'} onClick={() => navigate('/reglages/sdi')} pending={P('sdi')} />
        {item('network', Ethernet, t('Network'))}
        <NavItem icon={GpuIcon} label="GPU" on={path === 'gpu'} onClick={() => navigate('/reglages/gpu')} pending={P('gpu')} />
        <NavItem icon={Clock} label={t('Synchro')} on={path === 'horloge'} onClick={() => navigate('/reglages/horloge')} pending={P('horloge')} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} pending={P('envoi-alertes', 'alertes', 'snmp')} />
        <NavItem icon={ScrollText} label={t('Journal')} on={path === 'journal' || path.startsWith('journal/')} onClick={() => navigate('/reglages/journal')} count={problems || undefined} />
        <NavItem icon={BellRing} label={t('Alert sending')} on={path === 'envoi-alertes'} onClick={() => navigate('/reglages/envoi-alertes')} pending={P('envoi-alertes', 'alertes')} />
        <NavItem icon={NetworkIcon} label="SNMP" on={path === 'snmp'} onClick={() => navigate('/reglages/snmp')} pending={P('snmp')} />
      </div>
      <div>
        <NavSection title={t('Access')} pending={P('utilisateurs', 'groupes', 'annuaire')} />
        {item('people', UsersIcon, t('People'))}
        <NavItem icon={KeyRound} label={t('Directory')} on={path === 'annuaire'} onClick={() => navigate('/reglages/annuaire')} pending={P('annuaire')} />
      </div>
      <div>
        <NavSection title={t('System')} pending={P('adresses', 'https', 'serveurs', 'fonctions', 'ia', 'tests', 'mises-a-jour', 'sauvegardes', 'stockage', 'disques')} />
        {item('server', Globe, t('Server'))}
        <NavItem icon={ServersIcon} label={t('Servers')} on={path === 'serveurs'} onClick={() => navigate('/reglages/serveurs')} />
        <NavItem icon={ToggleRight} label={t('Features')} on={path === 'fonctions'} onClick={() => navigate('/reglages/fonctions')} />
        <NavItem icon={BrainCircuit} label={t('AI')} on={path === 'ia'} onClick={() => navigate('/reglages/ia')} />
        <NavItem icon={Gauge} label={t('Tests')} on={path === 'tests'} onClick={() => navigate('/reglages/tests')} />
        <NavItem icon={CloudDownload} label={t('Updates')} on={path === 'mises-a-jour'} onClick={() => navigate('/reglages/mises-a-jour')} count={pending + pluginUpdates || undefined} pending={P('mises-a-jour')} />
        <NavItem icon={Archive} label={t('Backups')} on={path === 'sauvegardes'} onClick={() => navigate('/reglages/sauvegardes')} pending={P('sauvegardes')} />
        <NavItem icon={HardDrive} label={t('Storage')} on={path === 'stockage' || path === 'disques'} onClick={() => navigate('/reglages/stockage')} pending={P('stockage', 'disques')} />
      </div>
    </>
  );
  if (apps && app) {
    return <AppScope app={app} section={appSection} nav={nav} core={core} job={jobs.find((j) => j.app === app.id)} setActive={setActive} restart={restart} reload={reload} />;
  }

  let page: React.ReactNode = null;
  let redirect: string | null = null;
  if (path === 'serveur') page = <Overview apps={apps} jobs={jobs} reload={reload} body={(cards) => <ResourcesPage middle={cards} />} />;
  else if (path === 'ressources') redirect = '/reglages/serveur';
  else if (path === 'adresses') page = <Addresses />;
  else if (path === 'https') page = <Https />;
  else if (path === 'serveurs') page = <Servers />;
  else if (path === 'fonctions') page = <FeaturesPage />;
  else if (path === 'ia') page = <AiPage />;
  else if (path === 'tests') page = <TestsPage />;
  // Gestion des flux : les entrées ou les sorties d'un type, et qui s'en sert.
  else if (managed && 'redirect' in managed) redirect = managed.redirect;
  else if (managed) page = <ManagePage side={managed.side} kind={managed.kind} allowed={manageKinds} />;
  // Les flux, par type : un onglet par sens (la mire : un seul générateur).
  else if (flowKind === 'st2110' && (flowTab === 'senders' || flowTab === 'receivers')) page = <St2110Page only={flowTab === 'senders' ? 'output' : 'input'} />;
  else if (flowKind === 'sdi' && (flowTab === 'in' || flowTab === 'out')) page = <SdiPage only={flowTab === 'in' ? 'inputs' : 'outputs'} />;
  else if (flowKind === 'ndi' && (flowTab === 'sources' || flowTab === 'destinations')) page = <NdiPage only={flowTab} />;
  else if (flowKind === 'ip' && (flowTab === 'sources' || flowTab === 'destinations')) page = <StreamsPage only={flowTab} />;
  else if (flowKind === 'mire' && !flowTab) page = <PatternsPage />;
  // Un type sans onglet (ou un ancien lien) : son onglet laissé.
  else if (path === 'flux' || flowKind || /^(sources|destinations|dante)(\/|$)/.test(path)) redirect = legacyFlow(path, kinds);
  else if (path === 'sdi') page = <SdiPage only="cards" />;
  else if (path === 'ndi') page = <NdiPage only="settings" />;
  else if (path === 'st2110') page = <St2110Page only="settings" />;
  else if (path === 'reseau') page = <NetworkPage />;
  else if (path === 'horloge') page = <ClockPage />;
  else if (path === 'gpu') page = <GpuPage />;
  // Le journal : un onglet par adresse (/reglages/journal/<onglet>), celui laissé par défaut.
  else if (journalTab) page = <JournalPage tab={journalTab} />;
  else if (path === 'journal' || path.startsWith('journal/')) redirect = `/reglages/journal/${JOURNAL_TABS.find((x) => x === recall('journal', '')) ?? 'direct'}`;
  else if (path === 'envoi-alertes') page = <AlertsPage onCount={setProblems} />;
  // L'ancienne page des alertes : leur envoi (la liste est dans Journal › Alertes).
  else if (path === 'alertes') redirect = '/reglages/envoi-alertes';
  else if (path === 'snmp') page = <SnmpPage />;
  else if (path === 'mos') page = <MosPage />;
  else if (profileTab) page = <ProfilesPage tab={profileTab} />;
  else if (path === 'profils' || path.startsWith('profils/')) redirect = `/reglages/profils/${PROFILE_SLUGS.find((x) => x === recall('profils', '')) ?? 'video'}`;
  else if (path === 'serveurs-stockage') page = <StorageServersPage />;
  else if (path === 'regies' || path === 'redaction/regies') {
    if (path === 'regies') page = <RoomsPage />;
    else redirect = '/reglages/regies';
  }
  // Un ancien lien (ses onglets, « Rédaction ») : la page MOS.
  else if (path.startsWith('mos/') || path === 'redaction' || path.startsWith('redaction/')) redirect = '/reglages/mos';
  else if (path === 'mises-a-jour') page = <Updates apps={apps} jobs={jobs} reloadApps={reload} onCount={setPending} />;
  else if (path === 'sauvegardes') page = <Backups />;
  else if (path === 'stockage' || path === 'disques') page = <StoragePage />;
  else if (path === 'utilisateurs') page = <Users />;
  else if (path === 'groupes') page = <Groups />;
  else if (path === 'annuaire') page = <Directory />;
  else if (apps) page = <Library apps={apps} jobs={jobs} setActive={setActive} reload={reload} dismiss={dismiss} />;


  // Une entrée à onglets : ses onglets, que la page affiche sous son en-tête.
  const tabs = group
    ? { tabs: groups[group].tabs.map((x) => ({ id: x.path, label: x.label, count: x.count, pending: P(x.path) })), value: path, onTab: (v: string) => navigate(`/reglages/${v}`), label: groups[group].title }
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

/** Une adresse de flux sans onglet, ou d'avant (Sources / Destinations par type) : la page qui y répond. */
function legacyFlow(path: string, kinds: FlowKind[]): string {
  const [side, k] = path.split('/');
  const kind: FlowKind | undefined =
    side === 'flux' && (FLOW_ORDER as string[]).includes(k) ? (k as FlowKind)
    : side === 'dante' || k === 'dante' || k === 'st2110' ? 'st2110'
    : k === 'sdi' ? 'sdi'
    : k === 'ndi' ? 'ndi'
    : k === 'flux' ? 'ip'
    : k === 'mires' ? 'mire'
    : undefined;
  const to = kind && kinds.includes(kind) ? kind : kinds[0] ?? 'sdi';
  if (side === 'sources' || side === 'dante') return flowPath(to, to === 'st2110' ? 'receivers' : to === 'sdi' ? 'in' : 'sources');
  if (side === 'destinations') return flowPath(to, to === 'st2110' ? 'senders' : to === 'sdi' ? 'out' : 'destinations');
  return flowPath(to);
}

/** Va à une autre page (une fois affichée). */
function Redirect({ to }: { to: string }) {
  useEffect(() => navigate(to, true), [to]);
  return null;
}

/** Les pages qui ne sont pas celles d'une appli (le reste mène à la Bibliothèque). */
function isFixed(path: string): boolean {
  if (/^(flux|sources|destinations|redaction|mos|profils|journal)(\/|$)/.test(path)) return true;
  return ['regies', 'profils', 'sdi', 'ndi', 'dante', 'st2110', 'flux', 'reseau', 'gpu', 'horloge', 'ressources', 'journal', 'alertes', 'envoi-alertes', 'snmp', 'mos', 'serveurs', 'serveurs-stockage', 'fonctions', 'ia', 'tests', 'serveur', 'adresses', 'https', 'mises-a-jour', 'sauvegardes', 'stockage', 'disques', 'utilisateurs', 'groupes', 'annuaire'].includes(path);
}
