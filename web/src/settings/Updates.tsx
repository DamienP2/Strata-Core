// Réglages › Ce serveur › Mises à jour : les versions du Core et des applis, la recherche (à la
// demande et chaque jour), la mise à jour du Core (depuis GitHub ou une archive), l'accès GitHub.
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowRight, Check, CircleAlert, CircleArrowUp, CircleCheck, CloudDownload, Download, FileArchive, KeyRound, Loader2, RefreshCw, Server } from 'lucide-react';
import { Badge, Card, Field, Modal, PageHead, Switch, confirmDialog, t, timeAgo, tn, toast } from '@strata/ui';
import { api, expectRestart, upload } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useJsonState, useMounted, useRepeat } from '../poll';
import { JobLine, running, type Job } from './Install';
import type { AppInfo } from './Library';

interface CoreCheck {
  latest?: string;
  newer: boolean;
  blocked: { id: string; name: string; version: string; needs: string }[];
  error?: string;
}

interface AppCheck {
  latest?: string;
  newer: boolean;
  error?: string;
}

export interface UpdatesInfo {
  core: { version: string; exe: string; repo: string; key: boolean };
  daily: boolean;
  count: number;
  checked: { at?: number; core?: CoreCheck; apps: Record<string, AppCheck> };
  /** Une recherche est en cours. */
  checking?: boolean;
  job: Job | null;
}

/** L'état des mises à jour ; relu chaque seconde pendant une mise à jour du Core. */
export function useUpdates() {
  const [info, setInfo] = useJsonState<UpdatesInfo | null>(null);
  const mounted = useMounted();
  const reload = useCallback(async () => {
    try {
      const r = await api<UpdatesInfo>('GET', '/api/updates');
      if (mounted()) setInfo(r);
    } catch {
      /* pendant un redémarrage */
    }
  }, [mounted, setInfo]);
  useEffect(() => {
    void reload();
  }, [reload]);
  // Relu sans cesse (l'état est local au serveur, la lecture ne coûte rien) ; plus vite pendant
  // une mise à jour du Core ou une recherche.
  const busy = (!!info?.job && running(info.job)) || !!info?.checking;
  useRepeat(busy ? 'fast' : 'slow', busy ? 1000 : 3000, () => reload(), { now: false });
  return { info, setInfo, reload };
}

/** Une clé d'accès GitHub à remplacer ou retirer. */
export function KeyDialog({ repo, title, hint, has, onClose, onSave }: { repo: string; title?: string; hint?: string; has: boolean; onClose: () => void; onSave: (key: string) => Promise<void> }) {
  const [key, setKey] = useState('');
  return (
    <Modal
      title={title ?? t('Access key of {repo}', { repo })}
      icon={<KeyRound size={16} />}
      onClose={onClose}
      onSubmit={() => void onSave(key.trim())}
      footer={
        <>
          {has && (
            <button type="button" className="st-btn danger" onClick={() => void onSave('')}>
              {t('Remove the key')}
            </button>
          )}
          <div className="st-spacer" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!key.trim()}>
            {t('Save')}
          </button>
        </>
      }
    >
      <Field label={t('New key')} hint={hint ?? t('A read-only GitHub token. Kept on the server, never shown again.')}>
        <input type="password" value={key} autoComplete="off" onChange={(e) => setKey(e.target.value)} />
      </Field>
    </Modal>
  );
}

/** « il y a 12 s », qui avance tout seul. */
function Ago({ at }: { at: number }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(id);
  }, []);
  const s = Math.max(0, Math.round(Date.now() / 1000 - at));
  return <>{s < 60 ? t('{n} s ago', { n: s }) : timeAgo(at * 1000)}</>;
}

/** Une ligne : un composant, sa version installée, la dernière, son état et son action. */
function Row({
  icon,
  name,
  repo,
  installed,
  latest,
  state,
  action,
  extra,
  core,
}: {
  icon: ReactNode;
  name: ReactNode;
  repo?: string;
  installed: string;
  latest?: string;
  state: ReactNode;
  action?: ReactNode;
  extra?: ReactNode;
  core?: boolean;
}) {
  const newer = !!latest && latest !== installed;
  return (
    <div className={`core-upd-row ${core ? 'core' : ''} ${newer ? 'newer' : ''}`}>
      <span className="core-upd-ico">{icon}</span>
      <div className="core-upd-id">
        <b>{name}</b>
        {repo && <span className="st-mono st-muted">{repo}</span>}
      </div>
      <div className="core-upd-vers">
        <span className="core-upd-v">{installed}</span>
        {newer && (
          <>
            <ArrowRight size={14} className="core-upd-arrow" />
            <span className="core-upd-v next">{latest}</span>
          </>
        )}
      </div>
      <div className="core-upd-state">{state}</div>
      <div className="core-upd-act">{action}</div>
      {extra && <div className="core-upd-extra">{extra}</div>}
    </div>
  );
}

