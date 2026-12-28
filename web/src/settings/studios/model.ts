// Les studios (réglages du plugin), sans React (testé par `npm test`) : le document de la page (les studios du
// Core, avec la source de chaque caméra et la sortie de l'écran de retour, qui sont des liens du
// Routage) et ce qu'« Enregistrer » envoie.
import type { Graph, LinkBody } from '../routing/model';

export type CamKind = 'ptz' | 'fixed';
export type ControlKind = 'tablet' | 'touch' | 'deck';

export interface Camera {
  id: string;
  kind: CamKind;
  name: string;
  /** Où la commander (motorisée). */
  address: string;
}
export interface Control {
  id: string;
  kind: ControlKind;
  name: string;
  /** Le poste déclaré (tablette, écran tactile). */
  station: string;
  /** L'adresse d'un Stream Deck. */
  address: string;
}
/** Un studio, tel que le Core le garde. */
export interface Studio {
  id: string;
  number: number;
  name: string;
  cameras: Camera[];
  controls: Control[];
  screen: 'web' | 'output';
}
export interface CameraDoc extends Camera {
  /** Le port du Routage qui l'alimente ('' : rien). */
  source: string;
}
export interface StudioDoc extends Omit<Studio, 'cameras'> {
  cameras: CameraDoc[];
  /** La sortie du serveur qui prend l'écran de retour (`d:<id>`, '' : aucune). */
  output: string;
}
export interface StudiosDoc {
  studios: StudioDoc[];
}

/** Ce que rend `GET /api/studios` ; `app` : le plugin qui les fait tourner. */
export interface StudiosState {
  studios: Studio[];
  app: string | null;
}

/** Ce qui est branché (`GET /api/studios/live`). */
export interface Live {
  studios: Record<string, { cameras?: Record<string, Plug>; controls?: Record<string, Plug>; screen?: { online?: boolean; url?: string } }>;
}
export interface Plug {
  online: boolean;
  error?: string;
  /** « Sony FR7 », « 15 touches ». */
  detail?: string;
}

/** Le port de l'entrée d'une caméra. */
export const camPort = (app: string, cam: string) => `i:${app}/${cam}`;

/** Le canal de l'écran de retour d'un studio. */
export function screenPort(g: Graph, app: string, studio: string): string {
  const n = g.nodes.find((x) => x.type === 'plugin' && x.plugin === app && x.block === studio);
  return (n?.type === 'plugin' && n.outputs.find((o) => /(^|\.)screen$/.test(o.id))?.port) || '';
}

export function docOf(s: StudiosState, g: Graph): StudiosDoc {
  const app = s.app ?? '';
  const from = (to: string) => g.links.find((l) => l.to === to && l.kind !== 'reader')?.from ?? '';
  return {
    studios: s.studios.map((x) => {
      const out = screenPort(g, app, x.id);
      return {
        ...x,
        cameras: x.cameras.map((c) => ({ ...c, source: from(camPort(app, c.id)) })),
        output: (out && g.links.find((l) => l.from === out && l.to.startsWith('d:'))?.to) || '',
      };
    }),
  };
}

/** Ce que le Core garde d'un studio de la page. */
export const bodyOf = (d: StudiosDoc): Studio[] =>
  d.studios.map(({ output: _o, cameras, ...x }) => ({ ...x, name: x.name.trim(), cameras: cameras.map(({ source: _s, ...c }) => ({ ...c, name: c.name.trim() })) }));

/** Ce qui manque avant d'enregistrer (null : rien). */
export function wrong(d: StudiosDoc): 'number' | 'numbers' | 'name' | 'names' | null {
  const l = d.studios;
  if (l.some((x) => !Number.isInteger(x.number) || x.number < 1 || x.number > 999)) return 'number';
  if (new Set(l.map((x) => x.number)).size !== l.length) return 'numbers';
  if (l.some((x) => !x.name.trim() || [...x.cameras, ...x.controls].some((c) => !c.name.trim()))) return 'name';
  if (new Set(l.map((x) => x.name.trim().toLowerCase())).size !== l.length) return 'names';
  return null;
}

/** Les liens du Routage à faire ensuite : la source de chaque caméra, la sortie de l'écran de retour. */
export function linksOf(next: StudiosDoc, base: StudiosDoc, app: string, screen: (studio: string) => string): LinkBody[] {
  const out: LinkBody[] = [];
  const was = new Map(base.studios.flatMap((x) => x.cameras.map((c) => [c.id, c.source] as const)));
  for (const x of next.studios) {
    for (const c of x.cameras) if (c.source !== (was.get(c.id) ?? '')) out.push({ to: camPort(app, c.id), from: c.source });
    const old = base.studios.find((y) => y.id === x.id)?.output ?? '';
    const now = x.screen === 'output' ? x.output : '';
    if (old === now) continue;
    if (old) out.push({ to: old, from: '' });
    if (now) out.push({ to: now, from: screen(x.id) });
  }
  return out;
}

/** Une clé neuve : `s-…`, `c-…`, `d-…`. */
export const newId = (p: string) => `${p}-${Array.from(crypto.getRandomValues(new Uint8Array(6)), (b) => b.toString(16).padStart(2, '0')).join('')}`;

/** Le premier numéro libre. */
export function freeNumber(d: StudiosDoc): number {
  let n = 1;
  while (d.studios.some((x) => x.number === n)) n++;
  return n;
}
