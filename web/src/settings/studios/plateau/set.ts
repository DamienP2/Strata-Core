// Le plateau d'un studio, à l'échelle (en mètres, le centre de la table à l'origine), sans three.js (testé par
// `npm test`) : où est chacun autour de la table, et la place d'usage de ce qui n'en a pas encore.
//
// Ce dossier est le même, à l'identique, dans Strata Studio (`web/src/plateau`).
import type { Lamp, Model, Seat } from './plateau';

export interface TableShape {
  /** `radio` : le trapèze d'un studio de radio, ouvert au milieu ; `none` : la table est déjà dans le décor. */
  shape: 'round' | 'rect' | 'radio' | 'none';
  /** Son diamètre ou sa longueur ; sa profondeur (`rect`, `radio`). */
  size: number;
  depth: number;
  /** Combien elle est tournée (degrés, `rect` et `radio`). */
  turn?: number;
}
export interface Spot {
  x: number;
  y: number;
  z: number;
}
/** Le plateau que le Core garde pour un studio. */
export interface SetDoc {
  decor: { file: string; name: string; size: number; x: number; z: number; turn: number };
  table: TableShape & { places: number[]; host: number };
  screens: ScreenDoc[];
}
export interface ScreenDoc {
  id: string;
  name: string;
  tall: boolean;
  /** La largeur de son image ; son milieu ; vers où il regarde. */
  width: number;
  x: number;
  y: number;
  z: number;
  turn: number;
  stand: boolean;
  /** Ce qu'il montre au repos : '' le fond de l'émission, `black`. */
  back: string;
  net?: Net;
}
/** Un écran commandé par le réseau. */
export interface Net {
  on: boolean;
  brand: string;
  address: string;
  key: string;
  /** L'entrée où est branché le studio ('' : ne pas y toucher). */
  input: string;
}
export interface FixtureDoc {
  id: string;
  model: string;
  channels: string[];
  shape: '' | LampKind;
  x: number;
  y: number;
  z: number;
  aim: string;
}
export interface LookDoc {
  fixture: string;
  level: number;
  white: number;
  color: string;
}
/** D'un studio, ce qui fait son plateau. */
export interface StudioSet {
  set: SetDoc;
  /** `turn` : vers où elle regarde (0 : le public) ; null : la personne ou la table. */
  cameras: { id: string; kind?: string; x: number; z: number; h: number; turn?: number | null }[];
  lights: { kind: string; fixtures: FixtureDoc[] };
}
export type LampKind = 'panel' | 'spot' | 'tube';
/** Ce que donne un projecteur : 0 à 1, et sa teinte. */
export type Mood = Record<string, { v: number; c: string }>;

const RAD = Math.PI / 180;
const round = (v: number) => Math.round(v * 100) / 100;
/** Entre le bord de la table et une personne assise. */
export const SIT = 0.46;

type Pt = [number, number];
/** Le bord d'une table radio, le grand bout (celui du présentateur) à x négatif : deux angles coupés, puis le petit bout. */
export function radioEdge(t: TableShape): Pt[] {
  const [l, d] = [t.size, t.depth];
  return [[-0.5 * l, -0.34 * d], [-0.33 * l, -0.5 * d], [0.5 * l, -0.22 * d], [0.5 * l, 0.22 * d], [-0.33 * l, 0.5 * d], [-0.5 * l, 0.34 * d]];
}
/** Son ouverture, au milieu. */
export const radioHole = (t: TableShape): Pt[] => [[-0.2, -0.22], [0.28, -0.07], [0.28, 0.07], [-0.2, 0.22]].map(([x, z]) => [x * t.size, z * t.depth]);
/** La table radio a cinq places : une au grand bout, deux de chaque côté. */
export const RADIO = { most: 5, size: 2.6, depth: 1.7, turn: 45, places: [180, 102, 258, 48, 312] };
export const radioPlaces = (n: number, turn: number) => RADIO.places.slice(0, n).map((a) => (a + turn) % 360);

