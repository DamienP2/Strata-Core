// Système › Stockage : les volumes de données du serveur et ce qui prend leur place (le Core,
// chaque appli), le disque physique dessous et la place qu'il garde sans s'en servir (un clic la
// donne au volume : LVM, ou la dernière partition et son système de fichiers) ; les espaces donnés
// aux applis. Les serveurs de stockage ont leur page (Production › Serveurs de stockage).
import { useState, type ReactNode } from 'react';
import { ChevronRight, Copy, Database, FolderLock, HardDrive, Maximize2 } from 'lucide-react';
import { Empty, confirmDialog, formatBytes, t, tc, tn, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { usePoll } from '../poll';
import { appIcon, plainName } from '../icons';
import { navigate } from '../router';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';
import { Row, State } from './Rows';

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

/** Un chiffre clé : son libellé, la valeur et son unité, une ligne dessous. */
function Kpi({ label, value, unit, detail, tone, span }: { label: string; value: string; unit?: string; detail: ReactNode; tone?: string; span?: number }) {
  return (
    <section className="st-card core-sys-kpi" style={{ gridColumn: `span ${span ?? 1}` }}>
      <span className="st-field-label">{label}</span>
      <b className={tone}>
        {value}
        {unit && <small>{unit}</small>}
      </b>
      <span>{detail}</span>
    </section>
  );
}

export function StoragePage() {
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
  const head = <PageHero icon={<HardDrive size={26} />} title={t('Storage')} />;
  if (!data) return head;
  // Les tuiles : les volumes de données de Strata (tous s'il n'y en a pas de marqué).
  const vols = data.disks.some((d) => d.data) ? data.disks.filter((d) => d.data) : data.disks;
  const total = vols.reduce((n, d) => n + d.total, 0);
  const free = vols.reduce((n, d) => n + d.free, 0);
  const used = total - free;
  const spaces = data.spaces ?? [];
  const spaceBytes = spaces.reduce((n, x) => n + (x.bytes ?? 0), 0);
  const given = spaces.reduce((n, x) => n + x.limit, 0);
  // La place des disques que les volumes n'utilisent pas encore.
  const spare = data.disks.filter((d) => d.physical && d.physical.growable >= 1 << 30);
  const spareBytes = spare.reduce((n, d) => n + d.physical!.growable, 0);
  const where = vols.length === 1 ? vols[0].mount : '';
  const fill = fullness(used, total);
  return (
    <>
      {head}
      <Bento>
        <Kpi label={t('Used')} value={formatBytes(used)} unit={pctText(used, total)} tone={fill === 'ok' ? undefined : fill} detail={where ? t('of {total} · {mount}', { total: formatBytes(total), mount: where }) : t('of {total}', { total: formatBytes(total) })} />
        <Kpi label={t('Free')} value={formatBytes(free)} unit={pctText(free, total)} detail={where || '—'} />
        <Kpi
          label={t('Plugins')}
          value={formatBytes(spaceBytes)}
          detail={spaces.length ? `${tn(spaces.length, '{n} space', '{n} spaces')}${given ? ` · ${t('{size} given', { size: formatBytes(given) })}` : ''}` : t('no space given')}
        />
        <Kpi label={tc('storage', 'Not used')} value={formatBytes(spareBytes)} detail={spare.length ? spare.map((d) => t('disk {disk}', { disk: d.physical!.disk })).join(' · ') : '—'} />
        {data.disks.map((d) => {
          const dUsed = d.total - d.free;
          const known = d.users.reduce((n, u) => n + u.bytes, 0);
          const others = Math.max(0, dUsed - known);
          const p = d.physical;
          const tone = fullness(dUsed, d.total);
          return (
            <Tile
              key={d.mount}
              className="core-sys-vol"
              icon={<Database size={15} />}
              title={<span className="st-mono">{d.mount}</span>}
              span={2}
              right={
                <>
                  {d.data && <span className="st-badge">{t('Strata data')}</span>}
                  {tone !== 'ok' && <State tone={tone}>{t('{pct} full', { pct: pctText(dUsed, d.total) })}</State>}
                  <span className="st-mono st-muted core-sys-dev">{[d.device.replace('/dev/', ''), d.fs].join(' · ')}</span>
                </>
              }
            >
              <div>
                <div className="core-sto-bar" role="img" aria-label={t('{used} used of {total}', { used: formatBytes(dUsed), total: formatBytes(d.total) })}>
                  {d.users.map((u, i) => (
                    <i key={u.id} style={{ width: `${pct(u.bytes, d.total)}%`, background: TONES[i % TONES.length] }} title={`${u.name} · ${formatBytes(u.bytes)}`} />
                  ))}
                  <i className="others" style={{ width: `${pct(others, d.total)}%` }} title={`${t('Other files')} · ${formatBytes(others)}`} />
                </div>
                <div className="core-sto-scale">
                  <span>0</span>
                  <span>{formatBytes(d.total)}</span>
                </div>
              </div>
              <div className="core-sto-legend">
                {d.users.map((u, i) => (
                  <Legend key={u.id} color={TONES[i % TONES.length]} name={u.name} bytes={u.bytes} total={d.total} />
                ))}
                <Legend color="others" name={t('Other files')} bytes={others} total={d.total} />
                <Legend color="free" name={t('Free')} bytes={d.free} total={d.total} />
              </div>
              {p && (
                <Row
                  label={
                    <>
                      <HardDrive size={14} />
                      {[p.disk, formatBytes(p.size), p.lv ? 'LVM' : null].filter(Boolean).join(' · ')}
                    </>
                  }
                  title={p.lv ?? undefined}
                >
                  {p.growable >= 1 << 30 ? (
                    <>
                      <State tone="warn">{t('{size} not used', { size: formatBytes(p.growable) })}</State>
                      {data.canExtend ? (
                        <button type="button" className="st-btn small" disabled={busy !== null} onClick={() => void extend(d)}>
                          <Maximize2 size={13} /> {busy === d.mount ? t('Extending…') : t('Give it to this volume')}
                        </button>
                      ) : (
                        <span title={t('Run the installer again to extend the volumes from here.')}>—</span>
                      )}
                    </>
                  ) : (
                    t('The whole disk is used')
                  )}
                </Row>
              )}
            </Tile>
          );
        })}
        <Tile icon={<FolderLock size={15} />} title={t('Plugin spaces')} span={4} right={<span className="st-badge">{spaces.length}</span>}>
          {spaces.length === 0 ? (
            <Empty icon={FolderLock} text={t('No app has a space on this server yet.')} />
          ) : (
            <div className="core-sys-scroll">
              <table className="core-sys-table">
                <thead>
                  <tr>
                    <th style={{ width: 260 }}>{t('Space')}</th>
                    <th style={{ width: 280 }}>{t('Occupation')}</th>
                    <th>{t('Folder')}</th>
                    <th />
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
                          <span className="core-sys-name">
                            <Icon size={18} />
                            <span>
                              {x.name} <small>{plainName(x.appName)}</small>
                            </span>
                          </span>
                        </td>
                        <td>
                          <span className="core-sys-quota">
                            <span className="core-space-bar">
                              <i className={x.limit > 0 ? (fullness(bytes, x.limit) ?? '') : ''} style={{ width: `${x.limit > 0 ? pct(bytes, x.limit) : 0}%` }} />
                            </span>
                            <span>
                              <b>{x.bytes === null ? '…' : formatBytes(bytes)}</b>
                              {x.limit > 0 && ` / ${formatBytes(x.limit)}`}
                            </span>
                          </span>
                        </td>
                        <td>
                          <span className="core-sto-dir">
                            <span className="st-mono st-muted" title={x.dir}>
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
                          </span>
                        </td>
                        <td className="r st-muted">
                          <ChevronRight size={14} />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Tile>
      </Bento>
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
