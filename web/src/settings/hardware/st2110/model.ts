// Flux › 2110 : un flux et ses essences, ce que le Core dit de chacune, et l'état qu'on en montre.
import { t } from '@strata/ui';
import type { Flow } from '../store';

export type Dir = 'input' | 'output';

interface LegIo {
  packets: number;
  lost: number;
}

export interface FlowIo {
  state: 'running' | 'idle' | 'error' | string;
  format?: string | null;
  frames: number;
  packets: number;
  lost: number;
  unrecovered: number;
  legs: LegIo[];
  error?: string | null;
  /** Envoyé : images (blocs de son) dont la source était en retard, créneaux sautés, recalages. */
  sourceLate?: number;
  missedSlots?: number;
  resyncs?: number;
  /** Envoyé (vidéo) : les compteurs de MTL et le cadencement appliqué (ST 2110-21). */
  mtlTx?: MtlTx | null;
}

interface MtlTx {
  sent: number;
  dropped: number;
  epochDrop: number;
  epochOnward: number;
  badTimestamp: number;
  troffsetMismatch: number;
  troffsetUs: number;
  trsUs: number;
  vrx: number;
}

export interface ClockState {
  ptp: { running: boolean; locked: boolean; domain: number; grandmaster?: string | null; offsetNs?: number | null; message?: string | null };
}

export const FORMATS = ['1080i50', '1080i59.94', '1080p25', '1080p50', '1080p59.94', '720p50', '720p59.94', '2160p25', '2160p50', '2160p59.94'];
export const ORDER: Record<Flow['essence'], number> = { video: 0, audio: 1, data: 2 };

/** Le flux d'une essence. */
export const groupOf = (f: Flow) => f.group || f.id;

/** Les flux d'un sens, dans l'ordre des réglages ; leurs essences : vidéo, audios, ANC. */
export function groupsOf(flows: Flow[], dir: Dir): { id: string; flows: Flow[] }[] {
  const out: { id: string; flows: Flow[] }[] = [];
  for (const f of flows.filter((x) => x.direction === dir && !x.unused)) {
    const g = groupOf(f);
    const hit = out.find((x) => x.id === g);
    if (hit) hit.flows.push(f);
    else out.push({ id: g, flows: [f] });
  }
  for (const g of out) g.flows.sort((a, b) => ORDER[a.essence] - ORDER[b.essence]);
  return out;
}

/** « 239.10.1.1:5004 » → [ip, port]. */
export function split(addr?: string | null): [string, string] {
  if (!addr) return ['', ''];
  const i = addr.lastIndexOf(':');
  return i < 0 ? [addr, ''] : [addr.slice(0, i), addr.slice(i + 1)];
}

const unset = (f: Flow) => !f.red || f.red.startsWith('0.0.0.0');

export function essenceName(f: Flow, all: Flow[]): string {
  if (f.essence === 'video') return t('Video');
  if (f.essence === 'data') return 'ANC';
  const audios = all.filter((x) => x.essence === 'audio');
  return audios.length > 1 ? t('Audio {n}', { n: audios.indexOf(f) + 1 }) : t('Audio');
}

/** Reçu, vidéo non compressée, sans format réglé : le Core le lit dans les paquets. */
function detects(f: Flow): boolean {
  return f.direction === 'input' && f.essence === 'video' && f.codec !== 'jpegxs' && !f.format;
}

export function formatOf(f: Flow, house: string): string {
  if (f.essence === 'audio') return t('{n} ch · L{b} · {p} ms', { n: f.channels ?? 2, b: f.bits ?? 24, p: (f.ptimeUs ?? 1000) / 1000 });
  return f.format || (detects(f) ? t('automatic format') : house);
}

export type Tone = 'ok' | 'warn' | 'bad';

/** Les compteurs vus (par flux) : leur valeur et l'instant de leur dernière hausse. */
export const seen = new Map<string, { v: number; at: number }>();

/** Un compteur qui a monté dans les 10 dernières secondes. Les compteurs comptent depuis le départ
 * du flux : une perte ancienne ne reste pas affichée, ni celles d'avant l'ouverture de la page. */
function rising(key: string, v: number, ms = 10000): boolean {
  const now = Date.now();
  const s = seen.get(key);
  if (!s || v < s.v) {
    seen.set(key, { v, at: 0 });
    return false;
  }
  if (v > s.v) {
    seen.set(key, { v, at: now });
    return true;
  }
  return now - s.at < ms;
}

export interface GroupStatus {
  tone?: Tone;
  text: string;
  /** Reçu ou envoyé (allumé, branché). */
  on: boolean;
  /** Reçu sans adresse : en attente d'une connexion. */
  waiting: boolean;
  /** Débranché par le contrôleur NMOS. */
  unplugged: boolean;
}

