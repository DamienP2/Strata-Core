// Réglages › Système › Stockage › Serveurs de fichiers : les serveurs où le Core range des fichiers (ses
// sauvegardes, et ce que les plugins y déposent) — un partage d'un NAS (SMB, monté par le Core si on
// le demande), un export NFS (monté par le Core), SFTP, FTP/FTPS, WebDAV, ou un dossier du serveur
// (un NAS monté là). Une liste, filtrée par type en bas ; « Nouveau » ajoute un serveur du type
// filtré (sans filtre : le type se choisit d'abord). Chaque serveur a son essai de connexion et son essai de vitesse (écriture, lecture ;
// le dernier gardé). Repris des serveurs de fichiers de Strata LiveCut.
import { useCallback, useEffect, useState } from 'react';
import { AlertTriangle, Check, ChevronDown, ChevronLeft, Folder, FolderSearch, Gauge, HardDrive, Pencil, Plug, Plus, Server, ServerCog, Trash2, X } from 'lucide-react';
import { Empty, Field, FieldGrid, Modal, Segmented, Switch, Tabs, confirmDialog, openContextMenu, formatDateTime, t, tc, tn, toast, locale } from '@strata/ui';
import { useRememberedTab } from '../remember';
import { useRevs } from '../resource';
import { ApiError, api, revOf } from '../api';
import { same } from '../edits';
import { friendly } from '../errors';
import { PageHero } from './PageHero';
import { Bento, Field as Label, Tile } from './Bento';

export type StorageKind = 'smb' | 'nfs' | 'sftp' | 'ftp' | 'webdav' | 'dir';

export interface StorageTarget {
  id: string;
  name: string;
  kind: StorageKind;
  host: string;
  port: number;
  share: string;
  path: string;
  user: string;
  password: string;
  tls: string;
  /** SMB : monté sur ce serveur par le Core (NFS : toujours). */
  mount?: boolean;
  /** NFS : 4 ou 3. */
  version?: string;
  /** Monté maintenant, ou pourquoi pas (SMB monté, NFS). */
  mounted?: boolean;
  mountError?: string | null;
  address?: string;
  /** Qui s'en sert : les sauvegardes du Core, les envois et les espaces des applis. */
  usedBy?: { id: string; name: string; what?: string | null }[];
  /** Le dernier essai de vitesse (Mo/s), et s'il en tourne un. */
  speed?: Speed | null;
  speedBusy?: boolean;
}

export interface Speed {
  write: number;
  read: number;
  bytes: number;
  at: number;
  direct: boolean;
}

const MASKED = '••••••••';
/** Ce qui se règle (le reste est son état). */
const SETTINGS = ['name', 'kind', 'host', 'port', 'share', 'path', 'user', 'password', 'tls', 'mount', 'version'] as const;

/** Les types, dans l'ordre des onglets. */
const KINDS: StorageKind[] = ['smb', 'nfs', 'sftp', 'ftp', 'webdav', 'dir'];
export const KIND_TAG: Record<StorageKind, string> = { smb: 'SMB', nfs: 'NFS', sftp: 'SFTP', ftp: 'FTP', webdav: 'WebDAV', dir: 'Folder' };

export function blank(kind: StorageKind = 'smb'): StorageTarget {
  return { id: '', name: '', kind, host: '', port: 0, share: '', path: '', user: '', password: '', tls: kind === 'webdav' ? 'tls' : 'explicit', mount: kind === 'nfs', version: '4' };
}

/** « Nouveau SMB », « Nouveau dossier ». */
const newLabel = (k: StorageKind) => (k === 'dir' ? t('New folder') : t('New {type}', { type: KIND_TAG[k] }));

function defaultPort(x: StorageTarget) {
  if (x.kind === 'smb') return 445;
  if (x.kind === 'nfs') return 2049;
  if (x.kind === 'sftp') return 22;
  if (x.kind === 'ftp') return x.tls === 'implicit' ? 990 : 21;
  if (x.kind === 'webdav') return x.tls === 'none' ? 80 : 443;
  return 0;
}

