// Système › Stockage : les volumes de données du serveur et ce qui prend leur place (les espaces des
// plugins, occupés et réservés par leur limite, le reste du système), le disque physique dessous et
// la place qu'il garde sans s'en servir (un clic la donne au volume : LVM, ou la dernière partition et
// son système de fichiers) ; les espaces des plugins, leur place et leur limite, réglés ici seulement
// (la page de chaque plugin les montre en lecture) ; les seuils de remplissage et l'arrêt des enregistrements (les
// réglages des alertes, `/api/health/alerts`). Les serveurs de stockage sont dans l'onglet voisin.
import { useState, type ReactNode } from 'react';
import { ChevronRight, CircleStop, Database, FolderLock, Gauge, HardDrive, Maximize2, TriangleAlert } from 'lucide-react';
import { Dropdown, Empty, Field, NumberField, Switch, Was, confirmDialog, formatBytes, t, tc, tn, toast, Table } from '@strata/ui';
import { api } from '../api';
import { putEntry } from '../draft';
import { usePending } from '../changes/store';
import { RowTag } from '../changes/Marks';
import { friendly } from '../errors';
import { useResource } from '../resource';
import { appIcon, plainName } from '../icons';
import { navigate } from '../router';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';
import { Row, State } from './Rows';
import { GB, LimitControl, NO_SPACE, SpaceFault, SpaceUse, fillTone, pct, placeOptions, room, type Space, type StorageServer, type Thresholds, type Volume } from './SpaceControls';

/** Les réglages des alertes qui touchent au stockage (en %, en Go). */
interface AlertLimits {
  diskWarn: number;
  diskCritical: number;
  stopRecordings: boolean;
  diskStop: number;
  diskStopGb: number;
}

interface Physical {
  disk: string;
  size: number;
  lv?: string | null;
  partition?: string | null;
  lvmFree: number;
  unpartitioned: number;
  growable: number;
}

/** Un dossier donné à un plugin (Réglages › un plugin › Stockage). */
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
  place: string;
  local: boolean;
  total: number;
  free: number;
  /** En défaut : son serveur de stockage pas monté, injoignable. */
  fault?: string | null;
}

interface Disk {
  mount: string;
  device: string;
  fs: string;
  total: number;
  free: number;
  data: boolean;
  physical?: Physical | null;
}

/** Les réglages des espaces : plugin → espace → place et limite (ceux réglés seulement). */
type Storage = Record<string, Record<string, Space>>;

interface DisksView {
  disks: Disk[];
  spaces: AppSpace[];
  storage: Storage;
  volumes: Volume[];
  servers: StorageServer[];
  canExtend: boolean;
  /** Les seuils de remplissage (Envoi des alertes). */
  thresholds?: Thresholds;
}

/** Les couleurs des espaces (dans l'ordre du tableau). */
const TONES = ['var(--accent)', 'var(--t-green)', 'var(--t-orange)', 'var(--t-pink)', 'var(--t-violet)', 'var(--t-blue)', 'var(--t-yellow)'];

