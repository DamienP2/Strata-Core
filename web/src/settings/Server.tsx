// Réglages › Ce serveur : la vue d'ensemble (avec ses mises à jour et ses plugins), le nom et les adresses, le HTTPS.
import type { ReactElement, ReactNode } from 'react';
import { appIcon, plainName } from '../icons';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { ArrowRight, CloudDownload, Download, FileKey, Globe, LayoutDashboard, Lock, Package, RefreshCw, RotateCw, Server as ServerIcon, ShieldCheck, TriangleAlert } from 'lucide-react';
import {
  Field, SaveBar, Segmented, confirmDialog, formatDate, formatDuration, formatTime, setTimezone, t, tn, toast,
} from '@strata/ui';
import { PageHero } from './PageHero';
import { api, expectRestart } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';
import type { AppInfo } from './Library';
import { JobButton, appJob, serviceTone, updateApp } from './Library';
import { running, type Job } from './Install';
import { updateCore, useUpdates, type UpdatesInfo } from './Updates';
import { Copy, ExternalLink, Link, Monitor, SlidersHorizontal } from 'lucide-react';
import { Bento, Tile } from './Bento';
import { Row, State } from './Rows';

type Mode = 'off' | 'strata' | 'company' | 'proxy';

interface Listening {
  port?: number | null;
  error?: string | null;
}

interface ServerInfo {
  name: string;
  dnsName: string;
  timezone: string;
  hostname: string;
  version: string;
  uptimeSecs: number;
  http: string | null;
  https: { mode: Mode; port: number; listening: Listening };
  scheme: string;
  addresses: { label: string; url: string; app?: string }[];
  apps: { installed: number; active: number };
}

interface CertInfo {
  origin: 'strata' | 'company';
  subject: string;
  issuer: string;
  names: string[];
  notBefore: number;
  notAfter: number;
  missing: string[];
}

interface HttpsInfo {
  mode: Mode;
  port: number;
  listening: Listening;
  cert: CertInfo | null;
  company: CertInfo | null;
  ca: boolean;
  names: string[];
  http: number | null;
}

