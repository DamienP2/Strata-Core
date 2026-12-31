// L'onglet Stockage d'un studio : les serveurs de fichiers où il prend ses médias et où il copie ses tournages, et ce que ce
// serveur garde.
import { useState } from 'react';
import { ExternalLink, HardDrive, Server } from 'lucide-react';
import { Button, Dropdown, Switch, t, tn } from '@strata/ui';
import { navigate } from '../../router';
import { useResource } from '../../resource';
import type { ConfView } from '../AppSettings';
import { noteNames } from './data';
import type { Depot } from './model';
import { friendly } from '../../errors';
import { Answer, Top, tryIt, type Said, type Tab } from './parts';

const KIND: Record<string, string> = { smb: 'SMB', nfs: 'NFS', sftp: 'SFTP', ftp: 'FTP', webdav: 'WebDAV' };
const DAYS = [0, 7, 15, 30, 60, 90, 180, 365];
type Target = ConfView['servers'][number];

const size = (b: number) => (b >= 1e12 ? `${(b / 1e12).toFixed(1).replace('.', ',')} ${t('TB')}` : `${Math.round(b / 1e9)} ${t('GB')}`);

function Row({ x, d, tab, reads, sends }: { x: Target; d: Depot | undefined; tab: Tab; reads: boolean; sends: boolean }) {
  const { edit } = tab;
  const [said, setSaid] = useState<Said | null>(null);
  const [busy, setBusy] = useState(false);
  const now: Depot = d ?? { server: x.id, read: reads, write: false, dir: '' };
  const set = (fn: (d: Depot) => void) =>
    edit((s) => {
      if (!s.store.servers.some((y) => y.server === x.id)) s.store.servers.push({ ...now });
      s.store.servers.filter((y) => y.server === x.id).forEach(fn);
    });
  const test = async () => {
    setBusy(true);
    const r = await tryIt(tab.s.id, 'server', x.id);
    setSaid(r.ok ? { ok: true, text: t('Written in {n}', { n: r.text }) } : { ok: false, text: friendly(r.text) });
    setBusy(false);
  };
  return (
    <div className="sx-srv">
      <span className="sx-ic">
        <Server size={17} />
      </span>
      <span>
        <b>{x.name}</b>
        <small>{KIND[x.kind] ?? t('Folder')}</small>
      </span>
      <Switch checked={reads && now.read} disabled={!reads} title={reads ? t('Take media from it') : t('Not allowed in Files')} onChange={(on) => set((y) => void (y.read = on))} />
      <Switch checked={sends && now.write} disabled={!sends} title={sends ? t('Copy the recordings to it') : t('Not allowed in Files')} onChange={(on) => set((y) => void (y.write = on))} />
      <input aria-label={t('Folder')} placeholder={t('Folder')} value={now.dir} disabled={!now.write} maxLength={300} onChange={(e) => set((y) => void (y.dir = e.target.value))} />
      <span className="sx-room">
        {!!x.total && x.free !== undefined && (
          <>
            <i>
              <u style={{ width: `${100 - (x.free / x.total) * 100}%` }} />
            </i>
            <small>{t('{size} free', { size: size(x.free) })}</small>
          </>
        )}
        <Answer said={said} />
      </span>
      <Button size="sm" disabled={busy} onClick={() => void test()}>
        {busy ? t('Testing…') : t('Test')}
      </Button>
    </div>
  );
}

export function StorageTab(tab: Tab) {
  const { s, edit, app } = tab;
  const conf = useResource<ConfView>(`/api/apps/${encodeURIComponent(app)}/conf`, ['apps', 'storage'], { quiet: true });
  const { sends = [], reads: own } = conf.data?.conf ?? {};
  const reads = own ?? sends;
  const servers = conf.data?.servers ?? [];
  noteNames(servers.map((x) => [x.id, x.name] as const));
  const local = conf.data?.spaces.find((x) => x.decl.id === 'recordings');
  const list = servers.filter((x) => sends.includes(x.id) || reads.includes(x.id) || s.store.servers.some((d) => d.server === x.id));
  const days = (n: number) => (n ? tn(n, '{n} day', '{n} days') : t('keep|Always'));
  const keep = (k: 'rushes' | 'films', label: string) => (
    <label className="st-field">
      <span className="st-field-label">{label}</span>
      <Dropdown value={String(s.store[k])} options={[...new Set([...DAYS, s.store[k]])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: days(n) }))} onChange={(v) => edit((x) => void (x.store[k] = Number(v)))} />
    </label>
  );
  return (
    <>
      <section>
        <Top title={t('Servers of this studio')}>
          <Button size="sm" onClick={() => navigate(`/reglages/applis/${encodeURIComponent(app)}/fichiers`)}>
            {t('Allowed servers')}
          </Button>
          <Button size="sm" icon={<ExternalLink size={13} />} onClick={() => navigate('/reglages/serveurs-stockage')}>
            {t('Servers of the Core')}
          </Button>
        </Top>
        <div className="sx-srv head">
          <span />
          <span>{t('Server')}</span>
          <span>{t('Reading')}</span>
          <span>{t('Recording')}</span>
          <span>{t('Folder')}</span>
          <span>{t('Free space')}</span>
          <span />
        </div>
        <div className="sx-srv">
          <span className="sx-ic">
            <HardDrive size={17} />
          </span>
          <span>
            <b>{t('Strata server')}</b>
            <small>{t('Disk of the server')}</small>
          </span>
          <Switch checked disabled title={t('Always')} onChange={() => undefined} />
          <Switch checked disabled title={t('Always')} onChange={() => undefined} />
          <code>{local?.dir ?? ''}</code>
          <span className="sx-room">{local?.free != null && local?.total ? <><i><u style={{ width: `${100 - (local.free / local.total) * 100}%` }} /></i><small>{t('{size} free', { size: size(local.free) })}</small></> : null}</span>
          <span />
        </div>
        {list.map((x) => (
          <Row key={x.id} x={x} d={s.store.servers.find((d) => d.server === x.id)} tab={tab} reads={reads.includes(x.id)} sends={sends.includes(x.id)} />
        ))}
      </section>
      <div className="sx-two even">
        <section>
          <Top title={t('At the end of a shoot')} />
          <div className="sx-opt">
            <Switch checked={s.power.off.recorders === 'copy'} title={t('Copy what the HyperDecks recorded')} onChange={(on) => edit((x) => void (x.power.off.recorders = on ? 'copy' : 'stop'))} />
            <span>
              <b>{t('Bring back what the HyperDecks recorded')}</b>
              <small>{t('With the rushes and the editing project, to each recording server')}</small>
            </span>
          </div>
          <div className="sx-opt">
            <Switch checked={s.store.verify} title={t('Check each copy')} onChange={(on) => edit((x) => void (x.store.verify = on))} />
            <span>
              <b>{t('Check each copy')}</b>
              <small>{t('The size of each file, once it has arrived')}</small>
            </span>
          </div>
        </section>
        <section>
          <Top title={t('Keep on the Strata server')} />
          <div className="sd-two">
            {keep('rushes', t('The rushes'))}
            {keep('films', t('The PGM'))}
          </div>
          <p className="sd-note">{t('Nothing is erased without a whole copy on another server.')}</p>
        </section>
      </div>
    </>
  );
}
