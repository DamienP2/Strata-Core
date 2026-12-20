// Réglages › Système › Serveur : le nom et les adresses, le HTTPS (la vue d'ensemble : health/Overview.tsx).
import { appIcon, plainName } from '../icons';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Download, FileKey, Globe, LoaderCircle, Lock, RefreshCw, RotateCw, Server as ServerIcon, ShieldCheck, TriangleAlert } from 'lucide-react';
import { Field, Segmented, Was, confirmDialog, formatDate, t, tn, toast, Table } from '@strata/ui';
import { PageHero } from './PageHero';
import { api, expectRestart } from '../api';
import { usePending } from '../changes/store';
import { useResource } from '../resource';
import { friendly } from '../errors';
import type { AppInfo } from './Library';
import { Copy, ExternalLink, Link, Monitor, SlidersHorizontal } from 'lucide-react';
import { Bento, Tile } from './Bento';
import { Row, State } from './Rows';

type Mode = 'off' | 'strata' | 'company' | 'proxy';

interface Listening {
  port?: number | null;
  error?: string | null;
}

export interface ServerInfo {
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

export function useServer() {
  const res = useResource<ServerInfo>('/api/server', ['server', 'apps']);
  const reload = useCallback(async () => void (await res.reload().catch((e) => toast(friendly(e), 'error'))), [res.reload]); // eslint-disable-line react-hooks/exhaustive-deps
  return { info: res.data, setInfo: res.set, reload };
}

/** L'état du HTTPS : une pastille et son texte. */
export function httpsLine(h: ServerInfo['https']) {
  const [tone, text] =
    h.mode === 'off' ? ['', t('HTTP only')] : h.mode === 'proxy' ? ['ok', t('By a relay in front of the Core')] : h.listening.port ? ['ok', t('Port {port}', { port: h.listening.port })] : ['bad', t('Not listening')];
  return (
    <span className="core-state">
      <span className={`st-dot ${tone}`} />
      {text}
    </span>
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
        <button type="button" className="st-btn small ghost core-sys-hb" data-tip={t('Check again')} aria-label={t('Check again')} disabled={busy} onClick={() => void check()}>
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
/** Redémarre le Core, après confirmation. */
function RestartCore() {
  const [busy, setBusy] = useState(false);
  const go = async () => {
    const ok = await confirmDialog({
      title: t('Restart the Core?'),
      message: t('The cockpit, the settings and the apps started by the Core stop for a few seconds.'),
      confirm: t('Restart'),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      await api('POST', '/api/server/restart');
      expectRestart('restart');
    } catch (e) {
      setBusy(false);
      toast(friendly(e), 'error');
    }
  };
  return (
    <button type="button" className="st-btn" disabled={busy} onClick={() => void go()}>
      {busy ? <LoaderCircle size={14} className="st-spin" /> : <RotateCw size={14} />} {busy ? t('Restarting…') : t('Restart the Core')}
    </button>
  );
}

export function Addresses() {
  const res = useResource<ServerInfo>('/api/server', 'server');
  const info = res.data;
  type Form = { name: string; dnsName: string; timezone: string };
  const formOf = (x: ServerInfo): Form => ({ name: x.name, dnsName: x.dnsName, timezone: x.timezone });
  const base = useMemo(() => (info ? formOf(info) : null), [info]);
  const d = usePending<Form>('server.addresses', '', base);
  const form = d.view;
  // Les icônes des plugins (leurs adresses).
  const apps = useResource<{ apps: AppInfo[] }>('/api/apps', 'apps', { quiet: true });
  const icons = useMemo(() => Object.fromEntries((apps.data?.apps ?? []).map((a) => [a.id, a.icon])), [apps.data]);
  const zones = useMemo(() => {
    try {
      return (Intl as unknown as { supportedValuesOf(k: string): string[] }).supportedValuesOf('timeZone');
    } catch {
      return ['Europe/Paris', 'UTC'];
    }
  }, []);
  if (!info || !form) return <PageHero icon={<Globe size={26} />} title={t('Server')} />;
  const set = (k: keyof Form, v: string) => d.set({ [k]: v });
  const mark = (k: string) => d.mark(k).changed;
  const cockpit = info.addresses.find((a) => !a.app && a.label === 'Cockpit')?.url;
  const copy = (url: string) => void navigator.clipboard?.writeText(url).then(() => toast(t('Copied')));
  return (
    <>
      <PageHero
        icon={<Globe size={26} />}
        title={t('Server')}
        actions={
          <>
            <RestartCore />
            {cockpit && (
              <a className="st-btn primary" href={cockpit} target="_blank" rel="noreferrer noopener">
                <ExternalLink size={14} /> {t('Open the cockpit')}
              </a>
            )}
          </>
        }
      />
      <Bento>
        <Tile icon={<ServerIcon size={15} />} title={t('Server')} span={2}>
          <div className="core-sys-form">
            <Field label={t('Name')} changed={mark('name')}>
              <input value={form.name} onChange={(e) => set('name', e.target.value)} />
            </Field>
            <Field label={t('DNS name')} changed={mark('dnsName')}>
              <input className="st-mono" value={form.dnsName} spellCheck={false} autoCapitalize="none" onChange={(e) => set('dnsName', e.target.value)} />
            </Field>
            <Field label={t('Time zone')} changed={mark('timezone')}>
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
            <Table className="core-sys-table">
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
                          <button type="button" className="st-btn small ghost" data-tip={t('Copy')} aria-label={t('Copy')} onClick={() => copy(a.url)}>
                            <Copy size={14} />
                          </button>
                          <a className="st-btn small ghost" href={a.url} target="_blank" rel="noreferrer noopener" data-tip={t('Open')} aria-label={t('Open')}>
                            <ExternalLink size={14} />
                          </a>
                        </span>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </Table>
          </div>
        </Tile>
      </Bento>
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
  const res = useResource<HttpsInfo>('/api/https', 'server');
  const h = res.data;
  type Form = { mode: Mode; port: string };
  const base = useMemo(() => (h ? { mode: h.mode, port: String(h.port) } : null), [h]);
  const d = usePending<Form>('server.https', '', base);
  if (!h || !d.view) return <PageHero icon={<Globe size={26} />} title={t('Server')} />;
  const { mode, port } = d.view;
  const setMode = (m: Mode) => d.set({ mode: m });
  const setPort = (p: string) => d.set({ port: p });
  const take = (x: HttpsInfo) => res.set(x);
  const dirty = d.dirty;
  const served = mode === 'strata' || mode === 'company';
  const modeMark = d.mark('mode', (v) => t(MODES.find((m) => m.value === v)?.label ?? String(v)));
  return (
    <>
      <PageHero
        icon={<Globe size={26} />}
        title={t('Server')}
        actions={
          <>
            <RestartCore />
            {h.ca && (
              <a className="st-btn primary" href="/api/https/ca.crt" download>
                <Download size={14} /> {t('Download the authority')}
              </a>
            )}
          </>
        }
      />
      <Bento>
        <Tile icon={<Lock size={15} />} title={t('Origin')} span={2}>
          <Segmented<Mode> className={`core-sys-seg ${d.changed('mode') ? 'core-dirty' : ''}`} value={mode} onChange={setMode} options={MODES.map((m) => ({ value: m.value, label: t(m.label) }))} />
          {modeMark.changed && <Was {...modeMark.changed} />}
          {served && (
            <div className="core-sys-form">
              <Field label={t('HTTPS port')} changed={d.mark('port').changed}>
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
    </>
  );
}