function useServer() {
  const [info, setInfo] = useState<ServerInfo | null>(null);
  const reload = useCallback(async () => {
    try {
      setInfo(await api<ServerInfo>('GET', '/api/server'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  }, []);
  useEffect(() => {
    void reload();
  }, [reload]);
  return { info, setInfo, reload };
}



/** L'état du HTTPS : une pastille et son texte. */
function httpsLine(h: ServerInfo['https']) {
  const [tone, text] =
    h.mode === 'off' ? ['', t('HTTP only')] : h.mode === 'proxy' ? ['ok', t('By a relay in front of the Core')] : h.listening.port ? ['ok', t('Port {port}', { port: h.listening.port })] : ['bad', t('Not listening')];
  return (
    <span className="core-state">
      <span className={`st-dot ${tone}`} />
      {text}
    </span>
  );
}

/** Les mises à jour qui attendent (Core et plugins), et « tout mettre à jour » : le Core (qui redémarre)
 * une fois les plugins à jour. */
function useUpdateAll(apps: AppInfo[], jobs: Job[], reload: () => Promise<void>, { info, setInfo }: ReturnType<typeof useUpdates>) {
  const [coreNext, setCoreNext] = useState(false);
  const pluginsBusy = jobs.some(running);
  // À l'ouverture : une recherche si la dernière date de plus de 10 minutes (sans attendre).
  useEffect(() => {
    api<UpdatesInfo>('POST', '/api/updates/check?maxAge=600&background=true')
      .then(setInfo)
      .catch(() => {});
  }, [setInfo]);
  useEffect(() => {
    if (!coreNext || pluginsBusy || !info) return;
    setCoreNext(false);
    void updateCore(info.checked).then((r) => r && setInfo(r));
  }, [coreNext, pluginsBusy, info, setInfo]);
  const checks = info?.checked.apps ?? {};
  const busy = (a: AppInfo) => {
    const j = appJob(jobs, a);
    return j && running(j) ? j : null;
  };
  const outdated = apps.filter((a) => checks[a.id]?.newer);
  const coreNewer = !!info?.checked.core?.newer;
  const updateAll = async () => {
    for (const a of outdated) if (!busy(a)) await updateApp(a);
    await reload();
    if (coreNewer) setCoreNext(true);
  };
  return { n: outdated.length + (coreNewer ? 1 : 0), outdated, coreNewer, busy, coreNext, updateAll };
}

/** Les mises à jour qui attendent, chacune installable ; ce qui est à jour ; la dernière recherche. */
function UpdatesCard({ apps, reload, updates: { info, setInfo }, all, span }: { apps: AppInfo[]; reload: () => Promise<void>; updates: ReturnType<typeof useUpdates>; all: ReturnType<typeof useUpdateAll>; span?: number }) {
  const c = info?.checked;
  const checks = c?.apps ?? {};
  const coreJob = info?.job && running(info.job) ? info.job : null;
  const fresh = [...(c?.core && !all.coreNewer && !c.core.error ? ['Core'] : []), ...apps.filter((a) => checks[a.id] && !checks[a.id].newer && !checks[a.id].error).map((a) => plainName(a.name))];
  const failed = [...(c?.core?.error ? ['Core'] : []), ...apps.filter((a) => checks[a.id]?.error).map((a) => plainName(a.name))];
  const installCore = () => info && void updateCore(info.checked).then((r) => r && setInfo(r));
  const line = (key: string, name: string, from: string, to: string, job: Job | null, install: () => void) => (
    <div key={key} className="core-line">
      <span>{name}</span>
      <span className="core-ov-upd st-mono">
        <span className="st-muted">{from}</span>
        <ArrowRight size={12} className="st-muted" />
        <span>{to}</span>
        {job ? (
          <JobButton job={job} label={t('Updating…')} />
        ) : (
          <button type="button" className="st-icon-btn core-ov-get" title={t('Install')} aria-label={t('Install')} onClick={install}>
            <Download size={14} />
          </button>
        )}
      </span>
    </div>
  );
  return (
    <Tile icon={<CloudDownload size={15} />} title={t('Updates')} span={span}>
      <div className="core-lines">
        {all.coreNewer && line('core', 'Core', info!.core.version, c!.core!.latest ?? '', coreJob, installCore)}
        {all.outdated.map((a) => line(a.id, plainName(a.name), a.version, checks[a.id].latest ?? '', all.busy(a), () => void updateApp(a).then(reload)))}
        {fresh.length > 0 && (
          <div className="core-line">
            <span className="core-ov-names" title={fresh.join(' · ')}>
              {fresh.join(' · ')}
            </span>
            <span className="st-muted">{t('Up to date')}</span>
          </div>
        )}
        {failed.length > 0 && (
          <div className="core-line">
            <span className="core-ov-names">{failed.join(' · ')}</span>
            <span className="core-state">
              <span className="st-dot bad" />
              {t('Cannot check')}
            </span>
          </div>
        )}
        <div className="core-line">
          <span>{t('Last check')}</span>
          <span className="st-muted">{info?.checking ? t('Checking…') : c?.at ? formatTime(c.at * 1000) : '—'}</span>
        </div>
      </div>
    </Tile>
  );
}

/** Les plugins, leur état et leur version (une nouvelle qui attend : en pastille). */
function PluginsCard({ apps, checks, span }: { apps: AppInfo[] | null; checks: UpdatesInfo['checked']['apps']; span?: number }) {
  const n = (apps ?? []).filter((a) => checks[a.id]?.newer).length;
  return (
    <Tile icon={<Package size={15} />} title={t('Plugins')} span={span} right={n > 0 && <span className="st-badge">{tn(n, '{n} update', '{n} updates')}</span>}>
      {apps && apps.length > 0 ? (
        <div className="core-lines">
          {apps.map((a) => {
            const x = checks[a.id];
            const Icon = appIcon(a.icon);
            return (
              <button key={a.id} type="button" className="core-line click" onClick={() => navigate(`/reglages/applis/${a.id}`)}>
                <span>
                  <span className={`st-dot ${serviceTone(a) ?? ''}`} />
                  <span className="core-room-logo">
                    <Icon size={18} />
                  </span>
                  {plainName(a.name)}
                </span>
                <span className="core-ov-upd st-mono">
                  {x?.newer && x.latest && (
                    <span className="core-ov-up">
                      <Download size={11} /> {x.latest}
                    </span>
                  )}
                  <span className="st-muted">{a.version}</span>
                </span>
              </button>
            );
          })}
        </div>
      ) : (
        <span className="st-muted">{t('No app installed')}</span>
      )}
    </Tile>
  );
}

/** La vue d'ensemble : les mises à jour, les plugins et ce serveur, glissés par `body` parmi ses ressources (une seule page). */
export function Overview({ apps, jobs, reload, body }: { apps: AppInfo[] | null; jobs: Job[]; reload: () => Promise<void>; body: (cards: ReactElement[]) => ReactNode }) {
  const { info } = useServer();
  const updates = useUpdates();
  const all = useUpdateAll(apps ?? [], jobs, reload, updates);
  const [restarting, setRestarting] = useState(false);
  const restart = async () => {
    const ok = await confirmDialog({
      title: t('Restart the Core?'),
      message: t('The cockpit, the settings and the apps started by the Core stop for a few seconds.'),
      confirm: t('Restart'),
    });
    if (!ok) return;
    setRestarting(true);
    try {
      await api('POST', '/api/server/restart');
      expectRestart('restart');
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setRestarting(false);
  };
  const hero = (
    <PageHero
      icon={<LayoutDashboard size={26} />}
      title={t('Overview')}
      actions={
        <>
          <button type="button" className="st-btn" disabled={restarting} onClick={() => void restart()}>
            <RotateCw size={14} /> {restarting ? t('Restarting…') : t('Restart the Core')}
          </button>
          {all.n > 0 && (
            <button type="button" className="st-btn primary" disabled={all.coreNext} onClick={() => void all.updateAll()}>
              <Download size={14} /> {t('Update all')} <span className="core-hero-n">{all.n}</span>
            </button>
          )}
        </>
      }
    />
  );
  if (!info) return hero;
  const kv = (k: ReactNode, v: ReactNode, mono = false) => (
    <div className="core-line">
      <span>{k}</span>
      <span className={`st-muted${mono ? ' st-mono' : ''}`}>{v}</span>
    </div>
  );
  return (
    <>
      {hero}
      {body([
        <UpdatesCard key="upd" apps={apps ?? []} reload={reload} updates={updates} all={all} />,
        <PluginsCard key="plugins" apps={apps} checks={updates.info?.checked.apps ?? {}} />,
        <Tile key="server" icon={<ServerIcon size={15} />} title={t('This server')}>
          <div className="core-lines">
            {kv(t('Machine'), info.hostname, true)}
            {kv(t('DNS name'), info.dnsName, true)}
            {kv('HTTP', info.http ?? '—', true)}
            {kv('HTTPS', httpsLine(info.https))}
            {kv(t('Time zone'), info.timezone)}
            {kv('Core', info.version, true)}
            {kv(t('Running for'), formatDuration(info.uptimeSecs))}
          </div>
        </Tile>,
      ])}
    </>
  );
}

interface Dns {
  name: string;
  base: string[];
  baseHere: boolean;
  wildcard: string[];
  wildcardHere: boolean;
  local: string[];
}

function DnsLine({ name, ips, here }: { name: string; ips: string[]; here: boolean }) {
  return (
    <Row label={<span className="st-mono">{name}</span>}>
      {ips.length ? (
        <>
          <span className="st-mono">{ips.join(', ')}</span>
          {here ? <State tone="ok">{t('This server')}</State> : <State tone="warn">{t('Another machine')}</State>}
        </>
      ) : (
        <State tone="bad">{t('Not resolved')}</State>
      )}
    </Row>
  );
}

/** Le nom DNS et ses sous-domaines mènent-ils ici ? Sinon, quoi créer dans le DNS. */
function DnsCheck({ dnsName, span }: { dnsName: string; span?: number }) {
  const [dns, setDns] = useState<Dns | null>(null);
  const [busy, setBusy] = useState(false);
  const check = useCallback(async () => {
    setBusy(true);
    try {
      setDns(await api<Dns>('GET', '/api/server/dns'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  }, []);
  useEffect(() => {
    void check();
  }, [check, dnsName]);
  const ip = dns?.local.find((a) => !a.includes(':')) ?? dns?.local[0] ?? '…';
  const ok = dns && dns.baseHere && dns.wildcardHere;
  return (
    <Tile
      icon={<Globe size={15} />}
      title={t('Name resolution')}
      span={span}
      right={
        <button type="button" className="st-btn small ghost core-sys-hb" title={t('Check again')} disabled={busy} onClick={() => void check()}>
          <RefreshCw size={14} className={busy ? 'st-spin' : undefined} />
        </button>
      }
    >
      {dns && (
        <div className="core-sys-rows">
          <DnsLine name={dns.name} ips={dns.base} here={dns.baseHere} />
          <DnsLine name={`*.${dns.name}`} ips={dns.wildcard} here={dns.wildcardHere} />
        </div>
      )}
      {dns && !ok && (
        <p className="st-muted core-note">
          {t('Ask for these two records in the company DNS, towards this server ({ip}):', { ip })}{' '}
          <span className="st-mono">{dns.name}</span> · <span className="st-mono">*.{dns.name}</span>
        </p>
      )}
    </Tile>
  );
}

/** Le nom du serveur, son nom DNS (les adresses), son fuseau horaire ; les adresses qui en découlent. */
export function Addresses() {
  const { info, setInfo } = useServer();
  const [form, setForm] = useState<{ name: string; dnsName: string; timezone: string } | null>(null);
  const [saving, setSaving] = useState(false);
  // Les icônes des plugins (leurs adresses).
  const [icons, setIcons] = useState<Record<string, string>>({});
  useEffect(() => {
    api<{ apps: AppInfo[] }>('GET', '/api/apps')
      .then((r) => setIcons(Object.fromEntries(r.apps.map((a) => [a.id, a.icon]))))
      .catch(() => {});
  }, []);
  const zones = useMemo(() => {
    try {
      return (Intl as unknown as { supportedValuesOf(k: string): string[] }).supportedValuesOf('timeZone');
    } catch {
      return ['Europe/Paris', 'UTC'];
    }
  }, []);
  useEffect(() => {
    if (info && !form) setForm({ name: info.name, dnsName: info.dnsName, timezone: info.timezone });
  }, [info, form]);
  if (!info || !form) return <PageHero icon={<Globe size={26} />} title={t('Server')} />;
  const saved = { name: info.name, dnsName: info.dnsName, timezone: info.timezone };
  const dirty = JSON.stringify(form) !== JSON.stringify(saved);
  const save = async () => {
    if (form.dnsName.trim().toLowerCase() !== info.dnsName) {
      const ok = await confirmDialog({
        title: t('Change the DNS name?'),
        message: t('The addresses of the cockpit and of every app change. Bookmarks and the DNS records must follow.'),
        confirm: t('Change'),
      });
      if (!ok) return;
    }
    setSaving(true);
    try {
      const next = await api<ServerInfo>('PUT', '/api/server', form);
      setInfo(next);
      setForm({ name: next.name, dnsName: next.dnsName, timezone: next.timezone });
      setTimezone(next.timezone);
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  const set = (k: keyof typeof form, v: string) => setForm({ ...form, [k]: v });
  const cockpit = info.addresses.find((a) => !a.app && a.label === 'Cockpit')?.url;
  const copy = (url: string) => void navigator.clipboard?.writeText(url).then(() => toast(t('Copied')));
  return (
    <>
      <PageHero
        icon={<Globe size={26} />}
        title={t('Server')}
        actions={
          cockpit && (
            <a className="st-btn primary" href={cockpit} target="_blank" rel="noreferrer noopener">
              <ExternalLink size={14} /> {t('Open the cockpit')}
            </a>
          )
        }
      />
      <Bento>
        <Tile icon={<ServerIcon size={15} />} title={t('Server')} span={2}>
          <div className="core-sys-form">
            <Field label={t('Name')}>
              <input value={form.name} onChange={(e) => set('name', e.target.value)} />
            </Field>
            <Field label={t('DNS name')}>
              <input className="st-mono" value={form.dnsName} spellCheck={false} autoCapitalize="none" onChange={(e) => set('dnsName', e.target.value)} />
            </Field>
            <Field label={t('Time zone')}>
              <input value={form.timezone} list="core-zones" spellCheck={false} onChange={(e) => set('timezone', e.target.value)} />
              <datalist id="core-zones">
                {zones.map((z) => (
                  <option key={z} value={z} />
                ))}
              </datalist>
            </Field>
          </div>
        </Tile>
        <DnsCheck dnsName={info.dnsName} span={2} />
        <Tile icon={<Link size={15} />} title={t('Addresses')} span={4}>
          <div className="core-sys-scroll">
            <table className="core-sys-table">
              <thead>
                <tr>
                  <th style={{ width: 260 }}>{t('Page')}</th>
                  <th>{t('Address')}</th>
                  <th className="fit" />
                </tr>
              </thead>
              <tbody>
                {info.addresses.map((a) => {
                  const Icon = a.app ? appIcon(icons[a.app] ?? '') : a.label === 'Cockpit' ? Monitor : SlidersHorizontal;
                  return (
                    <tr key={a.url}>
                      <td>
                        <span className="core-sys-name">
                          <Icon size={16} />
                          {a.app ? plainName(a.label) : t(a.label)}
                        </span>
                      </td>
                      <td>
                        <a className="core-sys-url" href={a.url} target="_blank" rel="noreferrer noopener">
                          {a.url}
                        </a>
                      </td>
                      <td className="r">
                        <span className="core-sys-acts">
                          <button type="button" className="st-btn small ghost" title={t('Copy')} onClick={() => copy(a.url)}>
                            <Copy size={14} />
                          </button>
                          <a className="st-btn small ghost" href={a.url} target="_blank" rel="noreferrer noopener" title={t('Open')}>
                            <ExternalLink size={14} />
                          </a>
                        </span>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </Tile>
      </Bento>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setForm(saved)} />
    </>
  );
}

/** Le certificat servi : ses noms, son émetteur, sa fin. */
function CertCard({ cert, title, span }: { cert: CertInfo; title: string; span?: number }) {
  const days = Math.floor((cert.notAfter * 1000 - Date.now()) / 86400000);
  return (
    <Tile
      icon={<ShieldCheck size={15} />}
      title={title}
      span={span}
      right={days < 0 ? <State tone="bad">{t('Expired')}</State> : days < 30 ? <State tone="warn">{t('Expires soon')}</State> : <State tone="ok">{t('Valid')}</State>}
    >
      <div className="core-sys-rows">
        <Row label={t('Covered names')} title={cert.names.join(', ')}>
          <span className="st-mono">{cert.names.join(', ')}</span>
        </Row>
        <Row label={t('Expires on')}>
          {formatDate(cert.notAfter * 1000)} · {tn(days, 'in {n} day', 'in {n} days')}
        </Row>
        <Row label={t('Issued by')} title={cert.issuer}>
          {cert.issuer}
        </Row>
      </div>
      {cert.missing.length > 0 && (
        <p className="core-warn">
          <TriangleAlert size={14} /> {t('Does not cover {names}: change the certificate or the DNS name.', { names: cert.missing.join(', ') })}
        </p>
      )}
    </Tile>
  );
}

/** Importer le certificat de l'entreprise : sa chaîne et sa clé privée, en PEM. */
function ImportCard({ onDone, span }: { onDone: (h: HttpsInfo) => void; span?: number }) {
  const [cert, setCert] = useState<File | null>(null);
  const [key, setKey] = useState<File | null>(null);
  const [busy, setBusy] = useState(false);
  const send = async () => {
    if (!cert || !key) return;
    setBusy(true);
    try {
      const h = await api<HttpsInfo>('POST', '/api/https/import', { cert: await cert.text(), key: await key.text() });
      toast(t('Certificate imported'));
      setCert(null);
      setKey(null);
      onDone(h);
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  const pick = (label: string, file: File | null, set: (f: File | null) => void) => (
    <Field label={label} group>
      <label className="core-file">
        <input type="file" accept=".pem,.crt,.cer,.key" hidden onChange={(e) => set(e.target.files?.[0] ?? null)} />
        <span className="st-btn">
          <FileKey size={14} /> {t('Choose a file')}
        </span>
        <span className="st-muted st-mono">{file ? file.name : t('No file')}</span>
      </label>
    </Field>
  );
  return (
    <Tile
      icon={<FileKey size={15} />}
      title={t('Import the company certificate')}
      span={span}
      right={
        <button type="button" className="st-btn small primary core-sys-hb" disabled={!cert || !key || busy} onClick={() => void send()}>
          {t('Import')}
        </button>
      }
    >
      <div className="core-sys-form">
        {pick(t('Certificate and chain'), cert, setCert)}
        {pick(t('Private key'), key, setKey)}
      </div>
    </Tile>
  );
}

const MODES: { value: Mode; label: string }[] = [
  { value: 'off', label: 'None' },
  { value: 'strata', label: 'Made by Strata' },
  { value: 'company', label: 'Company' },
  { value: 'proxy', label: 'Relay' },
];

/** Le HTTPS : son origine, son port, le certificat servi, l'autorité à installer, l'import. */
export function Https() {
  const [h, setH] = useState<HttpsInfo | null>(null);
  const [mode, setMode] = useState<Mode>('off');
  const [port, setPort] = useState('443');
  const [saving, setSaving] = useState(false);
  const take = (x: HttpsInfo) => {
    setH(x);
    setMode(x.mode);
    setPort(String(x.port));
  };
  useEffect(() => {
    api<HttpsInfo>('GET', '/api/https')
      .then(take)
      .catch((e) => toast(friendly(e), 'error'));
  }, []);
  if (!h) return <PageHero icon={<Globe size={26} />} title={t('Server')} />;
  const dirty = mode !== h.mode || Number(port) !== h.port;
  const served = mode === 'strata' || mode === 'company';
  const save = async () => {
    if (served && h.mode !== mode && location.protocol === 'http:') {
      const ok = await confirmDialog({
        title: t('Switch to HTTPS?'),
        message:
          mode === 'strata'
            ? t('The cockpit and the apps move to HTTPS. Install the authority of this server on this computer first (button below), or the browser will warn.')
            : t('The cockpit and the apps move to HTTPS, with the company certificate.'),
        confirm: t('Switch to HTTPS'),
      });
      if (!ok) return;
    }
    setSaving(true);
    try {
      const next = await api<HttpsInfo>('PUT', '/api/https', { mode, port: Number(port) });
      take(next);
      toast(t('Settings saved'));
      // Le HTTP renvoie maintenant vers le HTTPS : la page y va aussi.
      const p = next.listening.port;
      if (p && location.protocol === 'http:' && !['localhost', '127.0.0.1'].includes(location.hostname)) {
        location.href = `https://${location.hostname}${p === 443 ? '' : `:${p}`}${location.pathname}`;
      } else if (!p && location.protocol === 'https:' && next.mode !== 'proxy' && next.http) {
        // L'écoute HTTPS s'est arrêtée : retour en HTTP.
        location.href = `http://${location.hostname}${next.http === 80 ? '' : `:${next.http}`}${location.pathname}`;
      }
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  return (
    <>
      <PageHero
        icon={<Globe size={26} />}
        title={t('Server')}
        actions={
          h.ca && (
            <a className="st-btn primary" href="/api/https/ca.crt" download>
              <Download size={14} /> {t('Download the authority')}
            </a>
          )
        }
      />
      <Bento>
        <Tile icon={<Lock size={15} />} title={t('Origin')} span={2}>
          <Segmented<Mode> className="core-sys-seg" value={mode} onChange={setMode} options={MODES.map((m) => ({ value: m.value, label: t(m.label) }))} />
          {served && (
            <div className="core-sys-form">
              <Field label={t('HTTPS port')}>
                <input className="st-mono" value={port} inputMode="numeric" onChange={(e) => setPort(e.target.value.replace(/\D/g, ''))} />
              </Field>
              <Field label={t('State')} group>
                {dirty ? (
                  <State>{t('Applied when saved')}</State>
                ) : h.listening.port ? (
                  <State tone="ok">{t('Listening on port {port}', { port: h.listening.port })}</State>
                ) : h.listening.error ? (
                  <State tone="bad">{friendly(h.listening.error)}</State>
                ) : (
                  <State>{t('Not listening')}</State>
                )}
              </Field>
            </div>
          )}
        </Tile>
        {h.cert && <CertCard cert={h.cert} title={h.cert.origin === 'strata' ? t('Certificate made by Strata') : t('Company certificate')} span={2} />}
        {mode === 'company' && h.company && h.cert?.origin !== 'company' && <CertCard cert={h.company} title={t('Company certificate')} span={2} />}
        {mode === 'company' && <ImportCard onDone={take} span={2} />}
      </Bento>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => take(h)} />
    </>
  );
}
