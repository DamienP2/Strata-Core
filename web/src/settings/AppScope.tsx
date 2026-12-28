// Les réglages en deux niveaux : un sélecteur en tête du menu passe du Core (Réglages du serveur) à
// un plugin installé. Ses onglets : ceux de tous (Aperçu, Droits, Fichiers s'il a des espaces, des
// serveurs où il lit ou où il envoie), Flux (s'il a des entrées ou des sorties : le Routage réduit à lui),
// puis ses sections à lui
// (qu'il décrit et que le Core affiche).
import { Suspense, useEffect } from 'react';
import { ArrowUpRight } from 'lucide-react';
import { SidePage, t } from '@strata/ui';
import { plainName } from '../icons';
import { navigate } from '../router';
import { remember, useRememberedTab } from '../remember';
import { usePendingAt } from '../changes/store';
import { ActiveSwitch, AppPage, open as openApp, type AppInfo } from './Library';
import type { Job } from './Install';
import { RightsPage } from './AppAccess';
import { PageHero } from './PageHero';
import { PageGuard } from './PageGuard';
import { AppFramePage, SettingsTab, StoragePageOfApp, fieldSections, pageSections, useConf, useOwnSettings } from './AppSettings';
import { ControlPage, hasApi, hasControl, useControl } from './AppControl';
import { FlowsTab } from './AppFlows';
import { LinkAllButton } from './routing/LinkAll';
import { StudiosPage } from './studios/Studios';

