// Réglages › Système › Mises à jour : la version du Core, la recherche (à la demande et chaque
// jour), sa mise à jour (depuis GitHub ou une archive), la clé GitHub générale ; le pilote NVIDIA
// et le noyau (`/api/updates/system`) ; les plugins et leur mise à jour (même recherche, même
// `/api/updates`).
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ArrowRight, CircleArrowUp, CloudDownload, Copy, Cpu, Download, FileArchive, KeyRound, Package, RefreshCw, RotateCw, ScrollText, Upload } from 'lucide-react';
import { Dropdown, Empty, Field, Modal, Switch, confirmDialog, formatDateTime, t, tc, timeAgo, toast, Table } from '@strata/ui';
import { api, expectRestart, upload } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useJsonState, useMounted, useRepeat } from '../poll';
import { JobLine, running, type Job } from './Install';
import { JobButton, appJob, updateApp, type AppInfo } from './Library';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';
import { usePending } from '../changes/store';
import { Row, State } from './Rows';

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
  /** Le pilote NVIDIA et le noyau : 1 si quelque chose attend. */
  system?: number;
  /** Les fichiers du système de cette version, posés en root après une mise à jour (rien hors d'un serveur installé). */
  systemFiles?: SystemFiles | null;
}

interface SystemFiles {
  state: 'ok' | 'running' | 'failed' | 'installer';
  error?: string | null;
  progress?: string | null;
  restartCore: boolean;
  /** Le serveur n'a pas encore ce service : la commande à lancer une fois. */
  command?: string | null;
}

/** Les fichiers du système (services, polkit, /etc) de la version du Core : leur état, le journal,
 *  un nouvel essai ; ou la commande à lancer une fois sur un serveur d'avant ce service. */