export function groupState(flows: Flow[], states: (FlowIo | null)[], input: boolean, redundant: boolean): GroupStatus {
  const waiting = input && flows.every(unset);
  const on = flows.some((f) => f.enabled !== false && !(input && unset(f)));
  // Débranché par le contrôleur NMOS : gardé dans les sources, « Non connecté ».
  const unplugged = input && !on && !waiting && flows.some((f) => f.setBy === 'nmos' && !f.off && !unset(f));
  const base = { on, waiting, unplugged };
  if (input && !waiting && !on && flows.some((f) => f.off)) return { ...base, text: t('Cut') };
  if (waiting || unplugged || (input && !on)) return { ...base, tone: 'warn', text: t('Not connected') };
  if (!on) return { ...base, text: t('Cut') };
  const running = states.filter((s) => s?.state === 'running').length;
  const lostForGood = states.map((s, i) => rising(`${flows[i].id}/unrecovered`, s?.unrecovered ?? 0)).some(Boolean);
  const oneLeg = redundant && flows.some((f, i) => f.blue && states[i]?.state === 'running' && (states[i]?.legs ?? []).some((l) => l.packets === 0));
  // Des paquets arrivent, leur format est en cours de lecture.
  const reading = input && flows.some((f, i) => detects(f) && states[i]?.state === 'opening' && (states[i]?.packets ?? 0) > 0);
  if (states.some((s) => s?.state === 'error')) return { ...base, tone: 'bad', text: t('Error') };
  if (reading) return { ...base, tone: 'warn', text: t('Reading the format…') };
  if (running === 0) return { ...base, tone: 'warn', text: input ? t('Nothing received') : t('Black and silence') };
  if (lostForGood) return { ...base, tone: 'bad', text: t('Packets lost') };
  if (oneLeg) return { ...base, tone: 'warn', text: t('One network missing') };
  return { ...base, tone: 'ok', text: input ? (redundant && states.some((s) => (s?.legs.length ?? 0) > 1) ? t('Received · 2022-7 complete') : t('Received')) : t('Sent') };
}

/** L'état d'une patte d'une essence : la couleur de sa pastille (rien : coupée). */
export function legTone(f: Flow, io: FlowIo | null, input: boolean, i: number): Tone | undefined {
  if (f.enabled === false || (input && unset(f)) || !io) return undefined;
  if (io.state === 'error') return 'bad';
  if (!input) return io.state === 'running' ? 'ok' : 'warn';
  const l = io.legs[i];
  // Une adresse préparée pour un réseau B absent : rien à en dire.
  if (!l && i > 0) return undefined;
  if (!l || l.packets === 0) return io.state === 'running' ? 'warn' : 'bad';
  return rising(`${f.id}/lost/${i}`, l.lost ?? 0) ? 'warn' : 'ok';
}

/** Les pattes d'une essence : rouge et bleue (2022-7), ou la seule, par son port. Un flux envoyé
 *  sur un seul réseau : `off` pour l'autre. */
export function legsOf(f: Flow, two: boolean): { color: 'r' | 'b'; addr?: string | null; off?: boolean }[] {
  const onlyB = f.direction === 'output' && f.port === 2 && !f.blue;
  const onlyA = f.direction === 'output' && !f.blue && !onlyB;
  return two
    ? [
        { color: 'r', addr: onlyB ? null : f.red, off: onlyB },
        { color: 'b', addr: onlyB ? f.red : f.blue, off: onlyA },
      ]
    : [{ color: f.port === 2 ? 'b' : 'r', addr: f.red }];
}

/** L'écart d'une patte (son adresse `addr`) : celle de la convention, si elle diffère. */
export const wantOf = (f: Flow, addr: string | null | undefined, man: { red?: string; blue?: string }) => (!addr ? undefined : addr === f.red ? man.red : addr === f.blue ? man.blue : undefined);

/** « Audio 1 », « Audio 2 »… ; « Vidéo », « ANC ». */
export function shortName(f: Flow, all: Flow[]): string {
  if (f.essence === 'video') return t('Video');
  if (f.essence === 'data') return 'ANC';
  return t('Audio {n}', { n: all.filter((x) => x.essence === 'audio').indexOf(f) + 1 });
}

/** Ce qu'est une essence : « 1080i50 · 2110-20 », « 2 ch », « 2110-40 ». */
export function whatOf(f: Flow, io: FlowIo | null, house: string): string {
  if (f.essence === 'video') return [io?.format || formatOf(f, house), f.codec === 'jpegxs' ? `JPEG XS ${f.bpp || 4} bpp` : '2110-20'].join(' · ');
  if (f.essence === 'audio') return [t('{n} ch', { n: f.channels ?? 2 }), (f.ptimeUs ?? 1000) === 1000 ? '' : `${(f.ptimeUs ?? 1000) / 1000} ms`].filter(Boolean).join(' · ');
  return '2110-40';
}