/** Les serveurs de fichiers (administrateurs). */
export function useStorage() {
  const [list, setList] = useState<StorageTarget[] | null>(null);
  const reload = useCallback(async () => {
    try {
      setList(await api<StorageTarget[]>('GET', '/api/storage'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  }, []);
  // Au chargement, et dès qu'un serveur de fichiers change ailleurs.
  const rev = useRevs('storage');
  useEffect(() => {
    void reload();
  }, [reload, rev]);
  return [list, reload] as const;
}

export type Test = { busy: boolean; ok?: boolean; text?: string; ms?: number };

export async function runTest(x: StorageTarget, setTest: (v: Test) => void) {
  setTest({ busy: true });
  try {
    const r = await api<{ ms: number }>('POST', '/api/storage/test', x);
    setTest({ busy: false, ok: true, text: t('Written then removed in {ms} ms', { ms: r.ms }), ms: r.ms });
  } catch (e) {
    setTest({ busy: false, ok: false, text: friendly(e) });
  }
}

export function TestLine({ test }: { test: Test }) {
  if (test.busy) return <span className="st-muted">{t('Testing…')}</span>;
  if (!test.text) return null;
  return (
    <span className={`core-storage-test ${test.ok ? 'ok' : 'bad'}`}>
      {test.ok ? <Check size={12} /> : <AlertTriangle size={12} />} {test.text}
    </span>
  );
}

/** La page : un onglet par type, ses serveurs, leur ajout et leur modification. */
export function StorageServersPage() {
  const [servers, reload] = useStorage();
  const [edit, setEdit] = useState<StorageTarget | null>(null);
  const [kind, setKind] = useRememberedTab<StorageKind | 'all'>('storage.kind.f', 'all', ['all', ...KINDS]);
  const shown = (servers ?? []).filter((x) => kind === 'all' || x.kind === kind);
  return (
    <>
      <PageHero
        icon={<ServerCog size={26} />}
        title={t('File servers')}
        actions={
          <button
            type="button"
            className="st-btn primary"
            onClick={(e) => (kind === 'all' ? openContextMenu(e, KINDS.map((k) => ({ label: t(KIND_TAG[k]), onClick: () => setEdit(blank(k)) }))) : setEdit(blank(kind)))}
          >
            <Plus size={14} /> {kind === 'all' ? t('New file server') : newLabel(kind)}
            {kind === 'all' && <ChevronDown size={14} />}
          </button>
        }
      />
      {servers && shown.length === 0 && (
        <div className="core-empty">
          <Empty icon={Server} text={t('No file server')} />
        </div>
      )}
      {shown.length > 0 && (
        <Bento>
          {shown.map((x) => (
            <ServerCard key={x.id} x={x} span={2} onEdit={() => setEdit(x)} reload={reload} />
          ))}
        </Bento>
      )}
      <Tabs<StorageKind | 'all'>
        pos="bottom"
        bar
        label={t('Type')}
        value={kind}
        onChange={setKind}
        items={[{ id: 'all', label: t('All'), count: servers?.length }, ...KINDS.map((k) => ({ id: k, label: t(KIND_TAG[k]), count: servers ? servers.filter((x) => x.kind === k).length : undefined }))]}
      />
      {edit && (
        <StorageModal
          target={edit}
          onClose={() => setEdit(null)}
          onSaved={() => {
            setEdit(null);
            void reload();
          }}
        />
      )}
    </>
  );
}

export function StorageModal({ target, onClose, onSaved }: { target: StorageTarget; onClose: () => void; onSaved: () => void }) {
  const [x, setX] = useState<StorageTarget>(target);
  const [busy, setBusy] = useState(false);
  const [test, setTest] = useState<Test>({ busy: false });
  const set = (p: Partial<StorageTarget>) => {
    setX((v) => ({ ...v, ...p }));
    setTest({ busy: false });
  };
  const remote = x.kind !== 'dir';
  const nfs = x.kind === 'nfs';
  const ready = !!x.name.trim() && (remote ? !!x.host.trim() && (x.kind !== 'smb' || !!x.share.trim()) && (!nfs || x.path.trim().startsWith('/')) : x.path.trim().startsWith('/'));
  const save = async () => {
    if (!ready) return;
    setBusy(true);
    try {
      // Changé ailleurs depuis l'ouverture de la fenêtre : refusé, rien n'est écrasé. Comparé à ce
      // serveur-là : la révision du domaine bouge aussi quand un montage est réessayé.
      if (x.id) {
        const now = (await api<StorageTarget[]>('GET', '/api/storage')).find((y) => y.id === x.id);
        const rev = revOf('/api/storage');
        if (now && !SETTINGS.every((k) => same(now[k], target[k]))) throw new ApiError(409, 'changed elsewhere');
        await api('PUT', `/api/storage/${x.id}`, x, { rev });
      }
      else await api('POST', '/api/storage', x);
      onSaved();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      wide={remote}
      title={x.id ? t('Edit {name}', { name: target.name }) : newLabel(x.kind)}
      icon={<HardDrive size={16} />}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button type="button" className="st-btn" disabled={test.busy || !ready} onClick={() => void runTest(x, setTest)}>
            <Plug size={13} /> {test.busy ? t('Testing…') : t('Test')}
          </button>
          <span className="core-storage-foot">
            <TestLine test={test} />
          </span>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !ready}>
            {x.id ? t('Save') : t('Create')}
          </button>
        </>
      }
    >
      <FieldGrid two={remote}>
        <Field label={t('Name')}>
          <input value={x.name} placeholder={t('Backup NAS')} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        {remote && (
          <Field label={t('Server')}>
            <input className="st-mono" value={x.host} placeholder={x.kind === 'smb' ? 'nas-regie' : 'server.example.org'} spellCheck={false} onChange={(e) => set({ host: e.target.value })} />
          </Field>
        )}
        {x.kind === 'smb' && (
          <Field label={t('Share')}>
            <input className="st-mono" value={x.share} placeholder={t('Backups')} spellCheck={false} onChange={(e) => set({ share: e.target.value })} />
          </Field>
        )}
        {remote && (
          <Field label={t('Port')}>
            <input
              className="st-mono"
              inputMode="numeric"
              value={x.port ? String(x.port) : ''}
              placeholder={String(defaultPort(x))}
              onChange={(e) => set({ port: Math.min(65535, Number(e.target.value.replace(/[^0-9]/g, '')) || 0) })}
            />
          </Field>
        )}
      </FieldGrid>
      {x.kind === 'ftp' && (
        <Field label={t('Encryption')} group>
          <Segmented value={x.tls} options={[{ value: 'explicit', label: t('Explicit FTPS') }, { value: 'implicit', label: t('Implicit FTPS') }, { value: 'none', label: t('No encryption') }]} onChange={(tls) => set({ tls, port: x.port === defaultPort(x) ? 0 : x.port })} />
        </Field>
      )}
      {x.kind === 'webdav' && (
        <Field label={t('Encryption')} group>
          <Segmented value={x.tls} options={[{ value: 'tls', label: 'HTTPS' }, { value: 'none', label: 'HTTP' }]} onChange={(tls) => set({ tls, port: x.port === defaultPort(x) ? 0 : x.port })} />
        </Field>
      )}
      {nfs && (
        <FieldGrid two>
          <Field label={tc('nfs', 'Export')}>
            <input className="st-mono" value={x.path} placeholder="/volume1/media" spellCheck={false} onChange={(e) => set({ path: e.target.value })} />
          </Field>
          <Field label={t('Version')} group>
            <Segmented value={x.version ?? '4'} options={[{ value: '4', label: 'NFS 4' }, { value: '3', label: 'NFS 3' }]} onChange={(version) => set({ version })} />
          </Field>
        </FieldGrid>
      )}
      {x.kind === 'smb' && <Switch checked={!!x.mount} onChange={(mount) => set({ mount })} label={t('Mount on this server')} />}
      {remote && !nfs && (
        <FieldGrid two>
          <Field label={t('User')}>
            <input value={x.user} autoComplete="off" spellCheck={false} onChange={(e) => set({ user: e.target.value })} />
          </Field>
          <Field label={t('Password')}>
            <input type="password" value={x.password} autoComplete="new-password" onFocus={(e) => x.password === MASKED && e.target.select()} onChange={(e) => set({ password: x.password === MASKED ? e.target.value.replaceAll('•', '') : e.target.value })} />
          </Field>
        </FieldGrid>
      )}
      {!nfs && <FolderField x={x} set={set} can={remote ? !!x.host.trim() && (x.kind !== 'smb' || !!x.share.trim()) : x.path.trim().startsWith('/')} />}
    </Modal>
  );
}

/** Un dossier tel qu'écrit : des « / », jamais doublés, ni à la fin (sauf la racine). */
function tidy(p: string, kind: StorageKind): string {
  let v = p.trim().replace(/\\/g, '/').replace(/\/{2,}/g, '/');
  if (v.length > 1) v = v.replace(/\/$/, '');
  if (kind === 'dir' && v && !v.startsWith('/')) v = `/${v}`;
  return v;
}

interface Look {
  busy: boolean;
  exists?: boolean;
  folders?: string[];
  error?: string;
}

/** Le dossier là-bas : vérifié tel qu'écrit, et choisi parmi ceux qui y sont (« Parcourir »). */
function FolderField({ x, set, can }: { x: StorageTarget; set: (p: Partial<StorageTarget>) => void; can: boolean }) {
  const [look, setLook] = useState<Look>({ busy: false });
  const [browse, setBrowse] = useState<(Look & { path: string }) | null>(null);
  const ask = (path: string) => api<{ exists: boolean; folders: string[] }>('POST', '/api/storage/browse', { target: x, path });
  const key = JSON.stringify([x.kind, x.host, x.port, x.share, x.user, x.password, x.tls, x.path]);
  useEffect(() => {
    if (!can) return setLook({ busy: false });
    let dead = false;
    setLook({ busy: true });
    const timer = window.setTimeout(() => {
      ask(x.path).then(
        (r) => !dead && setLook({ busy: false, exists: r.exists, folders: r.folders }),
        (e) => !dead && setLook({ busy: false, error: friendly(e) }),
      );
    }, 800);
    return () => {
      dead = true;
      clearTimeout(timer);
    };
  }, [key, can]); // eslint-disable-line react-hooks/exhaustive-deps
  const open = (path: string) => {
    setBrowse((b) => ({ path, busy: true, folders: b?.path === path ? b.folders : [] }));
    ask(path).then(
      (r) => setBrowse({ path, busy: false, exists: r.exists, folders: r.folders }),
      (e) => setBrowse({ path, busy: false, error: friendly(e) }),
    );
  };
  const root = x.kind === 'dir' ? '/' : '';
  const join = (a: string, n: string) => (a && a !== '/' ? `${a.replace(/\/$/, '')}/${n}` : `${a}${n}`);
  const up = (p: string) => {
    const i = p.replace(/\/$/, '').lastIndexOf('/');
    return i <= 0 ? (p.startsWith('/') ? '/' : root) : p.slice(0, i);
  };
  return (
    <Field label={x.kind === 'dir' ? t('Folder of the server') : t('Folder there')} group>
      <div className="core-storage-folder">
        <input
          className="st-mono"
          value={x.path}
          placeholder={x.kind === 'dir' ? '/mnt/nas/strata' : x.kind === 'sftp' ? '/srv/backups' : 'Strata'}
          spellCheck={false}
          onChange={(e) => set({ path: e.target.value })}
          onBlur={() => x.path !== tidy(x.path, x.kind) && set({ path: tidy(x.path, x.kind) })}
        />
        <button type="button" className="st-btn" disabled={!can} onClick={() => (browse ? setBrowse(null) : open(x.path || root))}>
          <FolderSearch size={14} /> {t('Browse')}
        </button>
      </div>
      {can && (
        <span className={`core-storage-test ${look.busy ? '' : look.error ? 'bad' : look.exists ? 'ok' : look.exists === false ? 'warn' : ''}`}>
          {look.busy ? (
            t('Checking the folder…')
          ) : look.error ? (
            <>
              <X size={12} /> {look.error}
            </>
          ) : look.exists ? (
            <>
              <Check size={12} /> {t('Folder found')} · {tn(look.folders?.length ?? 0, '{n} folder in it', '{n} folders in it')}
            </>
          ) : look.exists === false ? (
            <>
              <AlertTriangle size={12} /> {t('This folder is not there yet: it is made at the first copy.')}
            </>
          ) : null}
        </span>
      )}
      {browse && (
        <div className="core-storage-browse">
          <div className="core-storage-browse-head">
            <button type="button" className="st-btn small" disabled={browse.path === root || browse.path === '' || browse.busy} title={t('Folder above')} onClick={() => open(up(browse.path))}>
              <ChevronLeft size={14} />
            </button>
            <code>{browse.path || t('(the start folder)')}</code>
            <span className="core-grow" />
            <button
              type="button"
              className="st-btn small primary"
              disabled={browse.busy || !!browse.error}
              onClick={() => {
                set({ path: browse.path });
                setBrowse(null);
              }}
            >
              {t('Choose this folder')}
            </button>
          </div>
          <div className="core-storage-browse-list">
            {browse.busy && browse.folders?.length === 0 && <span className="st-muted">{t('Reading the folder…')}</span>}
            {browse.error && <span className="core-storage-test bad">{browse.error}</span>}
            {!browse.busy && !browse.error && browse.exists === false && <span className="core-storage-test warn">{t('This folder is not there yet: it is made at the first copy.')}</span>}
            {!browse.busy && !browse.error && browse.exists && browse.folders?.length === 0 && <span className="st-muted">{t('No folder in it.')}</span>}
            {browse.folders?.map((n) => (
              <button key={n} type="button" className="core-storage-dir" onClick={() => open(join(browse.path, n))}>
                <Folder size={14} /> {n}
              </button>
            ))}
          </div>
        </div>
      )}
    </Field>
  );
}

/** Un serveur : son adresse, qui s'en sert, son essai. */
function ServerCard({ x, onEdit, reload, span }: { x: StorageTarget; onEdit: () => void; reload: () => Promise<void>; span?: number }) {
  const [test, setTest] = useState<Test>({ busy: false });
  const [measuring, setMeasuring] = useState(false);
  const busy = measuring || !!x.speedBusy;
  const speedTest = async () => {
    setMeasuring(true);
    try {
      await api('POST', `/api/storage/${x.id}/speed`);
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setMeasuring(false);
    }
  };
  const remove = async () => {
    if (!(await confirmDialog({ title: t('Delete the file server “{name}”?', { name: x.name }), message: t('The files already there stay.'), confirm: t('Delete'), danger: true }))) return;
    try {
      await api('DELETE', `/api/storage/${x.id}`);
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <Tile
      icon={<Server size={15} />}
      title={x.name}
      span={span}
      right={
        <>
          <button type="button" className="st-icon-btn ghost core-ov-get" data-tip={t('Edit')} aria-label={t('Edit')} onClick={onEdit}>
            <Pencil size={14} />
          </button>
          <button type="button" className="st-icon-btn ghost core-ov-get" data-tip={t('Delete')} aria-label={t('Delete')} onClick={() => void remove()}>
            <Trash2 size={14} />
          </button>
        </>
      }
    >
      <Label label={t('Address')} mono>
        <span className="core-sto-addr" title={x.address}>
          {x.address}
        </span>
      </Label>
      {(x.kind === 'nfs' || (x.kind === 'smb' && x.mount)) && (
        <Label label={t('Mount')}>
          <span className="core-state" title={x.mountError ? friendly(x.mountError) : undefined}>
            <span className={`st-dot ${x.mounted ? 'ok' : 'bad'}`} />
            <span className="core-sto-res">{x.mounted ? t('Mounted') : friendly(x.mountError ?? 'not mounted')}</span>
          </span>
        </Label>
      )}
      <Label label={t('Used by')}>
        <div className="core-sto-used">
          {(x.usedBy?.length ?? 0) > 0 ? x.usedBy!.map((u) => <span key={u.id}>{u.id === 'backups' ? t('Backups of the Core') : u.what ? `${u.name} › ${u.what}` : u.name}</span>) : <span className="none">—</span>}
        </div>
      </Label>
      <Label label={t('Speed')}>
        {busy ? (
          <span className="st-muted">{t('Measuring…')}</span>
        ) : x.speed ? (
          <span className="core-sto-speed">
            <span>
              {t('Write')} <b>{mbps(x.speed.write)}</b>
            </span>
            <span>
              {t('Read')} <b>{mbps(x.speed.read)}</b>
            </span>
            <small>{formatDateTime(x.speed.at)}</small>
          </span>
        ) : (
          <span className="st-muted">—</span>
        )}
      </Label>
      <div className="core-sto-foot">
        {test.busy ? (
          <span className="st-muted">{t('Testing…')}</span>
        ) : (
          test.text && (
            <span className="core-state" title={test.text}>
              <span className={`st-dot ${test.ok ? 'ok' : 'bad'}`} />
              <span className="core-sto-res">{test.ok && test.ms !== undefined ? `${test.ms} ms` : test.text}</span>
            </span>
          )
        )}
        <span className="st-spacer" />
        <button type="button" className="st-btn small" disabled={busy} onClick={() => void speedTest()}>
          <Gauge size={13} /> {t('Speed')}
        </button>
        <button type="button" className="st-btn small" disabled={test.busy} onClick={() => void runTest(x, setTest)}>
          <Plug size={13} /> {t('Test')}
        </button>
      </div>
    </Tile>
  );
}

/** Un débit en Mo/s (base 1000, comme les disques). */
function mbps(v: number): string {
  return `${v.toLocaleString(locale(), { maximumFractionDigits: v < 10 ? 1 : 0 })} ${t('MB')}/s`;
}
