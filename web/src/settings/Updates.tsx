// Réglages › Système › Mises à jour : le Core (sa version, la nouvelle, sa mise à jour) ; le système
// (les fichiers du système, le pilote NVIDIA et le noyau, `/api/updates/system`) ; les plugins et
// leur mise à jour (même recherche, même `/api/updates`) ; la recherche (à la demande et chaque
// jour) et la clé GitHub générale ; l'archive hors ligne ; l'historique.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ArrowRight, CircleArrowUp, Copy, Cpu, Download, FileArchive, History, KeyRound, Package, RefreshCw, RotateCw, ScrollText, Search, Upload } from 'lucide-react';
import { Button, Dropdown, Empty, Field, IconButton, Modal, Switch, confirmDialog, formatDateTime, t, tc, timeAgo, toast, Table } from '@strata/ui';
import { useRevs } from '../resource';
import { api, expectRestart, upload } from '../api';
import { copyText } from '../copy';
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
  /** Une version encore plus récente, qui n'accepte pas ce Core. */
  blocked?: { version: string; needs: string };
  error?: string;
}

/** « ≥ 0.6.0 » */
export const needsText = (needs: string) => t('Needs the Core {range}', { range: needs.replace(/>=/g, '≥ ').replace(/</g, '< ') });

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
  const retry = async () => {
    try {
      await api('POST', '/api/updates/system/apply', { action: 'system-files' });
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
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
              <LogButton of="files" />
              <IconButton tip={t('Apply again')} icon={<RotateCw size={13} />} onClick={() => void retry()} />
            </>
          ) : files.state === 'installer' ? (
            <>
              <State tone="warn">{t('Installer to run again')}</State>
              {files.command && <IconButton tip={t('Copy')} icon={<Copy size={13} />} onClick={() => void copyText(files.command ?? '')} />}
            </>
          ) : files.restartCore ? (
            <State tone="warn">{t('Restart needed')}</State>
          ) : (
            <State tone="ok">{t('Up to date')}</State>
          )}
        </span>
      </Row>
      {files.state === 'installer' && files.command && <pre className="core-pre">{files.command}</pre>}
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

/** Le nombre de mises à jour qui attendent, le seul que montrent les pages : le Core, les plugins
 * et le système (compté par le serveur). */
export const updateCount = (u: Pick<UpdatesInfo, 'count'>) => u.count ?? 0;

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
/** Une version, et la suivante quand il y en a une (`off` : elle ne s'installe pas). */
function Vers({ from, to, big, off }: { from: string; to?: string | null; big?: boolean; off?: boolean }) {
  return (
    <span className="core-sys-vers">
      <span className={`core-sys-ver${big ? ' big' : ''}`}>{from}</span>
      {to && (
        <>
          <ArrowRight size={big ? 14 : 13} />
          <span className={`core-sys-ver${off ? '' : ' next'}${big ? ' big' : ''}`}>{to}</span>
        </>
      )}
    </span>
  );
}

/** Une action de l'historique (le journal des actions). */
interface Action {
  at: number;
  name: string;
  action: string;
  object: string;
}

/** La page Mises à jour : le Core, le système, les plugins, la recherche, l'archive hors ligne,
 *  l'historique. Les mises à jour partent aussitôt ; « Chercher chaque jour » et le créneau
 *  automatique attendent l'« Enregistrer » du Core. */
