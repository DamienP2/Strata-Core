// Les réglages du serveur (administrateurs), rangés par objet comme dans la maquette C : Ce serveur
// (vue d'ensemble, nom et adresses, HTTPS), Applis (la Bibliothèque, puis une page par appli installée)
// et Personnes (Utilisateurs, Groupes, Annuaire). Les autres sections viendront avec leurs briques
// Matériel (Cartes SDI, NDI, ST 2110, Réseau, GPU, Horloge) ; Santé (Ressources, Journal, Alertes, SNMP).
import { Activity, Archive, BellRing, Clock, LogIn, LogOut, Gpu as GpuIcon, Server as ServersIcon, Network as SnmpIcon, CloudDownload, Disc, ScrollText, EthernetPort as Ethernet, Globe, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, Lock, MonitorPlay, Radio, ToggleRight, Users as UsersIcon, UsersRound, Waves } from 'lucide-react';
import { Suspense, lazy, useEffect, useState } from 'react';
import { NavItem, NavSection, SidePage, t } from '@strata/ui';
import { navigate } from '../router';
import { Library, useApps } from './Library';
import { AppScope } from './AppScope';
import { appIcon } from '../icons';
import { Directory } from './Directory';
import { Groups } from './Groups';
import { Users } from './Users';
import { Addresses, Https, Overview } from './Server';
import { Updates } from './Updates';
import { Backups } from './Backups';
import { StoragePage } from './Storage';
import { DisksPage } from './Disks';
import { Servers } from './Servers';
import { FeaturesPage, featureOn, loadFeatures, useFeatures } from './Features';
// Le matériel (et three.js, pour ses cartes en 3D) n'est chargé qu'en ouvrant ses pages.
const hw = () => import('./hardware/Hardware');
const SdiPage = lazy(() => hw().then((m) => ({ default: m.SdiPage })));
const NdiPage = lazy(() => hw().then((m) => ({ default: m.NdiPage })));
// La page ST 2110 et celle de Dante (AES67) : à part.
const st2110 = () => import('./hardware/St2110');
const St2110Page = lazy(() => st2110().then((m) => ({ default: m.St2110Page })));
const DantePage = lazy(() => st2110().then((m) => ({ default: m.DantePage })));
const PatternsPage = lazy(() => import('./Patterns').then((m) => ({ default: m.PatternsPage })));
const SourcesAll = lazy(() => import('./SourcesAll').then((m) => ({ default: m.SourcesAll })));
const NetworkPage = lazy(() => hw().then((m) => ({ default: m.NetworkPage })));
const ClockPage = lazy(() => hw().then((m) => ({ default: m.ClockPage })));
const StreamsPage = lazy(() => import('./Streams').then((m) => ({ default: m.StreamsPage })));
const GpuPage = lazy(() => import('./hardware/Gpu').then((m) => ({ default: m.GpuPage })));
// La santé (et ses courbes) aussi.
const ResourcesPage = lazy(() => import('./health/Resources').then((m) => ({ default: m.ResourcesPage })));
const AlertsPage = lazy(() => import('./health/Alerts').then((m) => ({ default: m.AlertsPage })));
const SnmpPage = lazy(() => import('./health/Snmp').then((m) => ({ default: m.SnmpPage })));
const JournalPage = lazy(() => import('./health/Journal').then((m) => ({ default: m.JournalPage })));
import { api } from '../api';
import { recall, remember } from '../remember';