export function Updates({ apps, jobs, reloadApps, onCount }: { apps: AppInfo[] | null; jobs: Job[]; reloadApps: () => Promise<void>; onCount: (n: number) => void }) {
  const { info, setInfo } = useUpdates();
  // Le compteur du menu suit chaque recherche.
  const count = info?.count ?? 0;
  useEffect(() => onCount(count), [count, onCount]);
  const [asked, setAsked] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [sent, setSent] = useState<number | null>(null);
  const [keyFor, setKeyFor] = useState<{ repo: string; has: boolean; app?: string; general?: boolean } | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const done = info?.job?.step === 'done';
  // Les versions installées des applis, relues aussi.
  useRepeat('apps', 3000, () => reloadApps(), { now: false });
  // À l'ouverture : une recherche si la dernière date de plus de 10 minutes (sans attendre).
  useEffect(() => {
    api<UpdatesInfo>('POST', '/api/updates/check?maxAge=600&background=true')
      .then(setInfo)
      .catch(() => {});
  }, [setInfo]);

  // La mise à jour du Core est en place : il redémarre, la page suit.
  useEffect(() => {
    if (done && !restarting) {
      setRestarting(true);
      expectRestart('update');
    }
  }, [done, restarting]);

  if (!info) return null;
  const c = info.checked;
  const checking = asked || !!info.checking;

  const check = async () => {
    setAsked(true);
    try {
      setInfo(await api<UpdatesInfo>('POST', '/api/updates/check'));
      await reloadApps();
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setAsked(false);
  };
  const updateCore = async () => {
    const blocked = c.core?.blocked ?? [];
    const lines = blocked.map((b) => t('{app} {version} accepts only the Core {range}', { app: plainName(b.name), version: b.version, range: b.needs }));
    const ok = await confirmDialog({
      title: t('Update the Core to {version}?', { version: c.core?.latest ?? '' }),
      message: [t('The Core restarts at the end, with the apps it starts.'), ...lines].join('\n'),
      confirm: t('Update'),
      danger: blocked.length > 0,
    });
    if (!ok) return;
    try {
      setInfo(await api<UpdatesInfo>('POST', '/api/updates/core'));
      expectRestart('update');
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const updateApp = async (a: AppInfo) => {
    try {
      await api('POST', `/api/apps/${a.id}/update`);
      await reloadApps();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const updateAll = async () => {
    for (const a of outdated) await updateApp(a);
  };
  const sendArchive = async (file: File) => {
    setSent(0);
    try {
      const r = await upload<{ version: string }>('/api/updates/core/upload', file, setSent);
      toast(t('Core {version} installed; restarting…', { version: r.version }));
      setRestarting(true);
      expectRestart('update');
    } catch (e) {
      toast(friendly(e), 'error');
      setSent(null);
    }
  };
  const saveKey = async (key: string) => {
    if (!keyFor) return;
    try {
      if (keyFor.app) {
        await api('PUT', `/api/apps/${keyFor.app}/key`, { key });
        await reloadApps();
      } else {
        setInfo(await api<UpdatesInfo>('PUT', '/api/updates/core/key', { key }));
      }
      toast(key ? t('Key saved') : t('Key removed'));
      setKeyFor(null);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };

  const coreJob = info.job;
  const coreBusy = (!!coreJob && running(coreJob)) || restarting;
  const jobOf = (a: AppInfo) => jobs.find((j) => j.app === a.id && running(j));
  const outdated = (apps ?? []).filter((a) => c.apps[a.id]?.newer && !jobOf(a));
  const upToDate = (apps ?? []).filter((a) => a.source && c.apps[a.id] && !c.apps[a.id].newer && !c.apps[a.id].error).length;
  const fresh = upToDate + (c.core && !c.core.newer && !c.core.error ? 1 : 0);
  const errors = (c.core?.error ? 1 : 0) + Object.values(c.apps).filter((x) => x.error).length;

  const pending = <span className="core-upd-wait">{t('Looking…')}</span>;
  const upToDateBadge = (
    <Badge tone="ok">
      <Check size={12} /> {t('Up to date')}
    </Badge>
  );
  const coreState = () => {
    if (coreBusy) return <Badge tone="accent">{t('Updating…')}</Badge>;
    if (!c.core) return checking ? pending : <span className="st-muted">—</span>;
    if (c.core.error) return <Badge tone="bad" title={friendly(c.core.error)}>{t('Cannot check')}</Badge>;
    if (!c.core.newer) return upToDateBadge;
    return <Badge tone="accent">{t('Available')}</Badge>;
  };
  const appState = (a: AppInfo) => {
    if (jobOf(a)) return <Badge tone="accent">{t('Updating…')}</Badge>;
    if (!a.source) return <span className="st-muted">{t('Installed from an archive')}</span>;
    const x = c.apps[a.id];
    if (!x) return checking ? pending : <span className="st-muted">—</span>;
    if (x.error) return <Badge tone="bad" title={friendly(x.error)}>{t('Cannot check')}</Badge>;
    return x.newer ? <Badge tone="accent">{t('Available')}</Badge> : upToDateBadge;
  };

  // Le bandeau : l'état d'ensemble, en direct.
  const tone = checking && !c.at ? 'busy' : count > 0 ? 'newer' : errors > 0 ? 'bad' : c.at ? 'ok' : 'idle';
  const headline =
    checking && !c.at
      ? t('Looking for updates…')
      : count > 0
        ? tn(count, '{n} update available', '{n} updates available')
        : errors > 0
          ? t('Some versions could not be checked')
          : c.at
            ? t('Everything is up to date')
            : t('Not checked yet');

  return (
    <>
      <PageHead title={t('Updates')} sub={t('The versions of the Core and of the apps, checked against their GitHub releases.')}>
        <button type="button" className="st-btn" disabled={checking} onClick={() => void check()}>
          <RefreshCw size={14} className={checking ? 'spin' : undefined} /> {checking ? t('Checking…') : t('Check now')}
        </button>
      </PageHead>
      {restarting && <div className="core-job">{t('The Core is restarting; this page reloads by itself.')}</div>}

      <div className={`core-upd-hero ${tone}`}>
        <span className="core-upd-hero-ico">
          {tone === 'busy' ? <Loader2 size={22} className="spin" /> : tone === 'newer' ? <CircleArrowUp size={22} /> : tone === 'bad' ? <CircleAlert size={22} /> : <CircleCheck size={22} />}
        </span>
        <div className="core-upd-hero-text">
          <b>{headline}</b>
          <span>
            {c.at ? (
              <>
                {t('Last check')} <Ago at={c.at} />
              </>
            ) : (
              t('Never checked')
            )}
            {checking && c.at ? ` · ${t('checking…')}` : ''}
            {fresh > 0 && ` · ${tn(fresh, '{n} component up to date', '{n} components up to date')}`}
          </span>
        </div>
        {outdated.length > 1 && (
          <button type="button" className="st-btn primary" onClick={() => void updateAll()}>
            <Download size={14} /> {t('Update the {n} apps', { n: outdated.length })}
          </button>
        )}
        <div className="core-upd-daily">
          <Switch
            checked={info.daily}
            onChange={async (daily) => {
              try {
                setInfo(await api<UpdatesInfo>('PUT', '/api/updates/settings', { daily }));
              } catch (e) {
                toast(friendly(e), 'error');
              }
            }}
            label={t('Check every day')}
            title={t('Updates are never installed by themselves')}
          />
        </div>
      </div>

      <Card icon={<CloudDownload size={16} />} title={t('Versions')}>
        <div className="core-upd-list">
          <div className="core-upd-head">
            <span />
            <span>{t('Component')}</span>
            <span>{t('Installed → available')}</span>
            <span>{t('State')}</span>
            <span />
          </div>
          <Row
            core
            icon={<Server size={16} />}
            name="Strata Core"
            repo={info.core.repo}
            installed={info.core.version}
            latest={c.core?.newer ? c.core.latest : undefined}
            state={coreState()}
            action={
              c.core?.newer &&
              !coreBusy && (
                <button type="button" className="st-btn small primary" onClick={() => void updateCore()}>
                  <Download size={13} /> {t('Update')}
                </button>
              )
            }
            extra={
              <>
                {c.core?.newer && c.core.blocked.length > 0 && (
                  <span className="core-upd-warn">
                    <CircleAlert size={13} /> {c.core.blocked.map((b) => t('{app} {version} accepts only the Core {range}', { app: plainName(b.name), version: b.version, range: b.needs })).join(' · ')}
                  </span>
                )}
                {coreJob && (running(coreJob) || coreJob.step === 'failed') && <JobLine job={coreJob} name="Core" />}
              </>
            }
          />
          {apps?.map((a) => {
            const Icon = appIcon(a.icon);
            const job = jobOf(a);
            const x = c.apps[a.id];
            return (
              <Row
                key={a.id}
                icon={<Icon size={16} />}
                name={
                  <>
                    {plainName(a.name)} {!a.active && <Badge>{t('Inactive')}</Badge>}
                  </>
                }
                repo={a.source?.repo}
                installed={a.version}
                latest={x?.newer ? x.latest : undefined}
                state={appState(a)}
                action={
                  x?.newer &&
                  !job && (
                    <button type="button" className="st-btn small primary" onClick={() => void updateApp(a)}>
                      <Download size={13} /> {t('Update')}
                    </button>
                  )
                }
                extra={job && <JobLine job={job} name={plainName(a.name)} />}
              />
            );
          })}
        </div>
      </Card>

      <div className="core-upd-grid">
        <Card icon={<KeyRound size={16} />} title={t('GitHub access')}>
          <div className="core-upd-keys">
            <div className="core-upd-key">
              <div>
                <b>{t('General GitHub key')}</b>
                <span className="st-muted">{t('The Core, the catalog and every repository without its own key')}</span>
              </div>
              {info.core.key ? <Badge tone="ok">{t('Key saved')}</Badge> : <Badge>{t('No key')}</Badge>}
              <button type="button" className="st-btn small" onClick={() => setKeyFor({ repo: info.core.repo, has: info.core.key, general: true })}>
                {info.core.key ? t('Replace') : t('Add')}
              </button>
            </div>
            {apps
              ?.filter((a) => a.source)
              .map((a) => (
                <div key={a.id} className="core-upd-key">
                  <div>
                    <b>{plainName(a.name)}</b>
                    <span className="st-mono st-muted">{a.source!.repo}</span>
                  </div>
                  {a.source!.key ? <Badge tone="ok">{t('Own key')}</Badge> : <span className="st-muted">{info.core.key ? t('General key') : t('No key')}</span>}
                  <button type="button" className="st-btn small" onClick={() => setKeyFor({ repo: a.source!.repo, has: a.source!.key, app: a.id })}>
                    {a.source!.key ? t('Replace') : t('Add')}
                  </button>
                </div>
              ))}
          </div>
          <p className="st-muted core-note">{t('A private repository needs a read-only key. Public repositories need none.')}</p>
        </Card>
        <Card icon={<FileArchive size={16} />} title={t('Offline update')}>
          <p className="st-muted core-note">{t('The Core’s .tar.gz archive, taken from its release (for a server without internet).')}</p>
          <input ref={picker} type="file" accept=".gz,.tgz,application/gzip" hidden onChange={(e) => e.target.files?.[0] && void sendArchive(e.target.files[0])} />
          <button type="button" className="core-upd-drop" disabled={sent !== null || restarting} onClick={() => picker.current?.click()}>
            <FileArchive size={18} />
            <b>{t('Send an archive')}</b>
            <span className="st-muted">strata-core-x.y.z-linux-x86_64.tar.gz</span>
          </button>
          {sent !== null && !restarting && (
            <div className="core-progress">
              <span style={{ width: `${Math.round(sent * 100)}%` }} />
            </div>
          )}
          <p className="st-muted core-note st-mono">{info.core.exe}</p>
        </Card>
      </div>
      {keyFor && (
        <KeyDialog
          repo={keyFor.repo}
          title={keyFor.general ? t('General GitHub key') : undefined}
          hint={keyFor.general ? t('A GitHub token that can read the private repositories (Contents: read). It serves every repository without its own key. Kept on the server, never shown again.') : undefined}
          has={keyFor.has}
          onClose={() => setKeyFor(null)}
          onSave={saveKey}
        />
      )}
    </>
  );
}
