// Réglages › Applis : la Bibliothèque (toutes les applis du serveur, leurs mises à jour, le catalogue)
// et la page de chaque appli.
import { useCallback, useEffect, useRef, useState } from 'react';
import { create } from 'zustand';
import { ArrowRight, ArrowUpRight, Cloud, CloudOff, Download, LayoutGrid, Loader2, RefreshCw, RotateCw, ScrollText, Search, Server, Settings2, Trash2, Upload, X } from 'lucide-react';
import { Badge, Card, Dot, Empty, Field, FieldGrid, Modal, Switch, formatDuration, formatTime, openAppTab, openContextMenu, t, tc, tn, toast, Status } from '@strata/ui';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';
import { useRevs } from '../resource';
import { api } from '../api';
import { friendly, pollError } from '../errors';
import { appIcon, plainName } from '../icons';
import { navigate } from '../router';
import { useJsonState, useMounted, useRepeat } from '../poll';
import { InstallModal, JobLine, RemoveCard, SourceCard, running, type Job } from './Install';
import { useUpdates, type UpdatesInfo } from './Updates';

export interface AppInfo {
  id: string;
  name: string;
  version: string;
  icon: string;
  port: number;
  requires: string;
  compatible: boolean;
  active: boolean;
  url: string;
  /** Les chemins servis sans connexion. */
  public: string[];
  run: RunInfo;
  /** Son dépôt GitHub (et s'il a une clé), ou rien : installée depuis une archive, ou à la main. */
  source: { repo: string; key: boolean } | null;
}

/** Le service de l'appli : lancé par le Core (`managed`) ou à part ; `answers` : son port répond. */
export interface RunInfo {
  managed: boolean;
  answers: boolean;
  state: 'stopped' | 'starting' | 'running' | 'crashed';
  pid?: number;
  restarts: number;
  /** Secondes Unix. */
  since: number;
  exit?: string;
  /** Ce que montrent la Bibliothèque, la Vue d'ensemble et le Routage : un seul calcul, au serveur. */
  service: 'inactive' | 'running' | 'starting' | 'restarting' | 'silent';
}

interface LogLine {
  t: number;
  src: 'out' | 'err' | 'core';
  text: string;
}

/** L'état du service en un mot, pour la pastille de la liste de gauche. */
/** L'activation d'un plugin, dans l'en-tête de ses pages : aussitôt appliquée, bloquée pendant l'envoi ;
 * la pastille dit où en est son service (démarrage, arrêt). */