export function Updates({ apps, jobs = [], reloadApps, onCount }: { apps?: AppInfo[] | null; jobs?: Job[]; reloadApps?: () => Promise<void>; onCount: (n: number) => void }) {
  const { info, setInfo, reload } = useUpdates();
  // Le compteur du menu suit chaque recherche.
  const count = info ? updateCount(info) : 0;
  useEffect(() => onCount(count), [count, onCount]);
  const [asked, setAsked] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [sent, setSent] = useState<number | null>(null);
  const [keying, setKeying] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const done = info?.job?.step === 'done';
  const dailyBase = useMemo(() => (info ? { daily: info.daily } : null), [info?.daily]); // eslint-disable-line react-hooks/exhaustive-deps
  const daily = usePending<{ daily: boolean }>('updates.daily', '', dailyBase);
  const sys = useSystem();
  // L'historique : les mises à jour notées au journal des actions.
  const revs = useRevs(['updates', 'apps']);
  const [hist, setHist] = useJsonState<Action[] | null>(null);
  useEffect(() => {
    api<{ entries: Action[] }>('GET', '/api/health/actions?q=updated&limit=200')
      .then((r) => setHist(r.entries.filter((e) => e.action === 'Updated the Core' || e.action === 'Updated')))
      .catch(() => setHist([]));
  }, [revs, setHist]);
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

  const hero = (sub?: ReactNode, actions?: ReactNode) => <PageHero title={t('Updates')} sub={sub} actions={actions} />;
  if (!info) return hero();
  const c = info.checked;
  const checking = asked || !!info.checking;

  const check = async () => {
    setAsked(true);
    // Le pilote NVIDIA et le noyau : relus (le bloc Système suit de lui-même).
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

  // Les plugins : leur version, la nouvelle, leur mise à jour.
  const list = apps ?? [];
  const checks = c.apps ?? {};
  const busy = (a: AppInfo) => {
    const j = appJob(jobs, a);
    return j && running(j) ? j : null;
  };
  const outdated = list.filter((a) => checks[a.id]?.newer);
  const updateAll = async () => {
    for (const a of outdated) if (!busy(a)) await updateApp(a);
    await reloadApps?.();
  };
  const updateOne = (a: AppInfo) => void updateApp(a).then(() => reloadApps?.());
  const iconOf = (name: string) => list.find((a) => plainName(a.name) === plainName(name))?.icon;

  const ago = c.at ? <Ago at={c.at} /> : null;
  // L'historique : le Core, les plugins (journal des actions), le système (sa dernière opération).
  const last = sys?.last?.action && sys.last.action !== 'refresh' ? sys.last : null;
  const lines: { at: number; what: string; icon?: ReactNode; who?: string; state?: ReactNode }[] = [
    ...(hist ?? []).map((h) => {
      const core = h.action === 'Updated the Core';
      const I = core ? null : appIcon(iconOf(h.object) ?? '');
      return { at: h.at, what: core ? 'Strata Core' : plainName(h.object), icon: I ? <I size={18} /> : <CircleArrowUp size={15} />, who: h.name };
    }),
    ...(last
      ? [
          {
            at: last.start * 1000,
            what: last.action === 'reboot' ? tc('sys', 'Restart') : t('System'),
            icon: <Cpu size={15} />,
            state: last.end ? <State tone={last.ok ? 'ok' : 'bad'} title={last.error ? friendly(last.error) : last.packages.join('\n') || undefined}>{last.ok ? t('Succeeded') : t('Failed')}</State> : <State>{t('Updating…')}</State>,
          },
        ]
      : []),
  ].sort((a, b) => b.at - a.at);

  return (
    <>
      {hero(
        ago && <span className="st-muted">{ago}</span>,
        <Button icon={<RefreshCw size={14} className={checking ? 'st-spin' : undefined} />} disabled={checking} onClick={() => void check()}>
          {checking ? t('Checking…') : t('Check now')}
        </Button>,
      )}
      {restarting && <div className="core-job">{t('The Core is restarting; this page reloads by itself.')}</div>}
      <Bento>
        <Tile icon={<CircleArrowUp size={15} />} title="Strata Core" span={2} className="rf-core">
          <div className="rf-core-top">
            <Vers big from={info.core.version} to={newer ? c.core?.latest : null} />
            <span className="st-spacer" />
            {coreBusy ? (
              <State>
                <RefreshCw size={12} className="st-spin" /> {t('Updating…')}
              </State>
            ) : newer ? (
              <Button variant="primary" icon={<Download size={14} />} onClick={() => void updateCoreNow()}>
                {t('Update')}
              </Button>
            ) : c.core?.error ? (
              <State tone="bad" title={friendly(c.core.error)}>
                {t('Cannot check')}
              </State>
            ) : c.core ? (
              <State tone="ok">{t('Up to date')}</State>
            ) : (
              <State>{checking ? t('Looking for updates…') : t('Not checked yet')}</State>
            )}
          </div>
          {coreJob && (running(coreJob) || coreJob.step === 'failed') && <JobLine job={coreJob} name="Core" />}
          {blocked.length > 0 && (
            <div className="core-sys-rows">
              <Row label={t('Blocking')} title={blocked.map((b) => t('{app} {version} accepts only the Core {range}', { app: plainName(b.name), version: b.version, range: b.needs })).join('\n')}>
                <State tone="warn">{blocked.map((b) => `${plainName(b.name)} ${b.version} · Core ${b.needs}`).join(' · ')}</State>
              </Row>
            </div>
          )}
        </Tile>
        <SystemTile sys={sys} files={info.systemFiles ?? null} reload={reload} />
        <Tile
          icon={<Package size={15} />}
          title={t('Plugins')}
          span={4}
          flush
          right={
            outdated.length > 1 && (
              <Button size="sm" className="core-sys-hb" disabled={outdated.every((a) => busy(a))} onClick={() => void updateAll()}>
                {t('Update all ({n})', { n: outdated.length })}
              </Button>
            )
          }
        >
          {list.length === 0 ? (
            <Empty text={t('No app installed')} />
          ) : (
            <Table className="rf-plugins">
              <thead>
                <tr>
                  <th>{t('Plugin')}</th>
                  <th>{t('Version')}</th>
                  <th className="rf-hide-m">{t('State')}</th>
                  <th className="act" />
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
                        <span className="core-sys-name rf-prog">
                          <span className="rf-logo">
                            <Icon size={18} />
                          </span>
                          {plainName(a.name)}
                        </span>
                      </td>
                      <td>
                        <Vers from={a.version} to={x?.newer ? x.latest : x?.blocked?.version} off={!x?.newer} />
                      </td>
                      <td className="rf-hide-m">
                        {job ? (
                          <State>{t('Updating…')}</State>
                        ) : x?.newer ? (
                          <span className="core-sys-vers">
                            <State tone="ok">{t('Available')}</State>
                            {x.blocked && (
                              <State tone="warn">
                                {x.blocked.version} · {needsText(x.blocked.needs)}
                              </State>
                            )}
                          </span>
                        ) : x?.blocked ? (
                          <State tone="warn">{needsText(x.blocked.needs)}</State>
                        ) : x?.error ? (
                          <State tone="bad" title={friendly(x.error)}>
                            {t('Cannot check')}
                          </State>
                        ) : x ? (
                          <State>{t('Up to date')}</State>
                        ) : (
                          <State>{t('Not checked yet')}</State>
                        )}
                      </td>
                      <td className="act">
                        {job ? (
                          <JobButton job={job} label={t('Updating…')} />
                        ) : (
                          x?.newer && (
                            <>
                              <Button size="sm" className="rf-hide-m" onClick={() => updateOne(a)}>
                                {t('Update')}
                              </Button>
                              <IconButton tip={t('Update')} className="rf-show-m" icon={<Download size={14} />} onClick={() => updateOne(a)} />
                            </>
                          )
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </Table>
          )}
        </Tile>
        <Tile icon={<Search size={15} />} title={tc('updates', 'Search')} span={2}>
          <div className="core-sys-rows">
            <Row label={t('Last check')}>{ago ?? '—'}</Row>
            <Row label={t('Check every day')} changed={daily.mark('daily').changed}>
              <Switch checked={daily.view?.daily ?? info.daily} onChange={(v) => daily.set({ daily: v })} title={t('Updates are never installed by themselves')} />
            </Row>
            <Row label="GitHub" title={info.core.repo}>
              {info.core.key ? <State tone="ok">{t('Key saved')}</State> : <State>{t('No key')}</State>}
              <Button size="sm" variant="ghost" onClick={() => setKeying(true)}>
                {info.core.key ? t('Replace') : t('Add')}
              </Button>
            </Row>
          </div>
        </Tile>
        <Tile icon={<FileArchive size={15} />} title={t('Offline update')} span={2}>
          <input ref={picker} type="file" accept=".gz,.tgz,application/gzip" hidden onChange={(e) => {
            const file = e.target.files?.[0];
            // Vidé : le même fichier peut être choisi de nouveau.
            e.target.value = '';
            if (file) void sendArchive(file);
          }} />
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
        <Tile icon={<History size={15} />} title={t('History')} span={4} flush>
          <Table className="rf-hist">
            <tbody>
              {lines.slice(0, 10).map((h, i) => (
                <tr key={`${h.at}-${i}`}>
                  <td className="rf-when rf-hide-m">{formatDateTime(h.at)}</td>
                  <td>
                    <span className="core-sys-name rf-prog">
                      <span className="rf-logo">{h.icon}</span>
                      <span className="rf-hist-n">
                        {h.what}
                        <small className="rf-show-m rf-when">{formatDateTime(h.at)}</small>
                      </span>
                    </span>
                  </td>
                  <td className="rf-hide-m st-muted">{h.who ?? ''}</td>
                  <td className="act">
                    <span className="core-sys-vers">
                      {h.state}
                      {!h.who && sys && <LogButton of="" />}
                    </span>
                  </td>
                </tr>
              ))}
              {!lines.length && (
                <tr>
                  <td className="st-muted">—</td>
                </tr>
              )}
            </tbody>
          </Table>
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

/** Le journal d'une opération du système (`of` : `files`, les fichiers du système ; '' : la dernière). */
function LogButton({ of }: { of: string }) {
  const [log, setLog] = useState<string | null>(null);
  const open = async () => {
    try {
      setLog((await api<{ text: string }>('GET', `/api/updates/system/log${of ? `?of=${of}` : ''}`)).text);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <>
      <IconButton tip={t('Log')} icon={<ScrollText size={13} />} onClick={() => void open()} />
      {log !== null && (
        <Modal title={t('Log')} icon={<ScrollText size={16} />} onClose={() => setLog(null)}>
          <pre className="core-log" style={{ margin: 0 }}>{log}</pre>
        </Modal>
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

/** Le pilote NVIDIA et le noyau (`/api/updates/system`), relus. */
function useSystem() {
  const [info, setInfo] = useJsonState<SysInfo | null>(null);
  useRepeat('system', info?.running ? 2000 : 10000, (alive) =>
    api<SysInfo>('GET', '/api/updates/system')
      .then((r) => alive() && setInfo(r))
      .catch(() => {}),
  );
  return info;
}

const DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
const HOURS = Array.from({ length: 24 }, (_, h) => ({ value: String(h), label: `${String(h).padStart(2, '0')}:00` }));
/** La version d'un paquet sans sa révision Ubuntu (« 580.105.08-0ubuntu0.24.04.1 » → « 580.105.08 »). */
const upstream = (v: string) => v.split('-')[0];
/** La version du noyau d'un paquet (« 6.8.0-51.52 » → « 6.8.0-51 »). */
const kernelOf = (v: string) => /^\d+\.\d+\.\d+-\d+/.exec(v)?.[0] ?? upstream(v);
/** Le créneau automatique, en une ligne (sa valeur d'avant, sous la ligne changée). */
const slotText = (s: SysInfo['schedule']) => (s.auto ? [...[...s.days].sort().map((i) => tc('day', DAYS[i - 1])), HOURS[s.hour]?.label ?? ''].join(' ') : t('Off'));

/** Le système : les fichiers du système de cette version, le pilote NVIDIA (s'il y a une carte) et
 *  le noyau (leur prochaine version), la mise à jour avec le redémarrage, le créneau automatique. */
function SystemTile({ sys: info, files, reload }: { sys: SysInfo | null; files: SystemFiles | null; reload: () => Promise<void> }) {
  const [asked, setAsked] = useState(false);
  // Le serveur redémarre : la page suit.
  const rebooting = asked && !!info && !info.running && !!info.last?.rebooting;
  useEffect(() => {
    if (rebooting) expectRestart('restart');
  }, [rebooting]);
  const d = usePending<SysInfo['schedule']>('updates.schedule', '', info?.schedule ?? null);
  const filesRow = files && <SystemFilesRow files={files} reload={reload} />;
  if (!info)
    return (
      <Tile icon={<Cpu size={15} />} title={t('System')} span={2}>
        {filesRow && <div className="core-sys-rows">{filesRow}</div>}
      </Tile>
    );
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
      await api<SysInfo>('POST', '/api/updates/system/apply', { action, force: info.onAir > 0 });
      setAsked(true);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  // Le créneau automatique attend l'enregistrement (en haut).
  const save = (schedule: SysInfo['schedule']) => d.set({ ...schedule, days: [...schedule.days].sort((a, b) => a - b) });

  const reboot = (r: Reason[]) => st.reboot.some((x) => r.includes(x));
  // Ce qui n'est pas dit par les versions : une erreur, un redémarrage qui attend.
  const note = (ps: SysPkg[], needs: boolean) =>
    st.error ? (
      <State tone="bad" title={friendly(st.error)}>
        {t('Cannot check')}
      </State>
    ) : needs ? (
      <State tone="warn">{t('Restart needed')}</State>
    ) : ps.some((p) => p.held) ? (
      <State title={list(ps)}>{t('held')}</State>
    ) : null;
  const next = (ps: SysPkg[], main: (p: SysPkg) => boolean, v = upstream) => {
    const p = ps.find(main) ?? ps[0];
    return p ? v(p.to) : null;
  };
  const rows: { name: string; now: string; next: string | null; note: ReactNode; title?: string }[] = [];
  if (st.gpu) {
    const ps = of('nvidia');
    rows.push({ name: t('NVIDIA driver'), now: st.module ?? st.library ?? '—', next: next(ps, (p) => p.name.startsWith('nvidia-driver-')), note: note(ps, info.mismatch || reboot(['mismatch', 'nvidia'])), title: list(ps) || undefined });
  }
  const ks = of('kernel');
  rows.push({ name: t('Kernel'), now: st.kernel || '—', next: next(ks, (p) => p.name === 'linux-image-generic' || p.name === 'linux-generic', kernelOf), note: note(ks, reboot(['kernel', 'system'])), title: list(ks) || undefined });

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
    <Button size="sm" className="core-sys-hb" icon={<Download size={13} />} onClick={() => void apply('upgrade')}>
      {t('Update and restart')}
    </Button>
  ) : st.reboot.length > 0 ? (
    <Button size="sm" className="core-sys-hb" icon={<RotateCw size={13} />} onClick={() => void apply('reboot')}>
      {tc('sys', 'Restart')}
    </Button>
  ) : null;

  return (
    <Tile icon={<Cpu size={15} />} title={t('System')} span={2} right={action}>
      <div className="core-sys-rows">
        {filesRow}
        {rows.map((r) => (
          <Row key={r.name} label={r.name} title={r.title}>
            <span className="core-sys-vers">
              {r.note}
              <Vers from={r.now} to={r.next} />
            </span>
          </Row>
        ))}
        <Row label={t('Automatic slot')} changed={d.dirty && info.schedule ? { old: slotText(info.schedule), revert: d.discard } : undefined}>
          <span className="core-sys-vers">
            {s.auto && (
              <>
                <div className="st-segmented" role="group">
                  {DAYS.map((x, i) => {
                    const on = s.days.includes(i + 1);
                    return (
                      <button key={x} type="button" aria-pressed={on} className={on ? 'on' : ''} onClick={() => save({ ...s, days: on ? s.days.filter((y) => y !== i + 1) : [...s.days, i + 1] })}>
                        {tc('day', x)}
                      </button>
                    );
                  })}
                </div>
                <Dropdown value={String(s.hour)} options={HOURS} onChange={(h) => save({ ...s, hour: Number(h) })} />
              </>
            )}
            <Switch checked={s.auto} disabled={!info.available} onChange={(auto) => save({ ...s, auto })} />
          </span>
        </Row>
      </div>
    </Tile>
  );
}