/** Les réglages d'une appli : son menu et la page choisie. */
export function AppScope({ app, section, nav, core, job, setActive, restart, reload }: {
  app: AppInfo;
  section: string;
  /** Le menu des réglages (le même partout : l'appli y est, avec les autres). */
  nav: React.ReactNode;
  core: string;
  job?: Job;
  setActive: (a: AppInfo, on: boolean) => Promise<void>;
  restart: (a: AppInfo) => Promise<void>;
  reload: () => Promise<void>;
}) {
  const { view, error: confError, reload: reloadConf } = useConf(app.id);
  const declared = !!view?.manifest.settings && app.active && app.run.answers;
  const { doc, error, setDoc } = useOwnSettings(app.id, declared);
  const m = view?.manifest;
  const fields = fieldSections(doc);
  const pages = pageSections(doc);
  const ctl = hasControl(m?.control);
  const apiOn = hasApi(m?.api);
  const control = useControl(app.id, ctl || apiOn);
  const hasStorage = !!m && ((m.storage?.length ?? 0) > 0 || !!m.sends || !!m.reads);
  // Une page de l'appli qui règle ses entrées et ses sorties (`flows`) : pas d'onglet Flux.
  const flowsPage = pages.find((x) => x.flows);
  const hasFlows = !!m && (!!m.inputs || !!m.outputs) && !flowsPage;
  // Le plugin qui fait tourner les studios (`[studios]`) les règle ici ; son onglet Flux est studio par studio.
  const studios = app.active && !!app.studios;
  const [studio, setStudio] = useRememberedTab<string>('studios.sel', '');
  const waiting = usePendingAt();
  const P = (s: string) => waiting(`/reglages/applis/${app.id}/${s}`);
  const to = (s: string) => {
    remember(`app.${app.id}`, s);
    navigate(`/reglages/applis/${app.id}${s ? `/${s}` : ''}`);
  };
  // Les pages de l'appli, en onglets : les communes, puis les siennes.
  const tabs: { id: string; label: string; pending?: number }[] = [
    { id: '', label: t('General') },
    ...(studios
      ? [
          { id: 'studios', label: 'Studios', pending: P('studios') },
          { id: 'appareils', label: t('Devices'), pending: P('appareils') },
        ]
      : []),
    { id: 'droits', label: t('Rights') },
    ...(hasStorage ? [{ id: 'fichiers', label: t('Files') }] : []),
    ...(hasFlows ? [{ id: 'flux', label: t('Flows') }] : []),
    ...(fields.length ? [{ id: 'reglages', label: t('Settings') }] : []),
    ...pages.map((x) => ({ id: x.id, label: x.name })),
    // Un seul onglet pour les ports (`[control]`) et l'API (`[api]`).
    ...(ctl || apiOn ? [{ id: 'controle', label: t('Control') }] : []),
  ];
  // Un lien gardé vers une section rangée ailleurs depuis (Rédaction) : l'aperçu ; vers l'ancien
  // onglet Accès ou Stockage : Fichiers (ses envois y sont), sinon l'aperçu.
  const lost = !!doc && !!view && section !== '' && !tabs.some((x) => x.id === section);
  useEffect(() => {
    if ((section === 'acces' || section === 'stockage') && view) to(hasStorage ? 'fichiers' : '');
    // L'ancien onglet Sorties : Flux.
    else if ((section === 'outputs' || (section === 'flux' && flowsPage)) && m) to(hasFlows ? 'flux' : (flowsPage?.id ?? ''));
    // L'ancien onglet API : dans Contrôle.
    else if (section === 'api' && m) to(ctl || apiOn ? 'controle' : '');
    // Une section de champs (l'ancien onglet) : ses cartes sont dans Réglages.
    else if (lost) to(fields.some((x) => x.id === section) ? 'reglages' : '');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lost, section, !!view]);
  const head = (
    <>
      <PageHero
        title={plainName(app.name)}
        side={<ActiveSwitch app={app} setActive={setActive} />}
        sub={`${app.version} · ${app.url}`}
        actions={
          app.active && (
            <>
              {section === 'flux' && !!m?.inputs && <LinkAllButton plugin={studios ? `p:${app.id}/${studio}` : app.id} />}
              <button type="button" className="st-btn primary" disabled={!app.run.answers} onClick={() => openApp(app)}>
                <ArrowUpRight size={14} /> {t('Open')}
              </button>
            </>
          )
        }
        tabs={tabs}
        value={section}
        onTab={to}
        tabsLabel={t('Pages of {app}', { app: plainName(app.name) })}
      />
      {m?.settings && !declared && <p className="st-muted core-ptabs-note">{t('Its own settings are shown once the app runs.')}</p>}
      {declared && error && <p className="st-muted core-ptabs-note">{t('The app does not answer: its own settings cannot be shown.')}</p>}
    </>
  );
  let page: React.ReactNode = null;
  if (section === '') page = <AppPage app={app} core={core} job={job} restart={restart} reload={reload} />;
  else if (!view) page = confError ? <p className="st-muted">{confError}</p> : null;
  else if (section === 'droits') page = <RightsPage id={app.id} appName={plainName(app.name)} view={view} reload={reloadConf} />;
  else if (section === 'fichiers') page = <StoragePageOfApp id={app.id} appName={plainName(app.name)} view={view} doc={doc} setDoc={setDoc} />;
  else if (studios && (section === 'studios' || section === 'appareils' || section === 'flux')) page = <StudiosPage app={app} tab={section} sel={studio} setSel={setStudio} />;
  else if (section === 'flux') page = <FlowsTab key={app.id} app={app} />;
  else if (section === 'reglages') page = doc ? <SettingsTab id={app.id} doc={doc} setDoc={setDoc} sources={view?.sources} /> : null;
  else if (section === 'controle') page = control.view ? <ControlPage app={app} view={control.view} apply={control.apply} reload={control.reload} control={ctl} api={apiOn} /> : null;
  else {
    const s = pages.find((x) => x.id === section);
    if (s?.page) page = <AppFramePage key={s.id} url={new URL(s.page, app.url).href} title={s.name} />;
  }
  return (
    <SidePage nav={nav} className="core-settings">
      {head}
      <PageGuard key={`${app.id}/${section}`}>
        <Suspense fallback={null}>{page}</Suspense>
      </PageGuard>
    </SidePage>
  );
}