export function ActiveSwitch({ app: a, setActive }: { app: AppInfo; setActive: (a: AppInfo, on: boolean) => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const tone = serviceTone(a);
  return (
    <span className="core-active-sw">
      <Switch
        checked={a.active}
        disabled={busy || !a.compatible}
        title={a.active ? t('Active') : t('Inactive')}
        onChange={async (on) => {
          setBusy(true);
          await setActive(a, on);
          setBusy(false);
        }}
      />
      {(busy || (a.active && tone !== 'ok')) && <Dot tone={busy ? 'warn' : (tone ?? undefined)} title={busy ? t('Applying…') : serviceText(a)} />}
      {!a.compatible && <StateBadge a={a} />}
    </span>
  );
}

export function serviceTone(a: AppInfo): 'ok' | 'warn' | 'bad' | null {
  return { inactive: null, running: 'ok' as const, starting: 'warn' as const, restarting: 'bad' as const, silent: 'bad' as const }[a.run.service] ?? null;
}

/** Les applis du serveur, relues à la demande ; partagées par la liste de gauche et les pages. */
export function useApps() {
  // Relues sans cesse : la page n'est redessinée que si elles ont changé.
  const [apps, setApps] = useJsonState<AppInfo[] | null>(null);
  const [core, setCore] = useState('');
  const [jobs, setJobs] = useJsonState<Job[]>([]);
  const mounted = useMounted();
  // L'étape vue de chaque installation : sa fin est dite une seule fois.
  const seen = useRef(new Map<string, Job['step']>());
  const reload = useCallback(async () => {
    try {
      const r = await api<{ core: string; apps: AppInfo[]; jobs: Job[] }>('GET', '/api/apps');
      if (!mounted()) return;
      for (const j of r.jobs) {
        const before = seen.current.get(j.repo);
        if (before && before !== j.step) {
          const name = plainName(r.apps.find((a) => a.id === j.app)?.name ?? j.app ?? j.repo);
          if (j.step === 'done') toast(t('{app} {version} installed', { app: name, version: j.version ?? '' }));
          if (j.step === 'failed') toast(friendly(j.error ?? ''), 'error');
        }
        seen.current.set(j.repo, j.step);
      }
      setApps(r.apps);
      setCore(r.core);
      setJobs(r.jobs);
    } catch (e) {
      if (mounted()) pollError(e);
    }
  }, [mounted, setApps, setJobs]);
  // Au chargement, et dès que les applis changent sur le serveur (un autre administrateur).
  const rev = useRevs('apps');
  useEffect(() => {
    void reload();
  }, [reload, rev]);
  // Pendant une installation : relu chaque seconde.
  const busy = jobs.some(running);
  useRepeat(busy && 'jobs', 1000, () => reload(), { now: false });
  // Une appli active qui ne répond pas encore (elle démarre) : relu toutes les 1,5 s ; sinon toutes les 10 s.
  const starting = !!apps?.some((a) => a.active && a.compatible && !a.run.answers);
  useRepeat(!busy && (starting ? 'apps.starting' : 'apps'), starting ? 1500 : 10000, () => reload(), { now: false });
  const dismiss = async (j: Job) => {
    await api('POST', '/api/apps/jobs/dismiss', { repo: j.repo }).catch(() => {});
    await reload();
  };
  /** Active ou désactive une appli : montré aussitôt, remis comme avant si refusé. */
  const setActive = async (a: AppInfo, on: boolean) => {
    setApps((list) => list?.map((x) => (x.id === a.id ? { ...x, active: on } : x)) ?? null);
    try {
      const next = await api<AppInfo>('PATCH', `/api/apps/${a.id}`, { active: on });
      setApps((list) => list?.map((x) => (x.id === a.id ? next : x)) ?? null);
    } catch (e) {
      setApps((list) => list?.map((x) => (x.id === a.id ? { ...x, active: a.active } : x)) ?? null);
      toast(friendly(e), 'error');
    }
  };
  /** Relance une appli lancée par le Core. */
  const restart = async (a: AppInfo) => {
    try {
      const next = await api<AppInfo>('POST', `/api/apps/${a.id}/restart`);
      setApps((list) => list?.map((x) => (x.id === a.id ? next : x)) ?? null);
      toast(t('{name} restarted', { name: plainName(a.name) }));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return { apps, core, jobs, reload, setActive, restart, dismiss };
}

export const open = (a: AppInfo) => openAppTab(a.url, `${a.id}@local`);

/** Ce que fait son service, en quelques mots. */
function serviceText(a: AppInfo): string {
  return { inactive: t('Disabled'), running: t('Running'), starting: t('Starting'), restarting: t('Stopped by itself, restarting'), silent: t('Does not answer') }[a.run.service] ?? t('Does not answer');
}

/** Ce que fait son service, en une pastille. */
function ServiceBadge({ a }: { a: AppInfo }) {
  const tone = serviceTone(a);
  return <Status tone={tone ?? undefined}>{serviceText(a)}</Status>;
}

function StateBadge({ a }: { a: AppInfo }) {
  if (!a.compatible) return <Status tone="warn">{t('Needs the Core {range}', { range: a.requires })}</Status>;
  return a.active ? <Status tone="ok">{t('Active')}</Status> : <Status>{t('Inactive')}</Status>;
}

/** Les mises à jour d'applis qui attendent (dernière recherche) ; tenu à jour par la Bibliothèque. */
const usePluginCount = create<{ n: number }>(() => ({ n: 0 }));
const pluginCount = (u: UpdatesInfo) => Object.values(u.checked.apps).filter((x) => x.newer).length;

/**
 * Le nombre de mises à jour d'applis disponibles (pour le menu). Relu quand `key` change (la page,
 * par exemple) ; suit aussi, en direct, ce que voit la Bibliothèque.
 */
export function usePluginUpdates(key?: unknown): number {
  useEffect(() => {
    api<UpdatesInfo>('GET', '/api/updates')
      .then((u) => usePluginCount.setState({ n: pluginCount(u) }))
      .catch(() => {});
  }, [key]);
  return usePluginCount((s) => s.n);
}

interface CatalogApp {
  repo: string;
  name: string;
  icon: string;
  description: string;
  app: string | null;
  /** La dernière version qui accepte ce Core. */
  version: string | null;
  /** Pourquoi il n'y a rien à installer. */
  error: string | null;
  /** La version installée ici. */
  installed: string | null;
  active: boolean;
}

/** Le catalogue des applis Strata ; relu à l'ouverture et quand une installation se termine. */
function useCatalog(jobs: Job[]) {
  const [list, setList] = useState<CatalogApp[] | null>(null);
  const [hasKey, setHasKey] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const mounted = useMounted();
  const load = useCallback(
    async (refresh = false) => {
      setBusy(true);
      try {
        // Hors ligne, la réponse peut ne jamais venir : au-delà de 15 s, le catalogue est injoignable.
        const r = await Promise.race([
          api<{ apps: CatalogApp[]; key: boolean }>('GET', `/api/apps/catalog${refresh ? '?refresh=true' : ''}`),
          new Promise<never>((_, no) => setTimeout(() => no(new Error('timeout')), 15000)),
        ]);
        if (!mounted()) return;
        setList(r.apps);
        setHasKey(!!r.key);
        setFailed(false);
      } catch {
        // Hors ligne : dit dans la carte « Disponibles », avec l'installation depuis une archive.
        if (mounted()) setFailed(true);
      }
      if (mounted()) setBusy(false);
    },
    [mounted],
  );
  const done = jobs.filter((j) => !running(j)).length;
  useEffect(() => {
    void load();
  }, [load, done]);
  return { list, hasKey, busy, failed, load };
}

const sameRepo = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const jobPct = (j: Job) => (j.step === 'downloading' && j.total ? Math.min(1, j.done / j.total) : null);

/** L'installation en cours (ou ratée) d'une appli. */
export const appJob = (jobs: Job[], a: AppInfo) => jobs.find((j) => (j.app === a.id || (!!a.source && sameRepo(j.repo, a.source.repo))) && (running(j) || j.step === 'failed'));

/** Lance la mise à jour d'une appli ; elle suit dans les installations (`jobs`). */
export async function updateApp(a: AppInfo) {
  try {
    await api('POST', `/api/apps/${a.id}/update`);
  } catch (e) {
    toast(friendly(e), 'error');
  }
}

/** La barre fine d'une installation en cours, au pied d'une carte. */
function CardBar({ job }: { job: Job }) {
  const pct = jobPct(job);
  return (
    <div className={`core-lib-bar ${pct === null ? 'busy' : ''}`}>
      <span style={pct === null ? undefined : { width: `${Math.round(pct * 100)}%` }} />
    </div>
  );
}

/** L'état d'une installation en cours, en un bouton inactif. */
export function JobButton({ job, label }: { job: Job; label: string }) {
  const pct = jobPct(job);
  return (
    <button type="button" className="st-btn small" disabled>
      <Loader2 size={13} className="spin" /> {pct === null ? label : `${Math.round(pct * 100)} %`}
    </button>
  );
}

/** L'échec d'une installation, sous la carte. */
function CardError({ job, onDismiss }: { job: Job; onDismiss: () => void }) {
  return (
    <div className="core-lib-err">
      <span>{friendly(job.error ?? '')}</span>
      <button type="button" className="st-icon-btn ghost small" title={t('Close')} onClick={onDismiss}>
        <X size={13} />
      </button>
    </div>
  );
}

/** Désinstaller une appli (désactivée) ; ses données restent, sauf demande. */
function RemoveModal({ app, onClose, reload }: { app: AppInfo; onClose: () => void; reload: () => Promise<void> }) {
  const [data, setData] = useState(false);
  const [busy, setBusy] = useState(false);
  const remove = async () => {
    setBusy(true);
    try {
      await api('DELETE', `/api/apps/${app.id}${data ? '?data=true' : ''}`);
      toast(t('{app} uninstalled', { app: plainName(app.name) }));
      onClose();
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('Uninstall {app}?', { app: plainName(app.name) })}
      icon={<Trash2 size={16} />}
      onClose={onClose}
      onSubmit={() => void remove()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn danger-solid" disabled={busy}>
            {t('Uninstall')}
          </button>
        </>
      }
    >
      <Switch checked={data} onChange={setData} label={t('Also erase its data')} />
    </Modal>
  );
}

/** La Bibliothèque : une ligne par plugin installé (version, état, actions ; le reste sur sa page) ;
 * « Ajouter un plugin » : son dépôt et sa clé, le catalogue ou une archive. */
export function Library({ apps, jobs, setActive, reload, dismiss }: {
  apps: AppInfo[];
  jobs: Job[];
  setActive: (a: AppInfo, on: boolean) => Promise<void>;
  reload: () => Promise<void>;
  dismiss: (j: Job) => Promise<void>;
}) {
  const { info, setInfo } = useUpdates();
  const catalog = useCatalog(jobs);
  const [lq, setLq] = useState('');
  const [removing, setRemoving] = useState<AppInfo | null>(null);
  const [logOf, setLogOf] = useState<AppInfo | null>(null);
  const [asked, setAsked] = useState(false);
  const [archive, setArchive] = useState(false);

  // À l'ouverture : une recherche si la dernière date de plus de 10 minutes (sans attendre).
  useEffect(() => {
    api<UpdatesInfo>('POST', '/api/updates/check?maxAge=600&background=true')
      .then(setInfo)
      .catch(() => {});
  }, [setInfo]);
  // Le compteur du menu suit.
  useEffect(() => {
    if (info) usePluginCount.setState({ n: pluginCount(info) });
  }, [info]);

  const checks = info?.checked.apps ?? {};
  const checking = asked || !!info?.checking || catalog.busy;
  const jobOf = (a: AppInfo) => appJob(jobs, a);
  const outdated = apps.filter((a) => checks[a.id]?.newer && !(jobOf(a) && running(jobOf(a)!)));

  const check = async () => {
    setAsked(true);
    try {
      const [u] = await Promise.all([api<UpdatesInfo>('POST', '/api/updates/check?background=true'), catalog.load(true), reload()]);
      setInfo(u);
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setAsked(false);
  };
  const update = updateApp;
  const updateAll = async () => {
    for (const a of outdated) await update(a);
    await reload();
  };
  const install = async (c: CatalogApp) => {
    try {
      await api('POST', '/api/apps/install', { repo: c.repo });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const restart = async (a: AppInfo) => {
    try {
      await api('POST', `/api/apps/${a.id}/restart`);
      toast(t('{name} restarted', { name: plainName(a.name) }));
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const others = (catalog.list ?? []).filter((c) => !c.installed && !apps.some((a) => a.id === c.app || (a.source && sameRepo(a.source.repo, c.repo))));
  // « Disponibles » : seulement ceux qui ont au moins une release.
  const avail = others.filter((c) => !!c.version);
  // Les installations qui ne sont sur aucune carte (une appli nouvelle, depuis son dépôt).
  const loose = jobs.filter((j) => (running(j) || j.step === 'failed') && !apps.some((a) => jobOf(a) === j) && !others.some((c) => sameRepo(c.repo, j.repo)));
  // La liste : les mises à jour d'abord, filtrée par la recherche.
  const lneedle = lq.trim().toLowerCase();
  const shown = apps
    .filter((a) => !lneedle || plainName(a.name).toLowerCase().includes(lneedle) || a.id.includes(lneedle))
    .map((a, i) => ({ a, i, up: checks[a.id]?.newer ? 0 : 1 }))
    .sort((p, q2) => p.up - q2.up || p.i - q2.i)
    .map((p) => p.a);
  const menu = (e: React.MouseEvent, a: AppInfo) =>
    openContextMenu(e, [
      { label: t('Settings'), icon: <Settings2 size={14} />, onClick: () => navigate(`/reglages/applis/${a.id}`) },
      ...(a.active && a.run.managed ? [{ label: t('Restart'), icon: <RotateCw size={14} />, onClick: () => void restart(a) }] : []),
      ...(a.run.managed ? [{ label: t('Log'), icon: <ScrollText size={14} />, onClick: () => setLogOf(a) }] : []),
      'sep' as const,
      { label: t('Uninstall'), icon: <Trash2 size={14} />, danger: true, disabled: a.active, onClick: () => setRemoving(a) },
    ]);
  const catalogCard = (c: CatalogApp) => {
    const Icon = appIcon(c.icon);
    const job = jobs.find((j) => sameRepo(j.repo, c.repo) && (running(j) || j.step === 'failed'));
    const busy = !!job && running(job);
    return (
      <div key={c.repo} className="core-lib-card">
        <div className="core-lib-row">
          <span className="core-app-icon">
            <Icon size={18} />
          </span>
          <strong className="core-lib-name" title={c.description ? `${c.repo} · ${c.description}` : c.repo}>
            {plainName(c.name)}
          </strong>
          <div className="st-spacer" />
          {c.version ? (
            <span className="core-lib-ver">{c.version}</span>
          ) : (
            <span className="core-lib-why" title={c.error ? friendly(new Error(c.error)) : undefined}>
              {!c.error || / has no Strata release$/.test(c.error) ? t('No release yet') : t('Unavailable')}
            </span>
          )}
          {busy ? (
            <JobButton job={job} label={t('Installing…')} />
          ) : (
            c.version && (
              <button type="button" className="st-btn small primary" onClick={() => void install(c)}>
                <Download size={13} /> {t('Install')}
              </button>
            )
          )}
        </div>
        {job?.step === 'failed' && <CardError job={job} onDismiss={() => void dismiss(job)} />}
        {busy && <CardBar job={job} />}
      </div>
    );
  };

  return (
    <>
      <PageHero
        icon={<LayoutGrid size={26} />}
        title={t('Library')}
        actions={
          <>
            <button type="button" className="st-icon-btn" disabled={checking} aria-label={t('Check for updates')} data-tip={t('Check for updates')} onClick={() => void check()}>
              <RefreshCw size={14} className={checking ? 'spin' : undefined} />
            </button>
            {outdated.length > 1 && (
              <button type="button" className="st-btn" onClick={() => void updateAll()}>
                <Download size={14} /> {t('Update all ({n})', { n: outdated.length })}
              </button>
            )}
            <button type="button" className="st-btn primary" onClick={() => setArchive(true)}>
              <Upload size={14} /> {t('Install from an archive')}
            </button>
          </>
        }
      />
      {archive && <InstallModal from="file" onClose={() => setArchive(false)} onStarted={() => void reload()} />}

      {loose.length > 0 && (
        <div className="core-jobs">
          {loose.map((j) => (
            <JobLine key={j.repo} job={j} onDismiss={() => void dismiss(j)} />
          ))}
        </div>
      )}

      <Bento>
        <Tile
          icon={<LayoutGrid size={15} />}
          title={tc('lib', 'Installed')}
          span={4}
          right={
            apps.length > 0 && (
              <>
                <label className="st-search core-tile-search">
                  <Search size={14} />
                  <input value={lq} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setLq(e.target.value)} />
                </label>
                <span className="st-badge">{apps.length}</span>
              </>
            )
          }
        >
          {apps.length === 0 && (
            <div className="core-empty">
              <Empty icon={LayoutGrid} text={t('No app installed')} />
            </div>
          )}

          {apps.length > 0 && (
            <div className="core-libl">
              <div className="core-libl-hdr">
                <span />
                <span>{t('Plugin')}</span>
                <span>{t('Version')}</span>
                <span>{t('State')}</span>
                <span />
                <span>{tc('col', 'Active')}</span>
                <span />
              </div>
              {shown.map((a) => {
                const Icon = appIcon(a.icon);
                const job = jobOf(a);
                const busy = !!job && running(job);
                const x = checks[a.id];
                const tone = serviceTone(a);
                return (
                  <div key={a.id} className={`core-libl-row ${a.active ? '' : 'off'}`} onContextMenu={(e) => menu(e, a)}>
                    <span className={`core-app-icon ${a.active ? '' : 'off'}`}>
                      <Icon size={18} />
                    </span>
                    <button type="button" className="core-libl-name" onClick={() => navigate(`/reglages/applis/${a.id}`)}>
                      <strong>{plainName(a.name)}</strong>
                      {!a.compatible && <StateBadge a={a} />}
                      {x?.error && !busy && (
                        <Badge tone="bad" title={friendly(x.error)}>
                          {t('Cannot check')}
                        </Badge>
                      )}
                    </button>
                    <span className="core-libl-ver">
                      <span>{a.version}</span>
                      {x?.newer && x.latest && (
                        <span className="core-libl-up">
                          <ArrowRight size={12} /> {x.latest}
                        </span>
                      )}
                    </span>
                    <span className="core-libl-state">
                      <Dot tone={tone ?? undefined} /> {serviceText(a)}
                    </span>
                    <span className="core-libl-acts">
                      {busy ? (
                        <JobButton job={job} label={t('Updating…')} />
                      ) : (
                        x?.newer && (
                          <button type="button" className="st-btn small" onClick={() => void update(a).then(reload)}>
                            <Download size={13} /> {t('Update')}
                          </button>
                        )
                      )}
                      <button type="button" className="st-btn small" disabled={!a.active || !a.run.answers} onClick={() => open(a)}>
                        <ArrowUpRight size={13} /> {t('Open')}
                      </button>
                    </span>
                    <Switch checked={a.active} disabled={!a.compatible} onChange={(on) => setActive(a, on)} title={t('Active')} />
                    <span className="core-libl-tools">
                      <button type="button" className="st-icon-btn ghost" title={t('Settings')} aria-label={t('Settings')} onClick={() => navigate(`/reglages/applis/${a.id}`)}>
                        <Settings2 size={15} />
                      </button>
                      <button type="button" className="st-icon-btn ghost" title={t('Restart')} aria-label={t('Restart')} disabled={!a.active || !a.run.managed} onClick={() => void restart(a)}>
                        <RotateCw size={15} />
                      </button>
                      <button type="button" className="st-icon-btn ghost" title={t('Log')} aria-label={t('Log')} disabled={!a.run.managed} onClick={() => setLogOf(a)}>
                        <ScrollText size={15} />
                      </button>
                      <button type="button" className="st-icon-btn ghost danger" title={t('Uninstall')} aria-label={t('Uninstall')} disabled={a.active} onClick={() => setRemoving(a)}>
                        <Trash2 size={15} />
                      </button>
                    </span>
                    {job?.step === 'failed' && <CardError job={job} onDismiss={() => void dismiss(job)} />}
                    {busy && <CardBar job={job} />}
                  </div>
                );
              })}
              {!shown.length && <Empty icon={Search} text={t('No match')} />}
            </div>
          )}
        </Tile>
        <Tile
          icon={<Download size={15} />}
          title={tc('lib', 'Available')}
          span={4}
          right={
            catalog.busy ? (
              <span className="core-lib-looking">
                <Loader2 size={13} className="spin" /> {t('Searching…')}
              </span>
            ) : catalog.list ? (
              <span className="st-badge">{avail.length}</span>
            ) : undefined
          }
        >
          {avail.length > 0 ? (
            <div className="core-lib-avail">{avail.filter((c) => !lneedle || [c.name, c.repo, c.description].some((x) => x?.toLowerCase().includes(lneedle))).map(catalogCard)}</div>
          ) : catalog.failed && !catalog.busy ? (
            <Empty icon={CloudOff} text={t('Catalog out of reach')}>
              <button type="button" className="st-btn" onClick={() => void catalog.load(true)}>
                <RefreshCw size={14} /> {t('Try again')}
              </button>
              <button type="button" className="st-btn" onClick={() => setArchive(true)}>
                <Upload size={14} /> {t('Install from an archive')}
              </button>
            </Empty>
          ) : catalog.list && !catalog.busy ? (
            <Empty icon={Download} text={t('Nothing to install')} />
          ) : (
            <Empty icon={Loader2} text={t('Searching…')} />
          )}
        </Tile>
      </Bento>

      {removing && <RemoveModal app={removing} onClose={() => setRemoving(null)} reload={reload} />}
      {logOf && (
        <Modal title={t('Log of {app}', { app: plainName(logOf.name) })} icon={<ScrollText size={16} />} wide onClose={() => setLogOf(null)}>
          <AppLog id={logOf.id} />
        </Modal>
      )}
    </>
  );
}

/** Les dernières lignes du journal d'une appli lancée par le Core, relues toutes les 2 s. */
function AppLog({ id }: { id: string }) {
  const [lines, setLines] = useJsonState<LogLine[] | null>(null);
  const box = useRef<HTMLDivElement>(null);
  useRepeat(id, 2000, (alive) =>
    api<{ lines: LogLine[] }>('GET', `/api/apps/${id}/log`)
      .then((r) => alive() && setLines(r.lines))
      .catch(() => {}),
  );
  // Collé en bas, sauf si on remonte lire.
  const atBottom = useRef(true);
  useEffect(() => {
    const el = box.current;
    if (el && atBottom.current) el.scrollTop = el.scrollHeight;
  }, [lines]);
  if (!lines) return null;
  return (
    <div
      ref={box}
      className="core-log"
      onScroll={(e) => {
        const el = e.currentTarget;
        atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
    >
      {lines.length === 0 && <span className="st-muted">{t('Nothing yet')}</span>}
      {lines.map((l, i) => (
        <div key={i} className={`core-log-line ${l.src}`}>
          <span className="core-log-t">{formatTime(l.t)}</span>
          <span>{l.text}</span>
        </div>
      ))}
    </div>
  );
}

export function AppPage({ app: a, core, job, restart, reload }: {
  app: AppInfo;
  core: string;
  /** Sa mise à jour en cours, s'il y en a une. */
  job?: Job;
  restart: (a: AppInfo) => Promise<void>;
  reload: () => Promise<void>;
}) {
  const [restarting, setRestarting] = useState(false);
  const [sending, setSending] = useState(false);
  // L'état du service bouge tout seul (démarrage, relance) : relu toutes les 2 s.
  useRepeat(a.id, 2000, () => reload(), { now: false });
  const r = a.run;
  const since = r.since ? formatDuration(Date.now() / 1000 - r.since) : '';
  return (
    <>
      <Card icon={<Server size={16} />} title={t('Service')}>
        <div className="core-service">
          <ServiceBadge a={a} />
          {a.active && r.managed && r.pid && <span className="st-muted">{t('Process {pid} · for {time}', { pid: r.pid, time: since })}</span>}
          {a.active && r.managed && r.restarts > 0 && <span className="st-muted">{tn(r.restarts, '{n} restart', '{n} restarts')}</span>}
          {a.active && r.exit && r.state !== 'running' && <span className="st-muted">{t('Last stop: {why}', { why: r.exit })}</span>}
          <div className="st-spacer" />
          {a.active && r.managed && (
            <button
              type="button"
              className="st-btn"
              disabled={restarting}
              onClick={async () => {
                setRestarting(true);
                await restart(a);
                setRestarting(false);
              }}
            >
              <RotateCw size={14} /> {t('Restart')}
            </button>
          )}
        </div>
        {!r.managed && <p className="st-muted core-note">{t('This app is started apart from the Core (no [run] in its manifest): the Core only relays it.')}</p>}
        <FieldGrid two>
          <Field label={t('Address')}>
            <input value={a.url} readOnly />
          </Field>
          <Field label={t('Internal port')}>
            <input value={String(a.port)} readOnly />
          </Field>
        </FieldGrid>
        {a.public.length > 0 && (
          <Field label={t('Open without signing in')} group>
            <div className="core-chips">
              {a.public.map((p) => (
                <span key={p} className="core-tag st-mono">
                  {p}
                </span>
              ))}
            </div>
          </Field>
        )}
      </Card>
      {r.managed && (
        <Card icon={<ScrollText size={16} />} title={t('Log')}>
          <AppLog id={a.id} />
        </Card>
      )}
      <Card icon={<Cloud size={16} />} title={t('Version')}>
        <FieldGrid>
          <Field label={t('Installed version')}>
            <input value={a.version} readOnly />
          </Field>
          <Field label={t('Accepted Core versions')}>
            <input value={a.requires} readOnly />
          </Field>
          <Field label={t('This Core')}>
            <input value={core} readOnly />
          </Field>
        </FieldGrid>
      </Card>
      <SourceCard app={a} job={job} reload={reload} onUpload={() => setSending(true)} />
      <RemoveCard app={a} reload={reload} />
      {sending && <InstallModal from="file" onClose={() => setSending(false)} onStarted={() => void reload()} />}
    </>
  );
}
