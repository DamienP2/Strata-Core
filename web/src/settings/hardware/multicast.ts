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

/** Ce qui ne va pas (vide : rien), en anglais à traduire ; le même contrôle que le serveur. */
export function issues(c: Convention): string[] {
  const out: string[] = [];
  const int = (x: number) => Number.isInteger(x);
  if (!(int(c.prefix) && c.prefix >= 224 && c.prefix <= 239)) out.push('The prefix goes from 224 to 239');
  const es = [c.e.video, c.e.audio, c.e.data];
  if (es.some((x) => !(int(x) && x >= 1 && x <= 9))) out.push('E goes from 1 to 9');
  else if (new Set(es).size < 3) out.push('Two essences have the same E');
  const rs = [c.r.a, c.r.b];
  if (rs.some((x) => !(int(x) && x >= 0 && x <= 9))) out.push('R goes from 0 to 9');
  else if (c.r.a === c.r.b) out.push('A and B have the same R');
  if (es.some((e) => rs.some((r) => e * 10 + r > 255))) out.push('The second byte goes past 255');
  const ports = PARTS.map((p) => portOf(c, p));
  if (ports.some((p) => !(int(p) && p >= 1024 && p <= 65535))) out.push('A port goes from 1024 to 65535');
  else if (ports.some((p) => p % 2 === 1)) out.push('A port is odd');
  else if (new Set(ports).size < ports.length) out.push('Two standards have the same port');
  if (!(c.ids.every(int) && c.ids[0] >= 1 && c.ids[0] <= c.ids[1] && c.ids[1] <= 254)) out.push('The device IDs go from 1 to 254');
  else if (!(int(c.core) && c.core >= c.ids[0] && c.core <= c.ids[1])) out.push('The Core ID is out of the device IDs');
  return out;
}

/** Les 2e octets permis (21, 22, 31, 32, 41, 42 par défaut). */
export const secondBytes = (c: Convention) => [c.e.video, c.e.audio, c.e.data].flatMap((e) => [e * 10 + c.r.a, e * 10 + c.r.b]);

/** Les champs en faute (« prefix », « e.video », « r.a », « ports.20 », « ids.0 », « core »…), écrits
 *  en rouge sur la page. */
export function badFields(c: Convention): Set<string> {
  const out = new Set<string>();
  const int = (x: number) => Number.isInteger(x);
  if (!(int(c.prefix) && c.prefix >= 224 && c.prefix <= 239)) out.add('prefix');
  const es = [c.e.video, c.e.audio, c.e.data];
  (['video', 'audio', 'data'] as const).forEach((k) => {
    const v = c.e[k];
    if (!(int(v) && v >= 1 && v <= 9) || es.filter((x) => x === v).length > 1 || [c.r.a, c.r.b].some((r) => v * 10 + r > 255)) out.add(`e.${k}`);
  });
  (['a', 'b'] as const).forEach((k) => {
    const v = c.r[k];
    if (!(int(v) && v >= 0 && v <= 9) || c.r.a === c.r.b) out.add(`r.${k}`);
  });
  const ports = PARTS.map((p) => portOf(c, p));
  PARTS.forEach((p, i) => {
    const v = ports[i];
    if (!(int(v) && v >= 1024 && v <= 65535) || v % 2 === 1 || ports.filter((x) => x === v).length > 1) out.add(`ports.${p}`);
  });
  const [lo, hi] = c.ids;
  if (!(int(lo) && lo >= 1 && lo <= 254) || lo > hi) out.add('ids.0');
  if (!(int(hi) && hi >= 1 && hi <= 254) || lo > hi) out.add('ids.1');
  if (!(int(c.core) && c.core >= 1 && c.core <= 254 && c.core >= lo && c.core <= hi)) out.add('core');
  return out;
}
