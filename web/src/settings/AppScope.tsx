// Les réglages en deux niveaux : un sélecteur en tête du menu passe du Core (Réglages du serveur) à
// une appli installée. Le menu d'une appli : ce qui est commun à toutes (Vue d'ensemble, Accès et
// droits, Stockage), puis ses sections à elle (qu'elle décrit et que le Core affiche).
import { useEffect, useRef, useState } from 'react';
import { ArrowUpRight, Cast, ChevronsUpDown, HardDrive, LayoutDashboard, LayoutGrid, ShieldCheck } from 'lucide-react';
import { FigaroF, NavItem, NavSection, SidePage, t } from '@strata/ui';
import { appIcon } from '../icons';
import { navigate } from '../router';
import { AppPage, serviceTone, type AppInfo } from './Library';
import type { Job } from './Install';
import { AccessPage, OutputsPageOfApp, OwnSectionPage, StoragePageOfApp, ownSections, sectionIcon, useConf, useOwnSettings } from './AppSettings';

/** Le sélecteur : le Core, chaque appli installée, la Bibliothèque. */
export function ScopeSelect({ apps, current }: { apps: AppInfo[]; current: AppInfo | null }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('mousedown', away);
    document.addEventListener('keydown', esc);
    return () => {
      document.removeEventListener('mousedown', away);
      document.removeEventListener('keydown', esc);
    };
  }, [open]);
  const go = (to: string) => {
    setOpen(false);
    navigate(to);
  };
  const Icon = current ? appIcon(current.icon) : null;
  return (
    <div className="core-scope" ref={box}>
      <button type="button" className={`core-scope-btn ${open ? 'open' : ''}`} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="core-app-icon">{Icon ? <Icon size={16} /> : <FigaroF height={16} />}</span>
        <span className="st-grow">
          <b>{current ? current.name : 'Strata Core'}</b>
          <small>{current ? t('Settings of the app') : t('Settings of the server')}</small>
        </span>
        <ChevronsUpDown size={14} />
      </button>
      {open && (
        <div className="st-menu core-scope-menu" role="menu">
          <button type="button" role="menuitem" className={`st-menu-item ${current ? '' : 'on'}`} onClick={() => go('/reglages/serveur')}>
            <FigaroF height={15} /> Strata Core <small>{t('server')}</small>
          </button>
          {apps.length > 0 && (
            <>
              <div className="st-menu-sep" />
              <div className="st-menu-note">{t('Installed apps')}</div>
            </>
          )}
          {apps.map((a) => {
            const AIcon = appIcon(a.icon);
            const tone = serviceTone(a);
            return (
              <button key={a.id} type="button" role="menuitem" className={`st-menu-item ${current?.id === a.id ? 'on' : ''}`} onClick={() => go(`/reglages/applis/${a.id}`)}>
                <AIcon size={15} /> {a.name}
                <small>
                  {tone && <span className={`st-dot ${tone}`} />} {a.version}
                </small>
              </button>
            );
          })}
          <div className="st-menu-sep" />
          <button type="button" role="menuitem" className="st-menu-item" onClick={() => go('/reglages/bibliotheque')}>
            <LayoutGrid size={15} /> {t('Library')} <small>{t('install')}</small>
          </button>
        </div>
      )}
    </div>
  );
}

/** Les réglages d'une appli : son menu et la page choisie. */
export function AppScope({ app, section, apps, core, job, setActive, restart, reload }: {
  app: AppInfo;
  section: string;
  apps: AppInfo[];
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
  const hasStorage = !!m && ((m.storage?.length ?? 0) > 0 || !!m.sends);
  const to = (s: string) => navigate(`/reglages/applis/${app.id}${s ? `/${s}` : ''}`);
  const nav = (
    <>
      <ScopeSelect apps={apps} current={app} />
      <div>
        <NavSection title={t('Common to every app')} />
        <NavItem icon={LayoutDashboard} label={t('Overview')} on={section === ''} onClick={() => to('')} />
        <NavItem icon={ShieldCheck} label={t('Access and rights')} on={section === 'acces'} onClick={() => to('acces')} />
        {hasStorage && <NavItem icon={HardDrive} label={t('Storage')} on={section === 'stockage'} onClick={() => to('stockage')} />}
        {m?.outputs && <NavItem icon={Cast} label={m.outputs.name || t('Destinations')} on={section === 'destinations'} onClick={() => to('destinations')} />}
      </div>
      {(own.length > 0 || (m?.settings && !declared) || error) && (
        <div>
          <NavSection title={t('Own to {app}', { app: app.name })} />
          {own.map((s) => (
            <NavItem key={s.id} icon={sectionIcon(s.icon)} label={s.name} on={section === s.id} onClick={() => to(s.id)} />
          ))}
          {m?.settings && !declared && <p className="core-nav-note">{t('Shown once the app runs.')}</p>}
          {declared && error && <p className="core-nav-note">{t('The app does not answer: its own settings cannot be shown.')}</p>}
        </div>
      )}
      {app.active && app.run.answers && (
        <div className="core-nav-bottom">
          <NavItem icon={ArrowUpRight} label={t('Open {app}', { app: app.name })} on={false} onClick={() => window.open(app.url, '_blank', 'noopener')} />
        </div>
      )}
    </>
  );
  let page: React.ReactNode = null;
  if (section === '') page = <AppPage app={app} core={core} job={job} setActive={setActive} restart={restart} reload={reload} />;
  else if (!view) page = confError ? <p className="st-muted">{confError}</p> : null;
  else if (section === 'acces') page = <AccessPage id={app.id} appName={app.name} view={view} reload={reloadConf} />;
  else if (section === 'destinations') page = <OutputsPageOfApp id={app.id} appName={app.name} view={view} reload={reloadConf} />;
  else if (section === 'stockage') page = <StoragePageOfApp id={app.id} appName={app.name} view={view} reload={reloadConf} doc={doc} setDoc={setDoc} />;
  else {
    const s = own.find((x) => x.id === section);
    if (s && doc) page = <OwnSectionPage key={s.id} id={app.id} appName={app.name} section={s} doc={doc} setDoc={setDoc} sources={view?.sources} />;
  }
  return (
    <SidePage nav={nav} className="core-settings">
      {page}
    </SidePage>
  );
}
