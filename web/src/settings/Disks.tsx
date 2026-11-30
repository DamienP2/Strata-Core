// Ce serveur › Disques : les volumes de données du serveur, ce qui prend leur place (le Core,
// chaque appli), le disque physique dessous et la place qu'il garde sans s'en servir, qu'un clic
// donne au volume (LVM, ou la dernière partition et son système de fichiers).
import { useState } from 'react';
import { ChevronRight, FolderLock, HardDrive, Maximize2 } from 'lucide-react';
import { Badge, Card, Empty, PageHead, confirmDialog, formatBytes, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { usePoll } from '../poll';
import { appIcon } from '../icons';
import { navigate } from '../router';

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

export function DisksPage() {
  const data = usePoll<{ disks: Disk[]; spaces: AppSpace[]; canExtend: boolean }>('/api/disks', 5000);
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
  if (!data) return <PageHead title={t('Disks')} />;
  return (
    <>
      <PageHead title={t('Disks')} sub={t('The data volumes of this server and what takes their space. The Core makes the folders of the apps and gives them a limit.')} />
      {data.disks.length === 0 && <Empty icon={HardDrive} text={t('No data volume found')} />}
      <div className="core-disks">
        {data.disks.map((d) => {
          const used = d.total - d.free;
          const known = d.users.reduce((n, u) => n + u.bytes, 0);
          const others = Math.max(0, used - known);
          const p = d.physical;
          return (
            <Card
              key={d.mount}
              icon={<HardDrive size={16} />}
              title={
                <>
                  <span className="st-mono">{d.mount}</span>
                  {d.data && <Badge tone="accent">{t('Strata data')}</Badge>}
                </>
              }
              actions={<span className="st-muted st-mono">{[d.device, d.fs].join(' · ')}</span>}
            >
              <div className="core-disk-bar" role="img" aria-label={t('{used} used of {total}', { used: formatBytes(used), total: formatBytes(d.total) })}>
                {d.users.map((u, i) => (
                  <i key={u.id} style={{ width: `${pct(u.bytes, d.total)}%`, background: TONES[i % TONES.length] }} title={`${u.name} · ${formatBytes(u.bytes)}`} />
                ))}
                <i className="others" style={{ width: `${pct(others, d.total)}%` }} title={`${t('Other files')} · ${formatBytes(others)}`} />
              </div>
              <div className="core-disk-legend">
                {d.users.map((u, i) => (
                  <span key={u.id}>
                    <i style={{ background: TONES[i % TONES.length] }} />
                    {u.name} <b>{formatBytes(u.bytes)}</b>
                  </span>
                ))}
                <span>
                  <i className="others" />
                  {t('Other files')} <b>{formatBytes(others)}</b>
                </span>
                <span>
                  <i className="free" />
                  {t('Free')} <b>{formatBytes(d.free)}</b>
                </span>
                <span className="st-spacer" />
                <span className="st-muted">{t('{used} used of {total}', { used: formatBytes(used), total: formatBytes(d.total) })}</span>
              </div>
              {p && (
                <div className="core-disk-phys">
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
                    <span className="st-muted">{t('The whole disk is used.')}</span>
                  )}
                </div>
              )}
            </Card>
          );
        })}
      </div>
      {(data.spaces?.length ?? 0) > 0 && (
        <Card icon={<FolderLock size={16} />} title={t('Folders of the apps')}>
          <div className="core-rows">
            {data.spaces.map((x) => {
              const Icon = appIcon(x.icon);
              const bytes = x.bytes ?? 0;
              return (
                <div key={`${x.app}/${x.space}`} className="core-row-line click core-space-row" role="link" tabIndex={0} onClick={() => navigate(`/reglages/applis/${x.app}/stockage`)}>
                  <span className="core-app-icon">
                    <Icon size={14} />
                  </span>
                  <span className="core-space-name">
                    <b>{x.appName}</b> · {x.name}
                  </span>
                  <span className="st-mono core-space-dir">{x.dir}</span>
                  <span className="core-space-bar">
                    <i style={{ width: `${x.limit > 0 ? pct(bytes, x.limit) : 0}%` }} />
                  </span>
                  <span className="core-space-num">{x.bytes === null ? '…' : x.limit > 0 ? `${formatBytes(bytes)} / ${formatBytes(x.limit)}` : formatBytes(bytes)}</span>
                  <ChevronRight size={14} />
                </div>
              );
            })}
          </div>
          <span className="st-field-hint">{t('An app writes only in the folders the Core gave it.')}</span>
        </Card>
      )}
    </>
  );
}