/** `path` : ce qui suit /reglages/ (« serveur », « adresses », « https », « bibliotheque », « applis/livecut », « utilisateurs »…). */
export function Settings({ path }: { path: string }) {
  const { apps, core, jobs, reload, setActive, restart, dismiss } = useApps();
  // Le nombre de mises à jour qui attendent (dernière recherche), relu à chaque page.
  const [pending, setPending] = useState(0);
  // Les problèmes en cours (Santé › Alertes).
  const [problems, setProblems] = useState(0);
  useEffect(() => {
    api<{ count: number }>('GET', '/api/updates')
      .then((u) => setPending(u.count))
      .catch(() => {});
    api<{ active: unknown[] }>('GET', '/api/health/alerts')
      .then((a) => setProblems(a.active.length))
      .catch(() => {});
  }, [path]);
  // Les fonctions coupées n'ont plus leur page.
  const features = useFeatures((s) => s.list);
  useEffect(() => {
    void loadFeatures();
  }, []);
  // `applis/<id>` et `applis/<id>/<section>` : les réglages d'une appli.
  const [appId, appSection] = path.startsWith('applis/') ? [path.split('/')[1], path.split('/').slice(2).join('/')] : [null, ''];
  const app = appId ? apps?.find((a) => a.id === appId) : undefined;
  // Les types de sources et de destinations (les onglets des pages Flux), dans le même ordre des deux côtés.
  const flowKinds: { key: string; label: string }[] = [
    { key: 'sdi', label: 'SDI' },
    ...(featureOn(features, 'st2110') ? [{ key: 'st2110', label: 'ST 2110' }] : []),
    ...(featureOn(features, 'ndi') ? [{ key: 'ndi', label: 'NDI' }] : []),
    ...(featureOn(features, 'streams') ? [{ key: 'flux', label: t('Network streams') }] : []),
    ...(featureOn(features, 'dante') ? [{ key: 'dante', label: 'Dante' }] : []),
  ];
  const firstKind = flowKinds[0]?.key ?? 'sdi';
  // L'onglet laissé de chaque côté (Sources : les mires en plus), retrouvé en y revenant.
  const lastKind = (side: 'sources' | 'destinations') => {
    const k = recall(`flux.${side}`, firstKind);
    return flowKinds.some((x) => x.key === k) || (side === 'sources' && (k === 'mires' || k === 'toutes')) ? k : side === 'sources' ? 'toutes' : firstKind;
  };
  useEffect(() => {
    const m = /^(sources|destinations)\/([a-z0-9]+)$/.exec(path);
    if (m) remember(`flux.${m[1]}`, m[2]);
  }, [path]);
  const fixed = isFixed(path);
  const nav = (
    <>
      <div>
        <NavSection title={t('This server')} />
        <NavItem icon={LayoutDashboard} label={t('Overview')} on={path === 'serveur'} onClick={() => navigate('/reglages/serveur')} />
        <NavItem icon={Globe} label={t('Name and addresses')} on={path === 'adresses'} onClick={() => navigate('/reglages/adresses')} />
        <NavItem icon={Lock} label="HTTPS" on={path === 'https'} onClick={() => navigate('/reglages/https')} />
        <NavItem icon={ServersIcon} label={t('Servers')} on={path === 'serveurs'} onClick={() => navigate('/reglages/serveurs')} />
        <NavItem icon={ToggleRight} label={t('Features')} on={path === 'fonctions'} onClick={() => navigate('/reglages/fonctions')} />
        <NavItem icon={CloudDownload} label={t('Updates')} on={path === 'mises-a-jour'} onClick={() => navigate('/reglages/mises-a-jour')} count={pending || undefined} />
        <NavItem icon={Archive} label={t('Backups')} on={path === 'sauvegardes'} onClick={() => navigate('/reglages/sauvegardes')} />
      </div>
      <div>
        <NavSection title={t('Storage')} />
        <NavItem icon={Disc} label={t('Disks')} on={path === 'disques'} onClick={() => navigate('/reglages/disques')} />
        <NavItem icon={HardDrive} label={t('Storage servers')} on={path === 'stockage'} onClick={() => navigate('/reglages/stockage')} />
      </div>
      <div>
        <NavSection title={t('Flows')} />
        <NavItem icon={LogIn} label={t('Sources')} on={path === 'sources' || path.startsWith('sources/') || path === 'flux' || path === 'dante'} onClick={() => navigate(`/reglages/sources/${lastKind('sources')}`)} />
        <NavItem icon={LogOut} label={t('Destinations')} on={path === 'destinations' || path.startsWith('destinations/')} onClick={() => navigate(`/reglages/destinations/${lastKind('destinations')}`)} />
      </div>
      <div>
        <NavSection title={t('Apps')} />
        <NavItem icon={LayoutGrid} label={t('Library')} on={!appId && !fixed} onClick={() => navigate('/reglages/bibliotheque')} count={apps?.length} />
        {(apps ?? []).map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} on={appId === a.id} onClick={() => { const s = recall(`app.${a.id}`, ''); navigate(`/reglages/applis/${a.id}${s ? `/${s}` : ''}`); }} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware and sync')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} on={path === 'sdi'} onClick={() => navigate('/reglages/sdi')} />
        <NavItem icon={Ethernet} label={t('Network')} on={path === 'reseau'} onClick={() => navigate('/reglages/reseau')} />
        {featureOn(features, 'st2110') && <NavItem icon={Waves} label={t('ST 2110 media network')} on={path === 'st2110'} onClick={() => navigate('/reglages/st2110')} />}
        {featureOn(features, 'ndi') && <NavItem icon={Radio} label={t('NDI network')} on={path === 'ndi'} onClick={() => navigate('/reglages/ndi')} />}
        <NavItem icon={GpuIcon} label="GPU" on={path === 'gpu'} onClick={() => navigate('/reglages/gpu')} />
        <NavItem icon={Clock} label={t('Synchro')} on={path === 'horloge'} onClick={() => navigate('/reglages/horloge')} />
      </div>
      <div>
        <NavSection title={t('Health')} />
        <NavItem icon={Activity} label={t('Resources')} on={path === 'ressources'} onClick={() => navigate('/reglages/ressources')} />
        <NavItem icon={ScrollText} label={t('Journal')} on={path === 'journal'} onClick={() => navigate('/reglages/journal')} />
        <NavItem icon={BellRing} label={t('Alerts')} on={path === 'alertes'} onClick={() => navigate('/reglages/alertes')} count={problems || undefined} />
        <NavItem icon={SnmpIcon} label="SNMP" on={path === 'snmp'} onClick={() => navigate('/reglages/snmp')} />
      </div>
      <div>
        <NavSection title={t('People')} />
        <NavItem icon={UsersIcon} label={t('Users')} on={path === 'utilisateurs'} onClick={() => navigate('/reglages/utilisateurs')} />
        <NavItem icon={UsersRound} label={t('Groups')} on={path === 'groupes'} onClick={() => navigate('/reglages/groupes')} />
        <NavItem icon={KeyRound} label={t('Directory')} on={path === 'annuaire'} onClick={() => navigate('/reglages/annuaire')} />
      </div>
    </>
  );
  if (apps && app) {
    return <AppScope app={app} section={appSection} nav={nav} core={core} job={jobs.find((j) => j.app === app.id)} setActive={setActive} restart={restart} reload={reload} />;
  }

  let page: React.ReactNode = null;
  let toFirst = false;
  if (path === 'serveur') page = <Overview apps={apps} />;
  else if (path === 'adresses') page = <Addresses />;
  else if (path === 'https') page = <Https />;
  else if (path === 'serveurs') page = <Servers />;
  else if (path === 'fonctions') page = <FeaturesPage />;
  // Sources et destinations, par type ; le matériel (cartes SDI, réseau média 2110, NDI) à part.
  // Les flux : Sources et Destinations, un onglet par type (sans type : le premier).
  else if (path === 'sources' || path === 'destinations') toFirst = true;
  else if (path === 'sources/sdi') page = <SdiPage only="inputs" />;
  else if (path === 'sources/mires') page = <PatternsPage />;
  else if (path === 'sources/toutes') page = <SourcesAll />;
  else if (path === 'destinations/sdi') page = <SdiPage only="outputs" />;
  else if (path === 'sources/st2110') page = <St2110Page only="input" />;
  else if (path === 'destinations/st2110') page = <St2110Page only="output" />;
  else if (path === 'sources/ndi') page = <NdiPage only="sources" />;
  else if (path === 'destinations/ndi') page = <NdiPage only="destinations" />;
  else if (path === 'sources/flux' || path === 'flux') page = <StreamsPage only="sources" />;
  else if (path === 'destinations/flux') page = <StreamsPage only="destinations" />;
  else if (path === 'sources/dante' || path === 'dante') page = <DantePage only="sources" />;
  else if (path === 'destinations/dante') page = <DantePage only="destinations" />;
  else if (path === 'sdi') page = <SdiPage only="cards" />;
  else if (path === 'ndi') page = <NdiPage only="settings" />;
  else if (path === 'st2110') page = <St2110Page only="settings" />;
  else if (path === 'reseau') page = <NetworkPage />;
  else if (path === 'horloge') page = <ClockPage />;
  else if (path === 'gpu') page = <GpuPage />;
  else if (path === 'ressources') page = <ResourcesPage />;
  else if (path === 'journal') page = <JournalPage />;
  else if (path === 'alertes') page = <AlertsPage onCount={setProblems} />;
  else if (path === 'snmp') page = <SnmpPage />;
  else if (path === 'mises-a-jour') page = <Updates apps={apps} jobs={jobs} reloadApps={reload} onCount={setPending} />;
  else if (path === 'sauvegardes') page = <Backups />;
  else if (path === 'stockage') page = <StoragePage />;
  else if (path === 'disques') page = <DisksPage />;
  else if (path === 'utilisateurs') page = <Users />;
  else if (path === 'groupes') page = <Groups />;
  else if (path === 'annuaire') page = <Directory />;
  else if (apps) page = <Library apps={apps} jobs={jobs} setActive={setActive} reload={reload} dismiss={dismiss} />;


  // Une page de flux : ses onglets (les types) au-dessus.
  const flow = /^(sources|destinations)(\/|$)/.exec(path) || path === 'flux' || path === 'dante';
  const side = path.startsWith('destinations') ? 'destinations' : 'sources';
  const kind = path.includes('/') ? path.split('/')[1] : path === 'flux' || path === 'dante' ? path : firstKind;

  return (
    <SidePage nav={nav} className={`core-settings${flow ? " core-flow" : ""}`}>
      {flow && <FlowTabs side={side} kind={kind} kinds={side === 'sources' ? [{ key: 'toutes', label: t('All') }, ...flowKinds, { key: 'mires', label: t('Test patterns') }] : flowKinds} />}
      {toFirst && <Redirect to={`/reglages/${side}/${lastKind(side)}`} />}
      <Suspense fallback={null}>{page}</Suspense>
    </SidePage>
  );
}