const pctText = (v: number, of: number) => `${pct(v, of).toLocaleString(undefined, { maximumFractionDigits: pct(v, of) < 1 && v > 0 ? 1 : 0 })} %`;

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
  const res = useResource<DisksView>('/api/disks', ['disks', 'apps', 'storage'], { ms: 5000, quiet: true });
  const data = res.data;
  const [busy, setBusy] = useState<string | null>(null);
  // Les places et limites changées ici, enregistrées ensemble ; le reste suit le serveur.
  // Les places et limites changées ici attendent l'enregistrement ; le reste suit le serveur.
  const d = usePending<Storage>('disks', '', data?.storage ?? null);
  // Les seuils : des réglages des alertes, réglés ici seulement.
  const alerts = useResource<{ settings: AlertLimits }>('/api/health/alerts', 'alerts', { quiet: true });
  const lim = usePending<AlertLimits>('alerts', '', alerts.data?.settings ?? null);
  const extend = async (disk: Disk) => {
    const p = disk.physical;
    if (!p) return;
    const ok = await confirmDialog({
      title: t('Give {size} to {mount}?', { size: formatBytes(p.growable), mount: disk.mount }),
      message: t('The free space of the disk {disk} goes to this volume ({how}). The volume only grows: nothing is deleted, and the apps keep running.', {
        disk: p.disk,
        how: p.lv ? 'LVM' : t('its partition and its file system'),
      }),
      confirm: t('Extend'),
    });
    if (!ok) return;
    setBusy(disk.mount);
    try {
      const r = await api<{ total: number }>('POST', '/api/disks/extend', { mount: disk.mount });
      toast(t('{mount}: {size} now', { mount: disk.mount, size: formatBytes(r.total) }));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(null);
    }
  };
  const head = <PageHero icon={<HardDrive size={26} />} title={t('Storage')} />;
  if (!data) return head;
  const storage = d.view ?? data.storage;
  const spaceOf = (x: AppSpace): Space => storage[x.app]?.[x.space] ?? NO_SPACE;
  const setSpace = (x: AppSpace, patch: Partial<Space>) =>
    d.edit((c) => {
      const server = data.storage[x.app] ?? {};
      c[x.app] = putEntry(c[x.app] ?? {}, x.space, { ...(c[x.app]?.[x.space] ?? NO_SPACE), ...patch }, server, NO_SPACE);
    });
  // Les tuiles : les volumes de données de Strata (tous s'il n'y en a pas de marqué).
  const vols = data.disks.some((x) => x.data) ? data.disks.filter((x) => x.data) : data.disks;
  const total = vols.reduce((n, x) => n + x.total, 0);
  const free = vols.reduce((n, x) => n + x.free, 0);
  const used = total - free;
  const spaces = data.spaces ?? [];
  const limitOf = (x: AppSpace) => spaceOf(x).limitGb * GB;
  const given = spaces.reduce((n, x) => n + limitOf(x), 0);
  const unlimited = spaces.filter((x) => limitOf(x) === 0).length;
  // Ce que les limites gardent encore (au-delà de ce qui est écrit), volume par volume.
  const reserved = (x: AppSpace) => (limitOf(x) > 0 ? Math.max(0, limitOf(x) - (x.bytes ?? 0)) : 0);
  const over = data.disks.some((disk) => spaces.filter((x) => x.mount === disk.mount).reduce((n, x) => n + reserved(x), 0) > disk.free);
  const tone = (x: AppSpace) => TONES[spaces.indexOf(x) % TONES.length];
  // La place des disques que les volumes n'utilisent pas encore.
  const spare = data.disks.filter((x) => x.physical && x.physical.growable >= 1 << 30);
  const spareBytes = spare.reduce((n, x) => n + x.physical!.growable, 0);
  const where = vols.length === 1 ? vols[0].mount : '';
  // Au-delà des seuils d'Envoi des alertes : orange, puis rouge.
  const fullness = (u: number, of: number) => (of <= 0 ? undefined : (fillTone(u, of, data.thresholds) ?? 'ok'));
  const fill = fullness(used, total);
  return (
    <>
      {head}
      <Bento>
        <Kpi label={t('Used')} value={formatBytes(used)} unit={pctText(used, total)} tone={fill === 'ok' ? undefined : fill} detail={where ? t('of {total} · {mount}', { total: formatBytes(total), mount: where }) : t('of {total}', { total: formatBytes(total) })} />
        <Kpi label={t('Free')} value={formatBytes(free)} unit={pctText(free, total)} detail={where || '—'} />
        <Kpi
          label={t('Given to the plugins')}
          value={formatBytes(given)}
          detail={spaces.length ? `${tn(spaces.length, '{n} space', '{n} spaces')}${unlimited ? ` · ${t('{n} without limit', { n: unlimited })}` : ''}` : t('no space given')}
        />
        <Kpi label={tc('storage', 'Not used')} value={formatBytes(spareBytes)} detail={spare.length ? spare.map((x) => t('disk {disk}', { disk: x.physical!.disk })).join(' · ') : '—'} />
        {data.disks.map((disk) => {
          const dUsed = disk.total - disk.free;
          const here = spaces.filter((x) => x.mount === disk.mount);
          const others = Math.max(0, dUsed - here.reduce((n, x) => n + (x.bytes ?? 0), 0));
          const p = disk.physical;
          const full = fullness(dUsed, disk.total);
          return (
            <Tile
              key={disk.mount}
              className="core-sys-vol"
              icon={<Database size={15} />}
              title={<span className="st-mono">{disk.mount}</span>}
              span={2}
              right={
                <>
                  {disk.data && <span className="st-badge">{t('Strata data')}</span>}
                  {full !== 'ok' && <State tone={full}>{t('{pct} full', { pct: pctText(dUsed, disk.total) })}</State>}
                  <span className="st-muted core-sys-dev">{[formatBytes(disk.total), disk.fs].join(' · ')}</span>
                </>
              }
            >
              <div className={`core-sto-bar ${full ?? ''}`} role="img" aria-label={t('{used} used of {total}', { used: formatBytes(dUsed), total: formatBytes(disk.total) })}>
                <i className="others" style={{ width: `${pct(others, disk.total)}%` }} title={`${t('System')} · ${formatBytes(others)}`} />
                {here.map((x) => (
                  <SpaceSegs key={`${x.app}/${x.space}`} x={x} total={disk.total} limit={limitOf(x)} color={tone(x)} />
                ))}
              </div>
              <div className="core-sto-leg">
                <span>
                  <i className="others" />
                  {t('System')} <b>{formatBytes(others)}</b>
                </span>
                {here.map((x) => (
                  <span key={`${x.app}/${x.space}`}>
                    <i style={{ background: tone(x) }} />
                    {plainName(x.appName)} · {x.name}{' '}
                    <b>
                      {formatBytes(x.bytes ?? 0)}
                      {limitOf(x) > 0 && ` / ${formatBytes(limitOf(x))}`}
                    </b>
                  </span>
                ))}
                <span>
                  <i className="free" />
                  {t('Free')} <b>{formatBytes(disk.free)}</b>
                </span>
              </div>
              {p && p.growable >= 1 << 30 && (
                <Row
                  label={
                    <>
                      <HardDrive size={14} />
                      {[p.disk, formatBytes(p.size), p.lv ? 'LVM' : null].filter(Boolean).join(' · ')}
                    </>
                  }
                  title={p.lv ?? undefined}
                >
                  <State tone="warn">{t('{size} not used', { size: formatBytes(p.growable) })}</State>
                  {data.canExtend ? (
                    <button type="button" className="st-btn small" disabled={busy !== null} onClick={() => void extend(disk)}>
                      <Maximize2 size={13} /> {busy === disk.mount ? t('Extending…') : t('Give it to this volume')}
                    </button>
                  ) : (
                    <span title={t('Run the installer again to extend the volumes from here.')}>—</span>
                  )}
                </Row>
              )}
            </Tile>
          );
        })}
        <Tile
          icon={<FolderLock size={15} />}
          title={t('Plugin spaces')}
          span={4}
          flush
          right={
            <>
              {over && (
                <span className="core-sto-over">
                  <TriangleAlert size={14} />
                  {t('More than the free space')}
                </span>
              )}
              <span className="st-badge">{spaces.length}</span>
            </>
          }
        >
          {spaces.length === 0 ? (
            <Empty icon={FolderLock} text={t('No app has a space on this server yet.')} />
          ) : (
            <div className="core-sys-scroll">
              <Table className="core-sys-table core-sto-spaces">
                <thead>
                  <tr>
                    <th style={{ width: 230 }}>{t('Space')}</th>
                    <th style={{ width: 200 }}>{t('Place')}</th>
                    <th style={{ width: 200 }}>{t('Occupation')}</th>
                    <th>{t('Space limit')}</th>
                    <th className="fit" />
                  </tr>
                </thead>
                <tbody>
                  {spaces.map((x) => {
                    const Icon = appIcon(x.icon);
                    const sp = spaceOf(x);
                    const app = plainName(x.appName);
                    const moved = sp.place !== x.place;
                    const was = data.storage[x.app]?.[x.space] ?? NO_SPACE;
                    const opts = placeOptions(data.volumes, data.servers, x.local);
                    return (
                      <tr key={`${x.app}/${x.space}`} className={d.changed(x.app, x.space) ? 'core-dirty' : undefined}>
                        <td>
                          <span className="core-sto-name">
                            <span className="ico">
                              <Icon size={15} />
                            </span>
                            <span>
                              <b>
                                {x.name} <RowTag edits={d.changed(x.app, x.space) ? d.edits : undefined} />
                              </b>
                              <small>{app}</small>
                            </span>
                          </span>
                        </td>
                        <td>
                          <Dropdown value={sp.place} options={opts} onChange={(v) => setSpace(x, { place: v })} />
                          {sp.place !== was.place && <Was old={String(opts.find((o) => o.value === was.place)?.label ?? (was.place || '—'))} revert={() => setSpace(x, { place: was.place })} />}
                          {moved && <small className="core-sto-moved">{t('{app} restarts on save', { app })}</small>}
                          {!moved && <SpaceFault fault={x.fault} />}
                        </td>
                        <td>
                          <SpaceUse
                            bytes={x.bytes}
                            limit={limitOf(x)}
                            total={x.total}
                            tone={x.fault ? undefined : limitOf(x) > 0 ? fillTone(x.bytes ?? 0, limitOf(x), data.thresholds) : fillTone(x.total - x.free, x.total, data.thresholds)}
                          />
                        </td>
                        <td>
                          <LimitControl
                            limitGb={sp.limitGb}
                            room={room(sp.place, { ...x, bytes: x.bytes ?? 0 }, data.volumes, data.servers)}
                            bytes={x.bytes ?? 0}
                            free={moved ? room(sp.place, { ...x, bytes: x.bytes ?? 0 }, data.volumes, data.servers) : x.free}
                            onChange={(gb) => setSpace(x, { limitGb: gb })}
                          />
                          {sp.limitGb !== was.limitGb && <Was old={was.limitGb ? `${was.limitGb} ${t('GB')}` : t('No limit')} revert={() => setSpace(x, { limitGb: was.limitGb })} />}
                        </td>
                        <td className="r">
                          <button type="button" className="st-icon-btn ghost" aria-label={app} data-tip={app} onClick={() => navigate(`/reglages/applis/${x.app}/stockage`)}>
                            <ChevronRight size={14} />
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </Table>
            </div>
          )}
        </Tile>
        {lim.view && (
          <Tile id="seuils" icon={<Gauge size={15} />} title={t('Fill thresholds')} span={2}>
            <div className="core-fields">
              <Field label={t('Warning (%)')} group changed={lim.mark('diskWarn').changed}>
                <NumberField value={lim.view.diskWarn} min={1} max={98} onChange={(v) => lim.set({ diskWarn: Math.round(v) })} />
              </Field>
              <Field label={t('Critical (%)')} group changed={lim.mark('diskCritical').changed}>
                <NumberField value={lim.view.diskCritical} min={2} max={99} onChange={(v) => lim.set({ diskCritical: Math.round(v) })} />
              </Field>
            </div>
          </Tile>
        )}
        {lim.view && (
          <Tile
            icon={<CircleStop size={15} />}
            title={t('Stop the recordings')}
            span={2}
            className={lim.view.stopRecordings ? undefined : 'mon-off'}
            right={<Switch checked={lim.view.stopRecordings} onChange={(v) => lim.set({ stopRecordings: v })} title={t('Stop the recordings')} />}
          >
            <div className="core-fields">
              <Field label={t('At (%)')} group changed={lim.mark('diskStop').changed}>
                <NumberField value={lim.view.diskStop} min={3} max={99} onChange={(v) => lim.set({ diskStop: Math.round(v) })} />
              </Field>
              <Field label={t('Or under (GB free)')} group changed={lim.mark('diskStopGb').changed}>
                <NumberField value={lim.view.diskStopGb} min={0} max={100000} onChange={(v) => lim.set({ diskStopGb: Math.round(v) })} />
              </Field>
            </div>
          </Tile>
        )}
      </Bento>
    </>
  );
}

/** Un espace dans la barre de son volume : ce qu'il occupe, puis ce que sa limite garde encore. */
function SpaceSegs({ x, total, limit, color }: { x: AppSpace; total: number; limit: number; color: string }) {
  const bytes = x.bytes ?? 0;
  const res = limit > 0 ? Math.max(0, limit - bytes) : 0;
  const name = `${plainName(x.appName)} · ${x.name}`;
  return (
    <>
      <i style={{ width: `${pct(bytes, total)}%`, background: color }} title={`${name} · ${formatBytes(bytes)}`} />
      {res > 0 && <i className="res" style={{ width: `${pct(res, total)}%`, background: color }} title={`${name} · ${t('{size} reserved', { size: formatBytes(res) })}`} />}
    </>
  );
}
