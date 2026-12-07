// Réglages › Ce serveur › Mises à jour : la version du Core, la recherche (à la demande et chaque
// jour), sa mise à jour (depuis GitHub ou une archive), la clé GitHub générale. Les applis se mettent
// à jour depuis la Bibliothèque (même recherche, même `/api/updates`).
import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowRight, CircleAlert, CircleArrowUp, CircleCheck, Download, FileArchive, KeyRound, Loader2, RefreshCw } from 'lucide-react';
import { Badge, Card, Field, Modal, PageHead, Switch, confirmDialog, t, timeAgo, toast } from '@strata/ui';
import { api, expectRestart, upload } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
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

/** Le nombre de mises à jour du Core qui attendent (0 ou 1) : celles des applis sont dans la Bibliothèque. */
export const coreUpdateCount = (u: Pick<UpdatesInfo, 'checked'>) => (u.checked.core?.newer ? 1 : 0);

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

/** La page Mises à jour : le Core seul (les applis se mettent à jour depuis la Bibliothèque). */
export function Updates({ onCount }: { apps?: AppInfo[] | null; jobs?: Job[]; reloadApps?: () => Promise<void>; onCount: (n: number) => void }) {
  const { info, setInfo } = useUpdates();
  // Le compteur du menu suit chaque recherche.
  const count = info ? coreUpdateCount(info) : 0;
  useEffect(() => onCount(count), [count, onCount]);
  const [asked, setAsked] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [sent, setSent] = useState<number | null>(null);
  const [keying, setKeying] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const done = info?.job?.step === 'done';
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

  // L'état du Core, en direct.
  const tone = coreBusy ? 'busy' : checking && !c.core ? 'busy' : newer ? 'newer' : c.core?.error ? 'bad' : c.core ? 'ok' : 'idle';
  const state = coreBusy
    ? t('Updating…')
    : newer
      ? t('Version {version} is available', { version: c.core?.latest ?? '' })
      : c.core?.error
        ? t('Cannot check')
        : c.core
          ? t('Up to date')
          : checking
            ? t('Looking for updates…')
            : t('Not checked yet');

  return (
    <>
      <PageHead title={t('Updates')}>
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
          <b>
            Strata Core <span className="core-upd-v">{info.core.version}</span>
            {newer && (
              <>
                <ArrowRight size={14} className="core-upd-arrow" />
                <span className="core-upd-v next">{c.core?.latest}</span>
              </>
            )}
          </b>
          <span title={c.core?.error ? friendly(c.core.error) : undefined}>
            {state}
            {c.at && (
              <>
                {' · '}
                {t('Last check')} <Ago at={c.at} />
              </>
            )}
          </span>
        </div>
        {newer && !coreBusy && (
          <button type="button" className="st-btn primary" onClick={() => void updateCoreNow()}>
            <Download size={14} /> {t('Update')}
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
      {newer && c.core!.blocked.length > 0 && (
        <p className="core-upd-warn">
          <CircleAlert size={13} /> {c.core!.blocked.map((b) => t('{app} {version} accepts only the Core {range}', { app: plainName(b.name), version: b.version, range: b.needs })).join(' · ')}
        </p>
      )}
      {coreJob && (running(coreJob) || coreJob.step === 'failed') && <JobLine job={coreJob} name="Core" />}

      <div className="core-upd-grid">
        <Card icon={<KeyRound size={16} />} title={t('GitHub access')}>
          <div className="core-upd-keys">
            <div className="core-upd-key">
              <div>
                <b>{t('General GitHub key')}</b>
                <span className="st-mono st-muted">{info.core.repo}</span>
              </div>
              {info.core.key ? <Badge tone="ok">{t('Key saved')}</Badge> : <Badge>{t('No key')}</Badge>}
              <button type="button" className="st-btn small" onClick={() => setKeying(true)}>
                {info.core.key ? t('Replace') : t('Add')}
              </button>
            </div>
          </div>
        </Card>
        <Card icon={<FileArchive size={16} />} title={t('Offline update')}>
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