/** Va à une autre page (une fois affichée). */
function Redirect({ to }: { to: string }) {
  useEffect(() => navigate(to, true), [to]);
  return null;
}

/** Les pages qui ne sont pas celles d'une appli (le reste mène à la Bibliothèque). */
function isFixed(path: string): boolean {
  if (/^(sources|destinations)(\/|$)/.test(path)) return true;
  return ['sdi', 'ndi', 'dante', 'st2110', 'flux', 'reseau', 'gpu', 'horloge', 'ressources', 'journal', 'alertes', 'snmp', 'serveurs', 'fonctions', 'serveur', 'adresses', 'https', 'mises-a-jour', 'sauvegardes', 'stockage', 'disques', 'utilisateurs', 'groupes', 'annuaire'].includes(path);
}

/** Les onglets d'une page de flux : un par type (SDI, ST 2110, NDI, flux réseau, Dante). */
function FlowTabs({ side, kind, kinds }: { side: string; kind: string; kinds: { key: string; label: string }[] }) {
  return (
    <div className="core-ptabs" role="tablist" aria-label={side === 'sources' ? t('Kinds of sources') : t('Kinds of destinations')}>
      {kinds.map((k) => (
        <button key={k.key} type="button" role="tab" aria-selected={k.key === kind} className={k.key === kind ? 'on' : ''} onClick={() => navigate(`/reglages/${side}/${k.key}`)}>
          {k.label}
        </button>
      ))}
    </div>
  );
}
