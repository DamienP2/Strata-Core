// Ce serveur › Stockage : les volumes de données du serveur et ce qui prend leur place (le Core,
// chaque appli), le disque physique dessous et la place qu'il garde sans s'en servir (un clic la
// donne au volume : LVM, ou la dernière partition et son système de fichiers) ; les espaces donnés
// aux applis ; les serveurs de stockage où le Core et les applis copient des fichiers.
import { useState } from 'react';
import { ChevronRight, Copy, FolderLock, HardDrive, Maximize2, Pencil, Plug, Plus, Server, Trash2 } from 'lucide-react';
import { Badge, Card, Empty, Kpi, PageHead, confirmDialog, formatBytes, t, tn, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { usePoll } from '../poll';
import { appIcon, plainName } from '../icons';
import { navigate } from '../router';
import { KIND_TAG, StorageModal, TestLine, blank, runTest, useStorage, type StorageTarget, type Test } from './Storage';

interface Physical {
  disk: string;
  size: number;
  lv?: string | null;
  partition?: string | null;
  lvmFree: number;
  unpartitioned: number;
  growable: number;
}

interface DiskUser {
  id: string;
  name: string;
  bytes: number;
}

/** Un dossier donné à une appli (Réglages › une appli › Stockage). */
interface AppSpace {
  app: string;
  appName: string;
  icon: string;
  space: string;
  name: string;
  dir: string;
  mount: string;
  bytes: number | null;
  limit: number;
}

interface Disk {
  mount: string;
  device: string;
  fs: string;
  total: number;
  free: number;
  data: boolean;
  users: DiskUser[];
  physical?: Physical | null;
}

/** Les couleurs des parts (le Core, puis chaque appli). */
const TONES = ['var(--accent)', 'var(--t-green)', 'var(--t-orange)', 'var(--t-pink)', 'var(--t-violet)', 'var(--t-blue)', 'var(--t-yellow)'];

const pct = (v: number, of: number) => (of > 0 ? Math.max(0, Math.min(100, (v / of) * 100)) : 0);
const pctText = (v: number, of: number) => `${pct(v, of).toLocaleString(undefined, { maximumFractionDigits: pct(v, of) < 1 && v > 0 ? 1 : 0 })} %`;
/** Plein à 90 % : à surveiller ; à 97 % : critique. */
const fullness = (used: number, total: number) => (total <= 0 ? undefined : used / total >= 0.97 ? 'bad' : used / total >= 0.9 ? 'warn' : 'ok');

export function StoragePage() {
  const data = usePoll<{ disks: Disk[]; spaces: AppSpace[]; canExtend: boolean }>('/api/disks', 5000);
  const [servers, reload] = useStorage();
  const [edit, setEdit] = useState<StorageTarget | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const extend = async (d: Disk) => {
    const p = d.physical;
    if (!p) return;
    const ok = await confirmDialog({
      title: t('Give {size} to {mount}?', { size: formatBytes(p.growable), mount: d.mount }),
      message: t('The free space of the disk {disk} goes to this volume ({how}). The volume only grows: nothing is deleted, and the apps keep running.', {
        disk: p.disk,
        how: p.lv ? 'LVM' : t('its partition and its file system'),
      }),
      confirm: t('Extend'),
    });
    if (!ok) return;
    setBusy(d.mount);
    try {
      const r = await api<{ total: number }>('POST', '/api/disks/extend', { mount: d.mount });
      toast(t('{mount}: {size} now', { mount: d.mount, size: formatBytes(r.total) }));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(null);
    }
  };
  const head = (
    <PageHead title={t('Storage')} sub={t('The disks of this server, the spaces given to the apps and the servers where files are copied.')}>
      <button type="button" className="st-btn" onClick={() => setEdit(blank())}>
        <Plus size={14} /> {t('Storage server')}
      </button>
    </PageHead>
  );
  if (!data) return head;
  // Les tuiles : les volumes de données de Strata (tous s'il n'y en a pas de marqué).
  const vols = data.disks.some((d) => d.data) ? data.disks.filter((d) => d.data) : data.disks;
  const total = vols.reduce((n, d) => n + d.total, 0);
  const free = vols.reduce((n, d) => n + d.free, 0);
  const used = total - free;
  const spaces = data.spaces ?? [];
  const spaceBytes = spaces.reduce((n, x) => n + (x.bytes ?? 0), 0);
  const given = spaces.reduce((n, x) => n + x.limit, 0);
  const usedBy = (servers ?? []).filter((x) => (x.usedBy?.length ?? 0) > 0).length;
  return (
    <>
      {head}
      <div className="core-sto">
        <div className="core-sto-kpis">
          <Kpi label={t('Used')} value={formatBytes(used)} unit={pctText(used, total)} tone={fullness(used, total) === 'ok' ? undefined : fullness(used, total)} detail={vols.length === 1 ? t('of {total} · volume {mount}', { total: formatBytes(total), mount: vols[0].mount }) : t('of {total}', { total: formatBytes(total) })} />
          <Kpi label={t('Free')} value={formatBytes(free)} detail={pctText(free, total)} />
          <Kpi label={t('Apps')} value={formatBytes(spaceBytes)} detail={spaces.length ? `${tn(spaces.length, '{n} space', '{n} spaces')}${given ? ` · ${t('{size} given', { size: formatBytes(given) })}` : ''}` : t('no space given')} />
          <Kpi label={t('Storage servers')} value={servers?.length ?? '—'} detail={servers ? (servers.length ? tn(usedBy, '{n} in use', '{n} are in use') : t('none yet')) : undefined} />
        </div>

        {data.disks.length === 0 && <Empty icon={HardDrive} text={t('No data volume found')} />}
        {data.disks.map((d) => {
          const dUsed = d.total - d.free;
          const known = d.users.reduce((n, u) => n + u.bytes, 0);
          const others = Math.max(0, dUsed - known);
          const p = d.physical;
          const tone = fullness(dUsed, d.total);
          return (
            <Card
              key={d.mount}
              icon={<HardDrive size={16} />}
              title={
                <>
                  <span className="st-mono">{d.mount}</span>
                  {d.data && <Badge tone="accent">{t('Strata data')}</Badge>}
                  {tone !== 'ok' && <Badge tone={tone}>{t('{pct} full', { pct: pctText(dUsed, d.total) })}</Badge>}
                </>
              }
              actions={<span className="st-muted st-mono">{[d.device, d.fs].join(' · ')}</span>}
            >
              <div className="core-sto-vol">
                <div>
                  <div className="core-sto-bar" role="img" aria-label={t('{used} used of {total}', { used: formatBytes(dUsed), total: formatBytes(d.total) })}>
                    {d.users.map((u, i) => (
                      <i key={u.id} style={{ width: `${pct(u.bytes, d.total)}%`, background: TONES[i % TONES.length] }} title={`${u.name} · ${formatBytes(u.bytes)}`} />
                    ))}
                    <i className="others" style={{ width: `${pct(others, d.total)}%` }} title={`${t('Other files')} · ${formatBytes(others)}`} />
                  </div>
                  <div className="core-sto-scale">
                    {[0, 0.25, 0.5, 0.75, 1].map((f) => (
                      <span key={f}>{f === 0 ? '0' : formatBytes(d.total * f)}</span>
                    ))}
                  </div>
                  {p && (
                    <div className="core-sto-phys">
                      <HardDrive size={14} />
                      <span>
                        {t('Disk {disk}', { disk: p.disk })} · {formatBytes(p.size)}
                        {p.lv && <span className="st-muted"> · LVM {p.lv.replace('/dev/mapper/', '')}</span>}
                      </span>
                      {p.growable >= 1 << 30 ? (
                        <>
                          <Badge tone="warn">{t('{size} not used', { size: formatBytes(p.growable) })}</Badge>
                          <span className="st-spacer" />
                          {data.canExtend ? (
                            <button type="button" className="st-btn small" disabled={busy !== null} onClick={() => void extend(d)}>
                              <Maximize2 size={13} /> {busy === d.mount ? t('Extending…') : t('Give it to this volume')}
                            </button>
                          ) : (
                            <span className="st-muted">{t('Run the installer again to extend the volumes from here.')}</span>
                          )}
                        </>
                      ) : (
                        <span className="st-muted">· {t('The whole disk is used.')}</span>
                      )}
                    </div>
                  )}
                </div>
                <div className="core-sto-legend">
                  {d.users.map((u, i) => (
                    <Legend key={u.id} color={TONES[i % TONES.length]} name={u.name} bytes={u.bytes} total={d.total} />
                  ))}
                  <Legend color="others" name={t('Other files')} bytes={others} total={d.total} />
                  <span className="sep" />
                  <Legend color="free" name={t('Free')} bytes={d.free} total={d.total} />
                </div>
              </div>
            </Card>
          );
        })}

        <Card icon={<FolderLock size={16} />} title={t('Spaces of the apps')} actions={<span className="st-muted">{t('An app writes only in the folders the Core gave it.')}</span>}>
          {spaces.length === 0 ? (
            <Empty icon={FolderLock} text={t('No app has a space on this server yet.')} />
          ) : (
            <table className="st-table core-sto-spaces">
              <thead>
                <tr>
                  <th>{t('App · space')}</th>
                  <th>{t('Occupation')}</th>
                  <th>{t('Folder')}</th>
                  <th className="r" />
                </tr>
              </thead>
              <tbody>
                {spaces.map((x) => {
                  const Icon = appIcon(x.icon);
                  const bytes = x.bytes ?? 0;
                  const go = () => navigate(`/reglages/applis/${x.app}/stockage`);
                  return (
                    <tr key={`${x.app}/${x.space}`} className="click" onClick={go}>
                      <td>
                        <div className="core-sto-app">
                          <span className="core-app-icon">
                            <Icon size={14} />
                          </span>
                          <span>
                            <b>{x.name}</b>
                            <small>{plainName(x.appName)}</small>
                          </span>
                        </div>
                      </td>
                      <td>
                        <div className="core-sto-quota">
                          <span className="core-space-bar">
                            <i className={x.limit > 0 ? (fullness(bytes, x.limit) ?? '') : ''} style={{ width: `${x.limit > 0 ? pct(bytes, x.limit) : 0}%` }} />
                          </span>
                          <span>
                            <b>{x.bytes === null ? '…' : formatBytes(bytes)}</b>
                            {x.limit > 0 && ` / ${formatBytes(x.limit)}`}
                          </span>
                        </div>
                      </td>
                      <td>
                        <div className="core-sto-dir">
                          <span className="st-mono" title={x.dir}>
                            {x.dir}
                          </span>
                          <button
                            type="button"
                            className="st-btn small ghost"
                            data-tip={t('Copy')}
                            onClick={(e) => {
                              e.stopPropagation();
                              void navigator.clipboard?.writeText(x.dir).then(() => toast(t('Copied')));
                            }}
                          >
                            <Copy size={13} />
                          </button>
                        </div>
                      </td>
                      <td className="r">
                        <ChevronRight size={14} />
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </Card>

        <Card icon={<Server size={16} />} title={t('Storage servers')} actions={<span className="st-muted">{t('Where the Core and the apps copy files')}</span>}>
          <div className="core-sto-servers">
            {(servers ?? []).map((x) => (
              <ServerCard key={x.id} x={x} onEdit={() => setEdit(x)} reload={reload} />
            ))}
            <button type="button" className="core-sto-add" onClick={() => setEdit(blank())}>
              <Plus size={18} />
              <span>{t('Add a storage server')}</span>
              <small>{t('NAS (SMB), SFTP, FTP, WebDAV or folder')}</small>
            </button>
          </div>
        </Card>
      </div>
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

function Legend({ color, name, bytes, total }: { color: string; name: string; bytes: number; total: number }) {
  return (
    <>
      <i className={color === 'others' || color === 'free' ? color : undefined} style={color === 'others' || color === 'free' ? undefined : { background: color }} />
      <span>{name}</span>
      <b>{formatBytes(bytes)}</b>
      <span className="p">{pctText(bytes, total)}</span>
    </>
  );
}

function ServerCard({ x, onEdit, reload }: { x: StorageTarget; onEdit: () => void; reload: () => Promise<void> }) {
  const [test, setTest] = useState<Test>({ busy: false });
  const remove = async () => {
    if (!(await confirmDialog({ title: t('Delete the storage server “{name}”?', { name: x.name }), message: t('The files already there stay.'), confirm: t('Delete'), danger: true }))) return;
    try {
      await api('DELETE', `/api/storage/${x.id}`);
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <div className="core-sto-server">
      <div className="top">
        <span className="ico">
          <Server size={16} />
        </span>
        <div className="id">
          <b>{x.name}</b>
          <span className="st-mono">
            {x.address} · {t(KIND_TAG[x.kind])}
          </span>
        </div>
        <button type="button" className="st-btn small ghost" data-tip={t('Edit')} onClick={onEdit}>
          <Pencil size={13} />
        </button>
        <button type="button" className="st-btn small ghost" data-tip={t('Delete')} onClick={() => void remove()}>
          <Trash2 size={13} />
        </button>
      </div>
      <div className="tags">
        {(x.usedBy?.length ?? 0) > 0 ? x.usedBy!.map((u) => <span key={u.id}>{u.id === 'backups' ? t('Backups of the Core') : u.what ? `${u.name} › ${u.what}` : u.name}</span>) : <span className="none">{t('Nobody uses it')}</span>}
      </div>
      <div className="foot">
        <TestLine test={test} />
        <span className="st-spacer" />
        <button type="button" className="st-btn small" disabled={test.busy} onClick={() => void runTest(x, setTest)} data-tip={t('Writes a small file there, then removes it')}>
          <Plug size={12} /> {t('Test')}
        </button>
      </div>
    </div>
  );
}
