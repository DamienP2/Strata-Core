// La convention d'adressage multicast, la même que le serveur (tenue par Network quand il est installé)
// (crates/strata-core-server/src/hardware/convention.rs) : `{préfixe}.{E}{R}.{ID}.{F}`, un port par
// norme. Les flux envoyés du Core en tirent leurs adresses (ID : celui du Core).
import type { Flow } from './store';

export interface Convention {
  prefix: number;
  /** E, par essence. */
  e: { video: number; audio: number; data: number };
  /** R, par réseau. */
  r: { a: number; b: number };
  /** Le port de chaque norme (« 20 » → 20000) ; absente : la norme × 1000. */
  ports: Record<string, number>;
  /** La plage des ID des équipements. */
  ids: [number, number];
  /** L'ID du Core (ses flux envoyés). */
  core: number;
}

export const PARTS = [20, 22, 30, 31, 40, 41, 43] as const;

export const DEFAULT_CONVENTION: Convention = {
  prefix: 239,
  e: { video: 2, audio: 3, data: 4 },
  r: { a: 1, b: 2 },
  ports: Object.fromEntries(PARTS.map((p) => [String(p), p * 1000])),
  ids: [1, 254],
  core: 1,
};

/** La place d'une essence dans son flux envoyé. */
export type Slot = 'video' | 'audio1' | 'audio2' | 'anc';
export type Net = 'a' | 'b';

/** Son n° F dans le flux `n` : vidéo et ANC `n`, son 1 `2n − 1`, son 2 `2n`. */
export const fOf = (s: Slot, n: number) => (s === 'audio1' ? 2 * n - 1 : s === 'audio2' ? 2 * n : n);

export const portOf = (c: Convention, part: number) => c.ports[String(part)] ?? part * 1000;

/** « 239.21.1.1:20000 » ; null : hors convention (au-delà de l'ID 254, un octet au-delà de 255). */
export function address(c: Convention, slot: Slot, part: number, net: Net, id: number, n: number): string | null {
  if (!(n >= 1)) return null;
  const f = fOf(slot, n);
  const dev = id + Math.floor((f - 1) / 254);
  const fam = slot === 'video' ? c.e.video : slot === 'anc' ? c.e.data : c.e.audio;
  const second = fam * 10 + (net === 'a' ? c.r.a : c.r.b);
  const port = portOf(c, part);
  if (c.prefix > 255 || second > 255 || !(dev >= 1 && dev <= 254) || port > 65535) return null;
  return `${c.prefix}.${second}.${dev}.${((f - 1) % 254) + 1}:${port}`;
}

/** La norme d'une essence envoyée par le Core. */
export function partOf(essence: Flow['essence'], codec?: string): number {
  return essence === 'video' ? (codec === 'jpegxs' ? 22 : 20) : essence === 'audio' ? 30 : 40;
}

/** Sa place dans son flux (`group` : ses essences, dans l'ordre des réglages). */
export function slotOf(group: Flow[], f: Flow): Slot | null {
  if (f.essence === 'video') return group.find((x) => x.essence === 'video')?.id === f.id ? 'video' : null;
  if (f.essence === 'data') return group.find((x) => x.essence === 'data')?.id === f.id ? 'anc' : null;
  const i = group.filter((x) => x.essence === 'audio').findIndex((x) => x.id === f.id);
  return i === 0 ? 'audio1' : i === 1 ? 'audio2' : null;
}

/** `red` et `blue` selon les réseaux du flux : A + B, A seul, B seul (son adresse dans `red`). */
export function legsFor(c: Convention, slot: Slot, part: number, net: 'a' | 'b' | 'ab', n: number): { red: string | null; blue: string | null } {
  const at = (x: Net) => address(c, slot, part, x, c.core, n);
  return { red: at(net === 'b' ? 'b' : 'a'), blue: net === 'ab' ? at('b') : null };
}

/** Les réseaux d'une essence envoyée. */
export const netOf = (f: Flow): 'a' | 'b' | 'ab' => (f.blue ? 'ab' : f.port === 2 ? 'b' : 'a');

/** Le premier n° de flux libre parmi les flux envoyés. */
export function firstNum(flows: Flow[]): number {
  const taken = new Set(flows.filter((f) => f.direction === 'output').map((f) => f.num ?? 0));
  let n = 1;
  while (taken.has(n)) n++;
  return n;
}

/** Les adresses d'une essence envoyée qui s'écartent de la convention (saisies à la main) :
 *  `red`, `blue`, avec l'adresse que la convention donnerait. */
export function manualLegs(c: Convention | undefined, group: Flow[], f: Flow): { red?: string; blue?: string } {
  if (!c || f.direction !== 'output' || !f.num) return {};
  const slot = slotOf(group, f);
  if (!slot) return {};
  const p = legsFor(c, slot, partOf(f.essence, f.codec), netOf(f), f.num);
  const out: { red?: string; blue?: string } = {};
  if (p.red && f.red !== p.red) out.red = p.red;
  if (p.blue && f.blue && f.blue !== p.blue) out.blue = p.blue;
  return out;
}