/** Un point autour de la table, à `out` mètres de son bord. */
export function around(t: TableShape, deg: number, out = SIT): { x: number; z: number } {
  const flat = t.shape === 'rect' || t.shape === 'radio';
  const a = (deg - (flat ? (t.turn ?? 0) : 0)) * RAD;
  const [c, s] = [Math.cos(a), Math.sin(a)];
  let r = t.size / 2 + out;
  if (t.shape === 'rect') r = Math.min((t.size / 2 + out) / Math.max(Math.abs(c), 1e-6), (t.depth / 2 + out) / Math.max(Math.abs(s), 1e-6));
  if (t.shape === 'radio') {
    const l = radioEdge(t);
    r = Math.min(
      ...l.map(([x, z], i) => {
        const [u, v] = l[(i + 1) % l.length];
        const len = Math.hypot(u - x, v - z);
        const [nx, nz] = [(v - z) / len, (x - u) / len];
        const to = c * nx + s * nz;
        return to > 1e-6 ? (x * nx + z * nz + out) / to : Infinity;
      }),
    );
  }
  return { x: Math.cos(deg * RAD) * r, z: Math.sin(deg * RAD) * r };
}
/** Vers où regarder pour voir ce point (0 : le public, comme un écran). */
export const facing = (from: { x: number; z: number }, to: { x: number; z: number }) => Math.round((((Math.atan2(to.x - from.x, to.z - from.z) / RAD) % 360) + 360) % 360) % 360;
export const angleOf = (x: number, z: number) => Math.round((((Math.atan2(z, x) / RAD) % 360) + 360) % 360);

/** Des places d'usage, serrées en face des caméras tant qu'elles tiennent. */
export function spread(n: number): number[] {
  const step = Math.min(50, n > 1 ? 300 / (n - 1) : 0);
  return Array.from({ length: n }, (_, i) => Math.round((214 + (i - (n - 1) / 2) * step + 360) % 360));
}

/** La place d'usage d'une caméra, dans l'ordre : le plan large, puis de part et d'autre. */
export function camSpot(i: number): Spot {
  if (!i) return { x: 2.45, y: 1.55, z: 2.45 };
  const deg = [18, 72, 31, 59, 8, 82, 24, 66][(i - 1) % 8];
  const r = 2.9 + Math.floor((i - 1) / 8) * 0.4;
  return { x: round(Math.cos(deg * RAD) * r), y: 1.4, z: round(Math.sin(deg * RAD) * r) };
}
/** Celle d'un projecteur, dans l'ordre de ceux de son genre. */
export function lampSpot(kind: LampKind, i: number): Spot {
  if (kind === 'tube') return [{ x: -3.05, y: 1.35, z: 2.3 }, { x: 2.6, y: 1.35, z: -3.05 }, { x: -3.05, y: 1.35, z: -2.9 }, { x: -3.05, y: 1.35, z: 0 }][i % 4];
  const deg = kind === 'panel' ? [71, 36, 11, 54, 24, 82][i % 6] : [189, 237, 213, 170, 256][i % 5];
  const r = (kind === 'panel' ? 2.65 : 3) - Math.floor(i / (kind === 'panel' ? 6 : 5)) * 0.4;
  return { x: round(Math.cos(deg * RAD) * r), y: kind === 'panel' ? 2.75 : 2.85, z: round(Math.sin(deg * RAD) * r) };
}
/** Celle d'un écran : au mur, puis sur un pied. */
export const screenSpot = (i: number) =>
  i % 2 ? { x: -2.95, y: 1.32, z: round(0.55 - i * 0.6 + 0.6), turn: 90, tall: true, width: 0.98, stand: true } : { x: round(0.35 - i), y: 1.68, z: -3.3, turn: 0, tall: false, width: 2.7, stand: false };

/** Le genre d'un projecteur d'après son modèle. */
export const lampKind = (model: string): LampKind => (/titan|helios|nyx|tube|astera/i.test(model) ? 'tube' : /\bLS\b|600|PAR|spot|\bL(5|7|10)\b|fresnel/i.test(model) ? 'spot' : 'panel');

/** Ce qu'éclaire un projecteur : une place (« 1 »…), un mur, sinon la table. */
export function aimAt(aim: string, t: TableShape, places: number[], from: Spot): [number, number, number] {
  if (aim === 'left') return [-3.4, 1.2, from.z];
  if (aim === 'back') return [from.x, 1.2, -3.4];
  const at = places[Number(aim) - 1];
  if (at === undefined) return [0, 1, 0];
  const p = around(t, at);
  return [p.x, 1.15, p.z];
}

/** Une lumière d'usage, quand on ne connaît pas ce que donnent les projecteurs. */
export const plain = (l: { id: string; kind: LampKind }[]): Mood => Object.fromEntries(l.map((x) => [x.id, { v: x.kind === 'panel' ? 0.8 : x.kind === 'spot' ? 0.5 : 0.6, c: '#ffe2c4' }]));

