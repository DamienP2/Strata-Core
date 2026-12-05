// Les réglages en deux niveaux : un sélecteur en tête du menu passe du Core (Réglages du serveur) à
// une appli installée. Le menu d'une appli : ce qui est commun à toutes (Vue d'ensemble, Accès et
// droits, Stockage), puis ses sections à elle (qu'elle décrit et que le Core affiche).
import { Suspense, lazy, useEffect } from 'react';
import { ArrowUpRight } from 'lucide-react';
import { SidePage, t } from '@strata/ui';
import { appIcon, plainName } from '../icons';
import { navigate } from '../router';
import { remember } from '../remember';
import { AppPage, open as openApp, type AppInfo } from './Library';
import type { Job } from './Install';
import { AccessTab, RightsPage } from './AppAccess';
import { AppFramePage, OwnSectionPage, StoragePageOfApp, ownSections, useConf, useOwnSettings } from './AppSettings';
const AppMosPage = lazy(() => import('./Mos').then((m) => ({ default: m.AppMosPage })));

/** Les réglages d'une appli : son menu et la page choisie. */
export function AppScope({ app, section, nav, core, job, setActive, restart, reload }: {
  app: AppInfo;
  section: string;
  /** Le menu des réglages (le même partout : l'appli y est, avec les autres). */
  nav: React.ReactNode;
  core: string;
  job?: Job;
  setActive: (a: AppInfo, on: boolean) => void;
  restart: (a: AppInfo) => Promise<void>;
  reload: () => Promise<void>;
}) {
  const { view, error: confError, reload: reloadConf } = useConf(app.id);
  const declared = !!view?.manifest.settings && app.active && app.run.answers;
  const { doc, error, setDoc } = useOwnSettings(app.id, declared);
  const own = ownSections(doc);
  const m = view?.manifest;
  const hasStorage = !!m && (m.storage?.length ?? 0) > 0;
  const to = (s: string) => {
    remember(`app.${app.id}`, s);
    navigate(`/reglages/applis/${app.id}${s ? `/${s}` : ''}`);
  };
  // Les pages de l'appli, en onglets : les communes, puis les siennes.
  const tabs: { id: string; label: string }[] = [
    { id: '', label: t('Overview') },
    ...((m?.rights?.length ?? 0) > 0 ? [{ id: 'droits', label: t('Rights') }] : []),
    { id: 'acces', label: t('Access') },
    ...(hasStorage ? [{ id: 'stockage', label: t('Storage') }] : []),
    ...own.map((x) => ({ id: x.id, label: x.name })),
    ...(m?.mos ? [{ id: 'mos', label: 'MOS' }] : []),
  ];
  // Un lien gardé vers une section rangée ailleurs depuis (Rédaction) : l'aperçu.
  const lost = !!doc && !!view && section !== '' && !tabs.some((x) => x.id === section);
  useEffect(() => {
    if (lost) to('');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lost]);
  const AIcon = appIcon(app.icon);
  const head = (
    <>
      <div className="core-apphead">
        <span className={`core-app-icon big ${app.active ? '' : 'off'}`}>
          <AIcon size={26} />
        </span>
        <div>
          <h1>{plainName(app.name)}</h1>
          <p className="st-muted st-mono">
            {app.version} · {app.url}
          </p>
        </div>
        <div className="st-spacer" />
        {app.active && (
          <button type="button" className="st-btn primary" disabled={!app.run.answers} onClick={() => openApp(app)}>
            <ArrowUpRight size={14} /> {t('Open')}
          </button>
        )}
      </div>
      <div className="core-ptabs" role="tablist" aria-label={t('Pages of {app}', { app: plainName(app.name) })}>
        {tabs.map((x) => (
          <button key={x.id || 'overview'} type="button" role="tab" aria-selected={section === x.id} className={section === x.id ? 'on' : ''} onClick={() => to(x.id)}>
            {x.label}
          </button>
        ))}
      </div>
      {m?.settings && !declared && <p className="st-muted core-ptabs-note">{t('Its own settings are shown once the app runs.')}</p>}
      {declared && error && <p className="st-muted core-ptabs-note">{t('The app does not answer: its own settings cannot be shown.')}</p>}
    </>
  );
  let page: React.ReactNode = null;
  if (section === '') page = <AppPage app={app} core={core} job={job} setActive={setActive} restart={restart} reload={reload} />;
  else if (!view) page = confError ? <p className="st-muted">{confError}</p> : null;
  else if (section === 'droits') page = <RightsPage id={app.id} appName={plainName(app.name)} view={view} reload={reloadConf} />;
  else if (section === 'acces') page = <AccessTab id={app.id} appName={plainName(app.name)} view={view} reload={reloadConf} />;
  else if (section === 'mos' && m?.mos) page = <AppMosPage id={app.id} doc={doc} setDoc={setDoc} />;
  else if (section === 'stockage') page = <StoragePageOfApp id={app.id} appName={plainName(app.name)} view={view} reload={reloadConf} doc={doc} setDoc={setDoc} />;
  else {
    const s = own.find((x) => x.id === section);
    if (s?.page) page = <AppFramePage key={s.id} url={new URL(s.page, app.url).href} title={s.name} />;
    else if (s && doc) page = <OwnSectionPage key={s.id} id={app.id} appName={plainName(app.name)} section={s} doc={doc} setDoc={setDoc} sources={view?.sources} />;
  }
  return (
    <SidePage nav={nav} className="core-settings">
      {head}
      <Suspense fallback={null}>{page}</Suspense>
    </SidePage>
  );
}
