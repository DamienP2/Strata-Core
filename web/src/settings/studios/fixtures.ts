// Le plan d'adressage DMX d'un studio, sans React (testé par `npm test`) : ce que commande chaque canal des
// projecteurs connus, où il reste de la place, et ce que donne un projecteur dans une ambiance.
//
// Les canaux ARRI, Aputure, Astera et ETC : la notice de chacun, et l'Open Fixture Library (MIT).
import type { Fixture, Lights, Look } from './model';

export interface Model {
  name: string;
  channels: string[];
  /** Les kelvins de son canal `cct`, à 0 et à 255. */
  white?: [number, number];
}
const m = (name: string, channels: string, white?: [number, number]): Model => ({ name, channels: channels.split(' '), white });
export const CUSTOM = 'custom';
/** Par marque ; '' : les modes que beaucoup de projecteurs ont. */
export const MODELS: Record<string, Model[]> = {
  '': [
    m('Dimmer', 'dim'),
    m('Adjustable white', 'dim cct', [2700, 6500]),
    m('Adjustable white, green-magenta', 'dim cct gm', [2700, 6500]),
    m('RGB', 'r g b'),
    m('Dimmer and RGB', 'dim r g b'),
    m('RGBW', 'r g b w'),
    m('Dimmer and RGBW', 'dim r g b w'),
  ],
  ARRI: [
    m('ARRI SkyPanel (mode 2, CCT)', 'dim cct gm 0 0 0 0', [2800, 10000]),
    m('ARRI SkyPanel (mode 1, CCT & RGBW)', 'dim cct gm x r g b w 0 0 0 0', [2800, 10000]),
    m('ARRI L5 / L7 / L10-C (mode 2, CCT)', 'dim cct gm', [2800, 10000]),
    m('ARRI L5 / L7 / L10-C (mode 1, CCT & RGBW)', 'dim cct gm x r g b w', [2800, 10000]),
  ],
  Aputure: [m('Aputure LS 600x Pro', 'dim cct', [2700, 6500]), m('Aputure Nova P300c (CCT)', 'dim cct gm', [2000, 10000]), m('Aputure Nova P300c (CCT & RGB)', 'dim cct gm x r g b', [2000, 10000])],
  Astera: [m('Astera Titan / Helios / Nyx (Dim RGB)', 'dim r g b'), m('Astera Titan / Helios / Nyx (Dim RGBW)', 'dim r g b w')],
  ETC: [m('ETC ColorSource PAR / Spot', 'dim r g b 0')],
};
export const modelOf = (name: string) => Object.values(MODELS).flat().find((x) => x.name === name);

/** La couleur proposée, et la teinte d'une lampe qu'on ne règle pas. */
export const COLOR = '#5f6dff';
const LAMP = '#ffedd2';

const has = (f: Fixture, c: string) => f.channels.includes(c);
export const canWhite = (f: Fixture) => has(f, 'cct') || has(f, 'r');
export const canColor = (f: Fixture) => has(f, 'r');
/** Ses kelvins, du plus chaud au plus froid. */
export const range = (f: Fixture): [number, number] => (has(f, 'cct') ? [Math.min(...f.white), Math.max(...f.white)] : [2700, 10000]);

export const last = (f: Fixture) => f.address + f.channels.length - 1;
const clash = (a: Fixture, b: Fixture) => a.id !== b.id && a.universe === b.universe && a.address <= last(b) && b.address <= last(a);
/** Ce qui ne va pas dans l'adresse d'un projecteur : il sort de l'univers, ou en chevauche un autre. */
export const misplaced = (f: Fixture, l: Fixture[]) => f.address < 1 || last(f) > 512 || f.universe < 1 || f.universe > 63999 || l.some((x) => clash(f, x));

/** La première place libre d'un univers pour ce nombre de canaux (0 : il n'y en a plus). */
export function room(l: Fixture[], universe: number, size: number): number {
  let at = 1;
  for (const f of l.filter((x) => x.universe === universe).sort((a, b) => a.address - b.address)) {
    if (f.address - at >= size) break;
    at = Math.max(at, last(f) + 1);
  }
  return at + size - 1 <= 512 ? at : 0;
}

/** Les morceaux d'un projecteur sur une grille de `cols` colonnes : ligne, colonne, longueur. */
export function pieces(f: Fixture, cols: number): { row: number; col: number; n: number }[] {
  const out = [];
  for (let at = f.address - 1, end = Math.min(last(f), 512); at >= 0 && at < end; ) {
    const col = at % cols;
    const n = Math.min(cols - col, end - at);
    out.push({ row: Math.floor(at / cols), col, n });
    at += n;
  }
  return out;
}

export const lookOf = (l: Look[], f: Fixture): Look => l.find((x) => x.fixture === f.id) ?? { fixture: f.id, level: 0, white: Math.min(range(f)[1], Math.max(range(f)[0], 4300)), color: canColor(f) && !has(f, 'cct') ? COLOR : '' };

/** La teinte d'un blanc, pour l'écran. */
export function tint(k: number): string {
  const t = Math.min(200, Math.max(10, k / 100));
  const r = t <= 66 ? 255 : 329.7 * (t - 60) ** -0.1332;
  const g = t <= 66 ? 99.47 * Math.log(t) - 161.12 : 288.12 * (t - 60) ** -0.0755;
  const b = t >= 66 ? 255 : t <= 19 ? 0 : 138.52 * Math.log(t - 10) - 305.04;
  return `#${[r, g, b].map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, '0')).join('')}`;
}
export const shade = (f: Fixture, x: Look) => (x.color && canColor(f) ? x.color : canWhite(f) ? tint(x.white) : LAMP);

export const universes = (l: Fixture[], also: number) => [...new Set([...l.map((f) => f.universe), also])].filter((n) => n > 0).sort((a, b) => a - b);

/** Des lumières vides, à leurs valeurs d'usage. */
export const noLights = (): Lights => ({ kind: '', address: '', port: 0, protocol: 'sacn', multicast: false, priority: 90, fixtures: [], off: '', scenes: [] });