export const screenHigh = (s: Pick<ScreenDoc, 'width' | 'tall'>) => (s.tall ? (s.width * 16) / 9 : (s.width * 9) / 16);
export const kindOf = (f: Pick<FixtureDoc, 'shape' | 'model'>): LampKind => f.shape || lampKind(f.model);

/** Chaque caméra, là où elle est ou à sa place d'usage. */
export const placedCams = (s: StudioSet) => s.cameras.map((c, i) => ({ id: c.id, turn: c.turn ?? null, ...(c.h ? { x: c.x, y: c.h, z: c.z } : camSpot(i)) }));
/** Chaque projecteur, de même. */
export function placedLamps(s: StudioSet): Lamp[] {
  const { table: t } = s.set;
  const seen = { panel: 0, spot: 0, tube: 0 };
  const lamp = (id: string, kind: LampKind, f?: FixtureDoc): Lamp => {
    const i = seen[kind]++;
    const at = f?.y ? { x: f.x, y: f.y, z: f.z } : lampSpot(kind, i);
    return { id, kind, ...at, to: aimAt(f?.aim || (kind === 'tube' || f?.y ? '' : String((i % t.places.length) + 1)), t, t.places, at) };
  };
  if (s.lights.kind === 'node' && s.lights.fixtures.length) return s.lights.fixtures.map((f) => lamp(f.id, kindOf(f), f));
  // Ses projecteurs ne sont pas connus : le plateau est éclairé, sans les montrer.
  return (['panel', 'panel', 'panel', 'spot', 'spot', 'tube', 'tube'] as const).map((k, i) => ({ ...lamp(`*${i}`, k), ghost: true }));
}

/** Tout le plateau. `seats` : qui est assis où ; `looks` : qui regarde chaque caméra. */
export function modelOf(s: StudioSet, seats: Seat[], looks: Record<string, string>, url: (file: string) => string): Model {
  const { decor: d, table, screens } = s.set;
  return {
    table: { shape: table.shape, size: table.size, depth: table.depth, turn: table.turn ?? 0 },
    seats,
    cams: placedCams(s).map((c) => ({ id: c.id, x: c.x, z: c.z, h: c.y, to: looks[c.id] ?? '', turn: s.cameras.find((x) => x.id === c.id)?.kind === 'ptz' && looks[c.id] ? null : c.turn })),
    lamps: placedLamps(s),
    screens: screens.map((x) => ({ id: x.id, x: x.x, y: x.y || 1.6, z: x.z, turn: x.turn, w: x.width, h: screenHigh(x), stand: x.stand })),
    decor: d.file ? { url: url(d.file), x: d.x, z: d.z, turn: d.turn } : null,
  };
}
/** Au-dessus de la tête de quelqu'un. */
export function overSeat(t: TableShape, s: Pick<Seat, 'at' | 'remote'>): [number, number, number] {
  const p = around(t, s.at, s.remote ? -0.3 : SIT);
  return [p.x, s.remote ? 1.36 : 1.62, p.z];
}

/** La teinte d'un blanc, pour l'écran. */
export function tint(k: number): string {
  const t = Math.min(200, Math.max(10, k / 100));
  const r = t <= 66 ? 255 : 329.7 * (t - 60) ** -0.1332;
  const g = t <= 66 ? 99.47 * Math.log(t) - 161.12 : 288.12 * (t - 60) ** -0.0755;
  const b = t >= 66 ? 255 : t <= 19 ? 0 : 138.52 * Math.log(t - 10) - 305.04;
  return `#${[r, g, b].map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, '0')).join('')}`;
}
/** La teinte d'une lampe qu'on ne règle pas. */
const LAMP = '#ffedd2';
export const shade = (f: { channels: string[] }, x: Pick<LookDoc, 'color' | 'white'>) => {
  const rgb = f.channels.includes('r');
  return x.color && rgb ? x.color : rgb || f.channels.includes('cct') ? tint(x.white) : LAMP;
};
/** Ce que donne une ambiance ; sans projecteurs connus, une lumière d'usage. */
export function moodOf(s: StudioSet, looks: LookDoc[] | undefined): Mood {
  if (s.lights.kind !== 'node' || !s.lights.fixtures.length || !looks) return plain(placedLamps(s));
  return Object.fromEntries(
    s.lights.fixtures.map((f) => {
      const x = looks.find((y) => y.fixture === f.id);
      return [f.id, x ? { v: x.level / 100, c: shade(f, x) } : { v: 0, c: LAMP }];
    }),
  );
}