function SystemFilesRow({ files, reload }: { files: SystemFiles; reload: () => Promise<void> }) {
  const [log, setLog] = useState<string | null>(null);
  const openLog = async () => {
    try {
      setLog((await api<{ text: string }>('GET', '/api/updates/system/log?of=files')).text);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const retry = async () => {
    try {
      await api('POST', '/api/updates/system/apply', { action: 'system-files' });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const copy = (text: string) => void navigator.clipboard?.writeText(text).then(() => toast(t('Copied')));
  const logBtn = (
    <button type="button" className="st-btn small" title={t('Log')} onClick={() => void openLog()}>
      <ScrollText size={13} />
    </button>
  );
  return (
    <>
      <Row label={t('System files')}>
        <span className="core-sys-vers">
          {files.state === 'running' ? (
            <State title={files.progress ?? undefined}>
              <RefreshCw size={12} className="st-spin" /> {t('Updating…')}
            </State>
          ) : files.state === 'failed' ? (
            <>
              <State tone="bad" title={files.error ? friendly(files.error) : undefined}>
                {tc('job', 'Failed')}
              </State>
              {logBtn}
              <button type="button" className="st-btn small" title={t('Apply again')} onClick={() => void retry()}>
                <RotateCw size={13} />
              </button>
            </>
          ) : files.state === 'installer' ? (
            <>
              <State tone="warn">{t('Installer to run again')}</State>
              {files.command && (
                <button type="button" className="st-btn small" title={t('Copy')} onClick={() => copy(files.command ?? '')}>
                  <Copy size={13} />
                </button>
              )}
            </>
          ) : files.restartCore ? (
            <State tone="warn">{t('Restart needed')}</State>
          ) : (
            <State tone="ok">{t('Up to date')}</State>
          )}
        </span>
      </Row>
      {files.state === 'installer' && files.command && <pre className="core-pre">{files.command}</pre>}
      {log !== null && (
        <Modal title={t('Log')} icon={<ScrollText size={16} />} onClose={() => setLog(null)}>
          <pre className="core-log" style={{ margin: 0 }}>{log}</pre>
        </Modal>
      )}
    </>
  );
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

/** Le nombre de mises à jour du Core qui attendent (0 ou 1) : celles des applis sont dans la Bibliothèque. */
export const coreUpdateCount = (u: Pick<UpdatesInfo, 'checked' | 'system'>) => (u.checked.core?.newer ? 1 : 0) + (u.system ?? 0);

/** Met le Core à jour (après confirmation) ; il redémarre à la fin, la page suit. */
export async function updateCore(c: UpdatesInfo['checked']): Promise<UpdatesInfo | null> {
  const blocked = c.core?.blocked ?? [];
  const lines = blocked.map((b) => t('{app} {version} accepts only the Core {range}', { app: plainName(b.name), version: b.version, range: b.needs }));
  const ok = await confirmDialog({
    title: t('Update the Core to {version}?', { version: c.core?.latest ?? '' }),
    message: [t('The Core restarts at the end, with the apps it starts.'), ...lines].join('\n'),
    confirm: t('Update'),
    danger: blocked.length > 0,
  });
  if (!ok) return null;
  try {
    const r = await api<UpdatesInfo>('POST', '/api/updates/core');
    expectRestart('update');
    return r;
  } catch (e) {
    toast(friendly(e), 'error');
    return null;
  }
}

/** La page Mises à jour : le Core, l'accès GitHub, l'archive hors ligne, et les plugins. */
export function Updates({ apps, jobs = [], reloadApps, onCount }: { apps?: AppInfo[] | null; jobs?: Job[]; reloadApps?: () => Promise<void>; onCount: (n: number) => void }) {
  const { info, setInfo, reload } = useUpdates();
  // Le compteur du menu suit chaque recherche.
  const count = info ? coreUpdateCount(info) : 0;
  useEffect(() => onCount(count), [count, onCount]);
  const [asked, setAsked] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [sent, setSent] = useState<number | null>(null);
  const [keying, setKeying] = useState(false);
  // « Tout mettre à jour » : le Core (qui redémarre) une fois les plugins à jour.
  const [coreNext, setCoreNext] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const done = info?.job?.step === 'done';
  const pluginsBusy = jobs.some(running);
  const dailyBase = useMemo(() => (info ? { daily: info.daily } : null), [info?.daily]); // eslint-disable-line react-hooks/exhaustive-deps
  const daily = usePending<{ daily: boolean }>('updates.daily', '', dailyBase);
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
  useEffect(() => {
    if (!coreNext || pluginsBusy || !info) return;
    setCoreNext(false);
    void updateCore(info.checked).then((r) => r && setInfo(r));
  }, [coreNext, pluginsBusy, info, setInfo]);

  const hero = (actions?: ReactNode) => <PageHero icon={<CloudDownload size={26} />} title={t('Updates')} actions={actions} />;
  if (!info) return hero();
  const c = info.checked;
  const checking = asked || !!info.checking;

  const check = async () => {
    setAsked(true);
    // Le pilote NVIDIA et le noyau : relus (la carte Système suit d'elle-même).
    void api('POST', '/api/updates/system/check').catch(() => {});
    try {
      setInfo(await api<UpdatesInfo>('POST', '/api/updates/check'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setAsked(false);
  };
  const updateCoreNow = async () => {
    const r = await updateCore(c);
    if (r) setInfo(r);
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
    try {
      setInfo(await api<UpdatesInfo>('PUT', '/api/updates/core/key', { key }));
      toast(key ? t('Key saved') : t('Key removed'));
      setKeying(false);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };

  const coreJob = info.job;
  const coreBusy = (!!coreJob && running(coreJob)) || restarting;
  const newer = !!c.core?.newer;
  const blocked = newer ? (c.core?.blocked ?? []) : [];

  // L'état du Core, en direct.
  const tone = coreBusy ? undefined : newer ? 'accent' : c.core?.error ? 'bad' : c.core ? 'ok' : undefined;
  const state = coreBusy
    ? t('Updating…')
    : newer
      ? t('{v} available', { v: c.core?.latest ?? '' })
      : c.core?.error
        ? t('Cannot check')
        : c.core
          ? t('Up to date')
          : checking
            ? t('Looking for updates…')
            : t('Not checked yet');

  // Les plugins : leur version, la nouvelle, leur mise à jour.
  const list = apps ?? [];
  const checks = c.apps ?? {};
  const busy = (a: AppInfo) => {
    const j = appJob(jobs, a);
    return j && running(j) ? j : null;
  };
  const outdated = list.filter((a) => checks[a.id]?.newer);
  const n = outdated.length + (newer ? 1 : 0);
  const updateAll = async () => {
    for (const a of outdated) if (!busy(a)) await updateApp(a);
    await reloadApps?.();
    if (newer) setCoreNext(true);
  };

  return (
    <>
      {hero(
        <>
          <button type="button" className="st-btn" disabled={checking} onClick={() => void check()}>
            <RefreshCw size={14} className={checking ? 'st-spin' : undefined} /> {checking ? t('Checking…') : t('Check now')}
          </button>
          {newer && !coreBusy && (
            <button type="button" className="st-btn primary" onClick={() => void updateCoreNow()}>
              <Download size={14} /> {t('Update')}
            </button>
          )}
        </>,
      )}
      {restarting && <div className="core-job">{t('The Core is restarting; this page reloads by itself.')}</div>}
      <Bento>
        <Tile icon={<CircleArrowUp size={15} />} title="Strata Core" span={2}>
          <span className="core-sys-vers">
            <span className="core-sys-ver big">{info.core.version}</span>
            {newer && (
              <>
                <ArrowRight size={14} />
                <span className="core-sys-ver big next">{c.core?.latest}</span>
              </>
            )}
          </span>
          <div className="core-sys-rows">
            <Row label={t('State')} title={c.core?.error ? friendly(c.core.error) : undefined}>
              <State tone={tone}>{state}</State>
            </Row>
            <Row label={t('Last check')}>{c.at ? <Ago at={c.at} /> : '—'}</Row>
            {info.systemFiles && <SystemFilesRow files={info.systemFiles} reload={reload} />}
            {blocked.length > 0 && (
              <Row label={t('Blocking')} title={blocked.map((b) => t('{app} {version} accepts only the Core {range}', { app: plainName(b.name), version: b.version, range: b.needs })).join('\n')}>
                <State tone="warn">{blocked.map((b) => `${plainName(b.name)} ${b.version} · Core ${b.needs}`).join(' · ')}</State>
              </Row>
            )}
            <Row label={t('Check every day')} changed={daily.mark('daily').changed}>
              <Switch
                checked={daily.view?.daily ?? info.daily}
                onChange={(v) => daily.set({ daily: v })}
                title={t('Updates are never installed by themselves')}
              />
            </Row>
          </div>
          {coreJob && (running(coreJob) || coreJob.step === 'failed') && <JobLine job={coreJob} name="Core" />}
        </Tile>
        <Tile icon={<KeyRound size={15} />} title={t('GitHub access')} span={1}>
          <div>
            <div className="st-field-label">{t('General GitHub key')}</div>
            <div className="st-mono st-muted core-sys-repo">{info.core.repo}</div>
          </div>
          {info.core.key ? <State tone="ok">{t('Key saved')}</State> : <State>{t('No key')}</State>}
          <div className="core-sys-foot">
            <button type="button" className="st-btn small" onClick={() => setKeying(true)}>
              {info.core.key ? t('Replace') : t('Add')}
            </button>
          </div>
        </Tile>
        <Tile icon={<FileArchive size={15} />} title={t('Offline update')} span={1}>
          <input ref={picker} type="file" accept=".gz,.tgz,application/gzip" hidden onChange={(e) => e.target.files?.[0] && void sendArchive(e.target.files[0])} />
          <button type="button" className="core-sys-drop" title={info.core.exe} disabled={sent !== null || restarting} onClick={() => picker.current?.click()}>
            <Upload size={18} />
            <b>{t('Send an archive')}</b>
            <small>strata-core-x.y.z-linux-x86_64.tar.gz</small>
          </button>
          {sent !== null && !restarting && (
            <div className="core-progress">
              <span style={{ width: `${Math.round(sent * 100)}%` }} />
            </div>
          )}
        </Tile>
        <SystemTile />
        <Tile
          icon={<Package size={15} />}
          title={t('Plugins')}
          span={4}
          right={
            n > 1 && (
              <button type="button" className="st-btn small core-sys-hb" disabled={coreNext || coreBusy} onClick={() => void updateAll()}>
                {t('Update all ({n})', { n })}
              </button>
            )
          }
        >
          {list.length === 0 ? (
            <Empty text={t('No app installed')} />
          ) : (
            <div className="core-sys-scroll">
              <Table className="core-sys-table">
                <thead>
                  <tr>
                    <th style={{ width: 260 }}>{t('Plugin')}</th>
                    <th>{t('Version')}</th>
                    <th>{t('State')}</th>
                    <th className="fit" />
                  </tr>
                </thead>
                <tbody>
                  {list.map((a) => {
                    const x = checks[a.id];
                    const job = busy(a);
                    const Icon = appIcon(a.icon);
                    return (
                      <tr key={a.id}>
                        <td>
                          <span className="core-sys-name">
                            <Icon size={18} />
                            {plainName(a.name)}
                          </span>
                        </td>
                        <td>
                          <span className="core-sys-vers">
                            <span className="core-sys-ver">{a.version}</span>
                            {x?.newer && x.latest && (
                              <>
                                <ArrowRight size={13} />
                                <span className="core-sys-ver next">{x.latest}</span>
                              </>
                            )}
                          </span>
                        </td>
                        <td>
                          {job ? (
                            <State>{t('Updating…')}</State>
                          ) : x?.newer ? (
                            <State tone="accent">{t('Available')}</State>
                          ) : x?.error ? (
                            <State tone="bad" title={friendly(x.error)}>
                              {t('Cannot check')}
                            </State>
                          ) : x ? (
                            <State tone="ok">{t('Up to date')}</State>
                          ) : (
                            <State>{t('Not checked yet')}</State>
                          )}
                        </td>
                        <td className="r">
                          {job ? (
                            <JobButton job={job} label={t('Updating…')} />
                          ) : (
                            x?.newer && (
                              <button type="button" className="st-btn small" onClick={() => void updateApp(a).then(() => reloadApps?.())}>
                                {t('Install')}
                              </button>
                            )
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </Table>
            </div>
          )}
        </Tile>
      </Bento>
      {keying && (
        <KeyDialog
          repo={info.core.repo}
          title={t('General GitHub key')}
          hint={t('A GitHub token that can read the private repositories (Contents: read). It serves every repository without its own key. Kept on the server, never shown again.')}
          has={info.core.key}
          onClose={() => setKeying(false)}
          onSave={saveKey}
        />
      )}
    </>
  );
}

// ---------- Le pilote NVIDIA et le noyau ----------

interface SysPkg {
  name: string;
  kind: 'nvidia' | 'kernel';
  from: string;
  to: string;
  held: boolean;
}

type Reason = 'mismatch' | 'nvidia' | 'kernel' | 'system';

interface SysInfo {
  /** Le service root est posé (par l'installateur). */
  available: boolean;
  status: {
    gpu: boolean;
    module?: string | null;
    library?: string | null;
    kernel: string;
    packages: SysPkg[];
    reboot: Reason[];
    error?: string | null;
  };
  mismatch: boolean;
  running: boolean;
  progress?: string | null;
  last?: { action?: 'refresh' | 'upgrade' | 'reboot' | null; start: number; end?: number | null; ok: boolean; error?: string | null; packages: string[]; rebooting: boolean } | null;
  schedule: { auto: boolean; hour: number; days: number[] };
  onAir: number;
}

const DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
const HOURS = Array.from({ length: 24 }, (_, h) => ({ value: String(h), label: `${String(h).padStart(2, '0')}:00` }));
/** La version d'un paquet sans sa révision Ubuntu (« 580.105.08-0ubuntu0.24.04.1 » → « 580.105.08 »). */
const upstream = (v: string) => v.split('-')[0];
/** Le créneau automatique, en une ligne (sa valeur d'avant, sous la ligne changée). */
const slotText = (s: SysInfo['schedule']) => (s.auto ? [...[...s.days].sort().map((i) => tc('day', DAYS[i - 1])), HOURS[s.hour]?.label ?? ''].join(' ') : t('Off'));

/** Le pilote NVIDIA (s'il y a une carte) et le noyau : ce qui attend, la mise à jour avec le
 *  redémarrage, le créneau automatique, la dernière opération. */
function SystemTile() {
  const [info, setInfo] = useJsonState<SysInfo | null>(null);
  const [asked, setAsked] = useState(false);
  const [log, setLog] = useState<string | null>(null);
  useRepeat('system', info?.running ? 2000 : 10000, (alive) =>
    api<SysInfo>('GET', '/api/updates/system')
      .then((r) => alive() && setInfo(r))
      .catch(() => {}),
  );
  // Le serveur redémarre : la page suit.
  const rebooting = asked && !!info && !info.running && !!info.last?.rebooting;
  useEffect(() => {
    if (rebooting) expectRestart('restart');
  }, [rebooting]);
  const d = usePending<SysInfo['schedule']>('updates.schedule', '', info?.schedule ?? null);
  if (!info) return null;
  const st = info.status;
  const of = (k: SysPkg['kind']) => st.packages.filter((p) => p.kind === k);
  const list = (ps: SysPkg[]) => ps.map((p) => `${p.name} ${p.from} → ${p.to}${p.held ? ` (${t('held')})` : ''}`).join('\n');

  const apply = async (action: 'upgrade' | 'reboot') => {
    const ok = await confirmDialog({
      title: action === 'upgrade' ? t('Update the NVIDIA driver and the kernel, then restart the server?') : t('Restart the server?'),
      message: info.onAir > 0 ? t('{n} outputs on air: they stop.', { n: info.onAir }) : undefined,
      confirm: action === 'upgrade' ? t('Update and restart') : tc('sys', 'Restart'),
      danger: info.onAir > 0,
    });
    if (!ok) return;
    try {
      setInfo(await api<SysInfo>('POST', '/api/updates/system/apply', { action, force: info.onAir > 0 }));
      setAsked(true);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  // Le créneau automatique attend l'enregistrement (en haut).
  const save = (schedule: SysInfo['schedule']) => d.set({ ...schedule, days: [...schedule.days].sort((a, b) => a - b) });
  const openLog = async () => {
    try {
      setLog((await api<{ text: string }>('GET', '/api/updates/system/log')).text);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };

  const reboot = (r: Reason[]) => st.reboot.some((x) => r.includes(x));
  const state = (ps: SysPkg[], needs: boolean) =>
    st.error ? (
      <State tone="bad" title={friendly(st.error)}>
        {t('Cannot check')}
      </State>
    ) : needs ? (
      <State tone="warn">{t('Restart needed')}</State>
    ) : ps.length > 0 ? (
      <State tone="accent" title={list(ps)}>
        {t('Update available')}
      </State>
    ) : (
      <State tone="ok">{t('Up to date')}</State>
    );
  const next = (ps: SysPkg[], main: (p: SysPkg) => boolean) => {
    const p = ps.find(main) ?? ps[0];
    return p ? upstream(p.to) : null;
  };
  const rows: { name: string; now: string; next: string | null; state: ReactNode }[] = [];
  if (st.gpu) {
    const ps = of('nvidia');
    rows.push({
      name: t('NVIDIA driver'),
      now: st.module ?? st.library ?? '—',
      next: next(ps, (p) => p.name.startsWith('nvidia-driver-')),
      state: state(ps, info.mismatch || reboot(['mismatch', 'nvidia'])),
    });
  }
  const ks = of('kernel');
  rows.push({ name: t('Kernel'), now: st.kernel || '—', next: next(ks, (p) => p.name === 'linux-image-generic' || p.name === 'linux-generic'), state: state(ks, reboot(['kernel', 'system'])) });

  const last = info.last?.action && info.last.action !== 'refresh' ? info.last : null;
  const s = d.view ?? info.schedule;
  const action = info.running ? (
    <State title={info.progress ?? undefined}>
      <RefreshCw size={12} className="st-spin" /> {t('Updating…')}
    </State>
  ) : !info.available ? (
    st.packages.length > 0 || st.reboot.length > 0 ? (
      <State tone="warn" title={t('Run the installer again (update) to apply them from here.')}>
        {t('Installer to run again')}
      </State>
    ) : null
  ) : st.packages.length > 0 ? (
    <button type="button" className="st-btn small primary core-sys-hb" onClick={() => void apply('upgrade')}>
      <Download size={13} /> {t('Update and restart')}
    </button>
  ) : st.reboot.length > 0 ? (
    <button type="button" className="st-btn small core-sys-hb" onClick={() => void apply('reboot')}>
      <RotateCw size={13} /> {tc('sys', 'Restart')}
    </button>
  ) : null;

  return (
    <Tile icon={<Cpu size={15} />} title={t('System')} span={4} right={action}>
      <div className="core-sys-scroll">
        <Table className="core-sys-table">
          <tbody>
            {rows.map((r) => (
              <tr key={r.name}>
                <td style={{ width: 260 }}>{r.name}</td>
                <td>
                  <span className="core-sys-vers">
                    <span className="core-sys-ver">{r.now}</span>
                    {r.next && (
                      <>
                        <ArrowRight size={13} />
                        <span className="core-sys-ver next">{r.next}</span>
                      </>
                    )}
                  </span>
                </td>
                <td>{r.state}</td>
              </tr>
            ))}
          </tbody>
        </Table>
      </div>
      <div className="core-sys-rows">
        <Row label={t('Automatic slot')} changed={d.dirty && info?.schedule ? { old: slotText(info.schedule), revert: d.discard } : undefined}>
          <span className="core-sys-vers">
            {s.auto && (
              <>
                <div className="st-segmented" role="group">
                  {DAYS.map((d, i) => {
                    const on = s.days.includes(i + 1);
                    return (
                      <button
                        key={d}
                        type="button"
                        aria-pressed={on}
                        className={on ? 'on' : ''}
                        onClick={() => void save({ ...s, days: on ? s.days.filter((x) => x !== i + 1) : [...s.days, i + 1] })}
                      >
                        {tc('day', d)}
                      </button>
                    );
                  })}
                </div>
                <Dropdown value={String(s.hour)} options={HOURS} onChange={(h) => void save({ ...s, hour: Number(h) })} />
              </>
            )}
            <Switch checked={s.auto} disabled={!info.available} onChange={(auto) => void save({ ...s, auto })} />
          </span>
        </Row>
        {last && (
          <Row label={t('Last operation')} title={last.error ? friendly(last.error) : last.packages.join('\n') || undefined}>
            <span className="core-sys-vers">
              {formatDateTime(last.start * 1000)}
              {last.end ? <State tone={last.ok ? 'ok' : 'bad'}>{last.ok ? t('Succeeded') : t('Failed')}</State> : null}
              <button type="button" className="st-btn small" title={t('Log')} onClick={() => void openLog()}>
                <ScrollText size={13} />
              </button>
            </span>
          </Row>
        )}
      </div>
      {log !== null && (
        <Modal title={t('Log')} icon={<ScrollText size={16} />} onClose={() => setLog(null)}>
          <pre className="core-log" style={{ margin: 0 }}>{log}</pre>
        </Modal>
      )}
    </Tile>
  );
}
