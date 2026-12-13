// La place et la limite d'un espace de stockage d'un plugin : les mêmes contrôles dans Système ›
// Stockage (tous les espaces) et dans Réglages › un plugin › Stockage (les siens).
import { Disc, HardDrive, TriangleAlert } from 'lucide-react';
import { NumberField, Switch, confirmDialog, formatBytes, t, type DropOption } from '@strata/ui';
import { friendly } from '../errors';

/** Un Go des limites : 1024³ octets (comme les tailles montrées). */
export const GB = 1024 ** 3;

export interface Space {
  place: string;
  limitGb: number;
}
/** Un espace sans réglage : le dossier donné par le Core, sans limite. */
export const NO_SPACE: Space = { place: '', limitGb: 0 };

export interface Volume {
  mount: string;
  device: string;
  fs: string;
  total: number;
  free: number;
  data: boolean;
}
export interface StorageServer {
  id: string;
  name: string;
  kind: string;
  address: string;
  total?: number;
  free?: number;
  /** Pourquoi un espace ne peut pas y être maintenant (pas monté, injoignable). */
  fault?: string | null;
  /** Une place pour les espaces : il a un dossier sur ce serveur (dossier, SMB monté, NFS). */
  place?: boolean;
  /** Son débit d'écriture mesuré par son dossier sur ce serveur (Mo/s) ; absent : pas mesuré. */
  write?: number | null;
}

/** Les seuils de remplissage (Envoi des alertes), en %. */
export interface Thresholds {
  warn: number;
  critical: number;
  stop?: number | null;
}
export const THRESHOLDS: Thresholds = { warn: 80, critical: 90, stop: 97 };

/** La couleur d'une jauge : orange au seuil d'attention, rouge au seuil critique. */
export function fillTone(used: number, total: number, th: Thresholds | undefined): 'warn' | 'bad' | undefined {
  if (total <= 0) return undefined;
  const p = (used / total) * 100;
  const x = th ?? THRESHOLDS;
  return p >= x.critical ? 'bad' : p >= x.warn ? 'warn' : undefined;
}

export const pct = (v: number, of: number) => (of > 0 ? Math.max(0, Math.min(100, (v / of) * 100)) : 0);

/** Les places d'un espace : les disques du serveur, puis les serveurs de stockage qui ont un dossier
 *  sur ce serveur (un dossier, un partage SMB ou un export NFS monté par le Core : un sous-dossier par
 *  plugin et espace) ; ceux en défaut sont grisés. Pour un espace `local` (qui écrit sans pause), le
 *  débit d'écriture mesuré : le Core refuse un serveur pas mesuré ou trop lent. */
export function placeOptions(volumes: Volume[], servers: StorageServer[], local: boolean | undefined): DropOption[] {
  const dataMount = volumes.find((v) => v.data)?.mount ?? '/';
  return [
    ...volumes.map((v) => ({
      value: v.mount === dataMount ? '' : v.mount,
      label: v.mount === '/' ? t('System disk') : v.mount,
      group: t('Disks of this server'),
      note: t('{free} free', { free: formatBytes(v.free) }),
      icon: <Disc size={14} />,
      sub: v.data ? t('With the data of the Core') : `${v.device} · ${v.fs}`,
    })),
    ...servers.filter((s) => s.place).map((s) => ({
      value: `server:${s.id}`,
      label: s.name,
      group: t('Storage servers'),
      note: !s.fault && s.free ? t('{free} free', { free: formatBytes(s.free) }) : undefined,
      icon: <HardDrive size={14} />,
      sub: s.fault ? `${s.address} · ${t('Not mounted')}` : local ? `${s.address} · ${s.write ? t('Write {speed}', { speed: `${Math.round(s.write)} ${t('MB')}/s` }) : t('Speed not measured')}` : s.address,
      disabled: !!s.fault,
    })),
  ];
}

/** Avant d'enregistrer un espace qui change de place : ses fichiers restent à l'ancienne. */
export function confirmMove(): Promise<boolean> {
  return confirmDialog({ title: t('Change the place?'), message: t('Files already there stay where they are.'), confirm: t('Save') });
}

/** L'espace en défaut (son serveur de stockage pas monté, injoignable) : dit à sa place. */
export function SpaceFault({ fault }: { fault?: string | null }) {
  if (!fault) return null;
  return (
    <span className="core-space-fault">
      <TriangleAlert size={13} />
      {friendly(fault)}
    </span>
  );
}

/** La place libre là où ira l'espace (`place`), et ce qu'il y occupe déjà s'il y reste. */
export function room(place: string, now: { place: string; free: number; bytes: number }, volumes: Volume[], servers: StorageServer[]): number {
  if (place === now.place) return now.free + now.bytes;
  if (place.startsWith('server:')) return servers.find((s) => `server:${s.id}` === place)?.free ?? 0;
  const dataMount = volumes.find((v) => v.data)?.mount ?? '/';
  return volumes.find((v) => v.mount === (place || dataMount))?.free ?? 0;
}

/**
 * La limite : coupée, « Sans limite · N libres » ; mise, un curseur et un nombre en Go liés, de 1 Go à
 * `room` (la place libre plus ce que l'espace occupe déjà).
 */
export function LimitControl({ limitGb, room, bytes, free, onChange }: { limitGb: number; room: number; bytes: number; free: number; onChange: (gb: number) => void }) {
  const max = Math.max(1, Math.floor(room / GB), limitGb);
  const on = limitGb > 0;
  const clamp = (v: number) => Math.max(1, Math.min(max, Math.round(v)));
  return (
    <div className="core-lim">
      <Switch checked={on} title={t('Limit')} onChange={(v) => onChange(v ? clamp(Math.max((bytes * 2) / GB, 50)) : 0)} />
      {on ? (
        <>
          <input type="range" min={1} max={max} step={1} value={limitGb} aria-label={t('Space limit')} onChange={(e) => onChange(clamp(Number(e.target.value)))} />
          <NumberField value={limitGb} min={1} max={max} step={1} onChange={(v) => onChange(clamp(v))} />
          <span className="st-muted">{t('GB')}</span>
        </>
      ) : (
        <span className="core-lim-none">{t('No limit · {free} free', { free: formatBytes(free) })}</span>
      )}
    </div>
  );
}

/** L'occupation : une barre (pleine à la limite) et « X / Y ». */
export function SpaceUse({ bytes, limit, total, tone }: { bytes: number | null; limit: number; total: number; tone?: 'warn' | 'bad' }) {
  const b = bytes ?? 0;
  const p = limit > 0 ? pct(b, limit) : pct(b, total);
  return (
    <span className="core-sto-use">
      <span className="core-space-bar">
        <i className={tone} style={{ width: `${Math.max(p, b > 0 ? 0.6 : 0)}%` }} />
      </span>
      <span>
        {bytes === null ? '…' : formatBytes(b)}
        {limit > 0 && ` / ${formatBytes(limit)}`}
      </span>
    </span>
  );
}
