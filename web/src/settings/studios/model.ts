// Les studios (réglages du plugin), sans React (testé par `npm test`) : le document de la page (les studios du
// Core, avec la source de chaque caméra et la sortie de l'écran de contrôle, qui sont des liens du
// Routage) et ce qu'« Enregistrer » envoie.
import type { Graph, LinkBody } from '../routing/model';
import { misplaced } from './fixtures.ts';
import type { FixtureDoc, Net, SetDoc } from './plateau/set';

export type CamKind = 'ptz' | 'fixed';
export type ControlKind = 'tablet' | 'touch' | 'deck';

export interface Camera {
  id: string;
  kind: CamKind;
  name: string;
  /** Où la commander (motorisée), et le port de VISCA (0 : 52381). */
  address: string;
  port: number;
  /** Son compte. Le mot de passe gardé revient masqué. */
  user: string;
  password: string;
  /** Où elle est sur le plateau ; `h` 0 : pas placée. */
  x: number;
  z: number;
  h: number;
  /** Orientée à la main (degrés, 0 : le public) ; null : vers sa place. */
  turn?: number | null;
}
/** Une entrée du mélangeur : une caméra (son id), une autre source du studio (`in:<son entrée>`), `studio`, `mics`,
 * `call:<n>`. */
export interface MixerPlug {
  n: number;
  key: string;
  what: string;
}
export interface Mixer {
  kind: '' | 'vmix' | 'atem';
  address: string;
  inputs: MixerPlug[];
}
export interface Recorder {
  id: string;
  /** `air` : une voie de Strata Air ; `mixer` : l'enregistrement du mélangeur lui-même. */
  kind: 'air' | 'hyperdeck' | 'mixer';
  name: string;
  /** La voie d'Air, et son profil ('' : le sien). */
  channel: string;
  profile: string;
  address: string;
  user: string;
  password: string;
  /** `pgm`, `clean`, une caméra ; `iso` : toutes les entrées du mélangeur. */
  records: string;
  /** La sortie AUX de l'ATEM qui l'alimente (0 : son câble ne change pas). */
  aux: number;
}
/** Un player ; son image arrive par l'entrée (`lines`) qui porte son identifiant. */
export interface Player {
  id: string;
  kind: 'air' | 'hyperdeck' | 'vmix';
  name: string;
  channel: string;
  address: string;
  user: string;
  password: string;
}
/** Un serveur de fichiers, et ce que le studio y fait. */
export interface Depot {
  server: string;
  read: boolean;
  write: boolean;
  dir: string;
}
/** Les habillages de Graphics que le studio peut prendre : tous, ou ces modèles, dans ces zones. */
export interface Dress {
  all: boolean;
  templates: string[];
  every: boolean;
  layers: string[];
}
export interface Ai {
  on: boolean;
  direct: boolean;
  speech: boolean;
  chapters: boolean;
  questions: boolean;
  provider: string;
  model: string;
  mcp: string[];
  /** Un assistant de l'extérieur lit le studio, avec cette clé. */
  open: boolean;
  key: string;
}
export type What = 'pgm' | 'mp3' | 'clean' | 'cams' | 'mics' | 'vertical';
export interface Store {
  server: string;
  dir: string;
  records: What[];
  servers: Depot[];
  verify: boolean;
  /** En jours (0 : toujours) : les rushes, le reste. */
  rushes: number;
  films: number;
}
export interface Scene {
  id: string;
  name: string;
  /** La séquence de grandMA3, ou le playback de CueCore. */
  sequence: number;
  cue: string;
  /** Avec un node : le fondu (ms), et ce que donne chaque projecteur (absent : éteint). */
  fade: number;
  looks: Look[];
}
export interface Look {
  fixture: string;
  /** 0 à 100. */
  level: number;
  /** En kelvins. */
  white: number;
  /** « #rrggbb » ; '' : du blanc. */
  color: string;
}
/** Un projecteur du plan d'adressage. */
export interface Fixture extends FixtureDoc {
  name: string;
  universe: number;
  address: number;
  /** `channels` : ce que commande chacun de ses canaux (`dim`, `cct`, `gm`, `x`, `r`, `g`, `b`, `w`, ou une valeur
   *  fixe) ; les kelvins de `cct`, à 0 et à 255. */
  white: [number, number];
}
export interface Lights {
  kind: '' | 'ma3' | 'node' | 'cuecore';
  address: string;
  port: number;
  protocol: '' | 'sacn' | 'artnet';
  multicast: boolean;
  priority: number;
  fixtures: Fixture[];
  /** Pour éteindre : une commande de grandMA3 ; `all` : tous les playbacks de CueCore. */
  off: string;
  scenes: Scene[];
}
/** Ce que fait chaque appareil à l'allumage ou à la fin ('' : rien). */
export interface Moment {
  lights: string;
  cameras: string;
  mixer: string;
  mics: string;
  recorders: string;
  players: string;
  screen: string;
  walls: string;
}
export interface Power {
  on: Moment;
  off: Moment;
  auto: boolean;
  minutes: number;
}
/** Une entrée prévue en plus des caméras. */
export type LineKind = 'audio' | 'call' | 'graphics' | 'player' | 'other';
export interface Line {
  id: string;
  kind: LineKind;
  name: string;
  /** Du son : les voies dont le studio se sert (0 : toutes). */
  first: number;
  last: number;
}
/** Le micro d'une place ('' : aucun ; voie 0 : toutes). */
export interface Mic {
  input: string;
  channel: number;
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
  /** null : un plugin d'avant garde ses entrées lui-même. */
  lines: Line[] | null;
  /** Le micro de chaque place, dans l'ordre. */
  mics: Mic[];
  controls: Control[];
  screen: 'web' | 'output';
  /** Avant la 0.5.233, gardé pour un plugin pas encore à jour. */
  computer?: boolean;
  mixer: Mixer;
  store: Store;
  recorders: Recorder[];
  players: Player[];
  /** La commande de l'écran de contrôle par le réseau. */
  back: Net;
  dress: Dress;
  ai: Ai;
  lights: Lights;
  power: Power;
  set: SetDoc;
}
/** Ce qui arrive au studio en plus de ses caméras et de ses sources : les retours du mélangeur. */
export const EXTRAS = ['mpgm', 'mclean'] as const;
export type Extra = (typeof EXTRAS)[number];
export interface CameraDoc extends Camera {
  /** Le port du Routage qui l'alimente ('' : rien). */
  source: string;
}
export interface LineDoc extends Line {
  source: string;
}
export interface StudioDoc extends Omit<Studio, 'cameras' | 'lines'> {
  cameras: CameraDoc[];
  lines: LineDoc[] | null;
  /** La sortie du serveur qui prend l'écran de contrôle (`d:<id>`, '' : aucune). */
  output: string;
  /** La source de chacun ('' : rien). */
  extra: Record<Extra, string>;
  /** Ce que le studio envoie : la destination (ou l'entrée de Strata Call) → son canal. */
  sends: Record<string, string>;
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
  studios: Record<
    string,
    {
      cameras?: Record<string, Plug>;
      controls?: Record<string, Plug>;
      recorders?: Record<string, Plug & { auth?: boolean }>;
      mixer?: Plug & { inputs?: { n: number; key?: string; name: string; sound?: boolean }[]; macros?: { n: number; name: string }[] };
      lights?: Plug;
      screen?: { online?: boolean; url?: string };
      /** La page de la tablette. */
      page?: { online?: boolean; url?: string };
      desk?: { online?: boolean; url?: string };
    }
  >;
}
export interface Plug {
  online: boolean;
  error?: string;
  /** « Sony FR7 », « 15 touches ». */
  detail?: string;
}

/** Le port de l'entrée d'une caméra. */
export const camPort = (app: string, cam: string) => `i:${app}/${cam}`;

const HOME = 'studio';
/** Le port d'un canal du studio : `pgm`, `clean`, `set-…`. */
export const chanPort = (app: string, studio: string, ch: string) => `o:${app}/ch:${studio === HOME ? '' : `${studio}.`}${ch}`;
/** Le port d'un retour du mélangeur. */
export const extraPort = (app: string, studio: string, k: Extra) => camPort(app, studio === HOME ? k : `${studio}-${k}`);
/** Le studio a ces entrées. */
const has = (x: Studio | StudioDoc) => !!x.mixer.kind;

export const noDecor = (): SetDoc['decor'] => ({ file: '', name: '', size: 0, x: 0, z: 0, turn: 0 });
export const noNet = (): Net => ({ on: false, brand: '', address: '', key: '', input: '' });
export const noAi = (): Ai => ({ on: true, direct: true, speech: true, chapters: false, questions: false, provider: '', model: '', mcp: [], open: false, key: '' });
/** Un studio neuf. */
export const blank = (id: string, number: number, name: string): StudioDoc => ({
  id,
  number,
  name,
  cameras: [],
  lines: [],
  mics: [],
  controls: [],
  screen: 'web',
  mixer: { kind: '', address: '', inputs: [] },
  store: { server: '', dir: '', records: ['pgm', 'mp3', 'clean', 'cams', 'mics'], servers: [], verify: true, rushes: 0, films: 0 },
  recorders: [],
  players: [],
  back: noNet(),
  dress: { all: true, templates: [], every: true, layers: [] },
  ai: noAi(),
  lights: { kind: '', address: '', port: 0, protocol: '', multicast: false, priority: 0, fixtures: [], off: '', scenes: [] },
  power: {
    on: { lights: 'show', cameras: 'on', mixer: '', mics: 'open', recorders: 'check', players: 'cue', screen: 'on', walls: 'on' },
    off: { lights: 'off', cameras: 'standby', mixer: '', mics: 'cut', recorders: 'copy', players: 'stop', screen: 'off', walls: 'off' },
    auto: true,
    minutes: 30,
  },
  set: { decor: noDecor(), table: { shape: 'round', size: 2.36, depth: 1.2, places: [139, 189, 239, 289], host: 0 }, screens: [] },
  output: '',
  extra: { mpgm: '', mclean: '' },
  sends: {},
});

/** Donne cette place à une entrée du mélangeur : ce qu'elle porte n'est plus ailleurs, sauf les micros. */
export function carry(m: Mixer, n: number, key: string, what: string) {
  m.inputs = m.inputs.filter((p) => p.n !== n && (what === 'mics' || p.what !== what));
  if (what) m.inputs.push({ n, key, what });
  m.inputs.sort((a, b) => a.n - b.n);
}

/** Le canal de l'écran de contrôle d'un studio. */
export function screenPort(g: Graph, app: string, studio: string): string {
  const n = g.nodes.find((x) => x.type === 'plugin' && x.plugin === app && x.block === studio);
  return (n?.type === 'plugin' && n.outputs.find((o) => /(^|\.)screen$/.test(o.id))?.port) || '';
}

/** Les autres sources reliées à un studio : ni ses caméras, ni les retours de son mélangeur, ni un invité de Call, ni
 * l'habillage. */
export function othersOf(g: Graph, app: string, s: StudioDoc): { id: string; name: string }[] {
  if (s.lines) return linesOf(s, 'other').map(({ id, name }) => ({ id, name }));
  const n = g.nodes.find((x) => x.type === 'plugin' && x.plugin === app && x.block === s.id);
  if (n?.type !== 'plugin') return [];
  const own = new Set([...s.cameras.map((c) => camPort(app, c.id)), ...EXTRAS.map((k) => extraPort(app, s.id, k))]);
  return n.inputs.flatMap((i) => {
    const from = !i.add && !own.has(i.port) && g.links.find((l) => l.to === i.port && l.kind !== 'reader')?.from;
    if (!from || /^o:(call|graphics)\//.test(from)) return [];
    const src = g.nodes.find((x) => x.id === from);
    return src?.type === 'source' && src.audioOnly ? [] : [{ id: i.port.slice(camPort(app, '').length), name: i.name }];
  });
}

/** Les canaux d'un studio dans le Routage. */
export function outsOf(g: Graph, app: string, studio: string): { port: string; id: string; name: string; audio: boolean }[] {
  const n = g.nodes.find((x) => x.type === 'plugin' && x.plugin === app && x.block === studio);
  return n?.type === 'plugin' ? n.outputs.map((o) => ({ port: o.port, id: o.id.replace(/^.*\./, ''), name: o.name, audio: o.kind === 'channel' && !!o.audio })) : [];
}
/** Ce que chaque canal du studio alimente ; l'écran de contrôle a sa sortie à lui (`output`), un recorder d'Air suit son réglage. */
function sendsOf(g: Graph, app: string, studio: string): Record<string, string> {
  const own = new Set(outsOf(g, app, studio).filter((o) => o.id !== 'screen').map((o) => o.port));
  return Object.fromEntries(g.links.filter((l) => own.has(l.from) && l.kind !== 'reader' && (l.to.startsWith('d:') || l.to.startsWith('i:call/'))).map((l) => [l.to, l.from]));
}

export function docOf(s: StudiosState, g: Graph): StudiosDoc {
  const app = s.app ?? '';
  const from = (to: string) => g.links.find((l) => l.to === to && l.kind !== 'reader')?.from ?? '';
  return {
    studios: s.studios.map((x) => {
      const out = screenPort(g, app, x.id);
      return {
        ...x,
        // Un Core d'avant ces réglages.
        players: x.players ?? [],
        back: x.back ?? noNet(),
        dress: x.dress ?? { all: true, templates: [], every: true, layers: [] },
        ai: x.ai ?? noAi(),
        sends: sendsOf(g, app, x.id),
        cameras: x.cameras.map((c) => ({ ...c, source: from(camPort(app, c.id)) })),
        lines: x.lines?.map((l) => ({ ...l, source: from(camPort(app, l.id)) })) ?? null,
        mics: x.mics ?? [],
        // L'ordinateur d'avant est l'entrée `pc`, une source comme une autre.
        mixer: { ...x.mixer, inputs: x.mixer.inputs.map((p) => (p.what === 'pc' ? { ...p, what: `in:${x.id === HOME ? '' : `${x.id}-`}pc` } : p)) },
        extra: Object.fromEntries(EXTRAS.map((k) => [k, has(x) ? from(extraPort(app, x.id, k)) : ''])) as Record<Extra, string>,
        output: (out && g.links.find((l) => l.from === out && l.to.startsWith('d:'))?.to) || '',
      };
    }),
  };
}

/** Ce que le Core garde d'un studio de la page. */
export const bodyOf = (d: StudiosDoc): Studio[] =>
  d.studios.map(({ output: _o, extra: _e, sends: _d, cameras, lines, ...x }) => ({
    ...x,
    name: x.name.trim(),
    cameras: cameras.map(({ source: _s, ...c }) => ({ ...c, name: c.name.trim() })),
    lines: lines?.map(({ source: _s, ...l }) => ({ ...l, name: l.name.trim() })) ?? null,
  }));

// ---------- L'équipement ----------

export type Gear = 'cameras' | 'audio' | 'call' | 'graphics' | 'player' | 'other' | 'screens' | 'recorders';
export const LINE_NAME: Record<LineKind, string> = { audio: 'Audio input {n}', call: 'Call {n}', graphics: 'Graphics {n}', player: 'Player {n}', other: 'Source {n}' };
/** Au plus, de chaque. */
export const MOST: Record<Gear, number> = { cameras: 32, audio: 16, call: 8, graphics: 8, player: 8, other: 12, screens: 8, recorders: 8 };

export const linesOf = (s: StudioDoc, k: LineKind) => (s.lines ?? []).filter((l) => l.kind === k);

export function countOf(s: StudioDoc, k: Gear): number {
  if (k === 'cameras' || k === 'recorders') return s[k].length;
  return k === 'screens' ? s.set.screens.length : linesOf(s, k).length;
}

/** Ce qu'on perdrait en retirant le dernier (null : il n'a rien de réglé). `usual` : son nom de départ. */
export function losing(s: StudioDoc, k: Gear, usual: (n: number) => string): string | null {
  const n = countOf(s, k);
  if (k === 'cameras') {
    const c = s.cameras[n - 1];
    return c && (c.source || c.address || c.h || c.name !== usual(n)) ? c.name : null;
  }
  if (k === 'screens') return s.set.screens[n - 1]?.name ?? null;
  if (k === 'recorders') {
    const r = s.recorders[n - 1];
    return r && (r.address || r.channel || r.kind === 'mixer' || r.name !== usual(n)) ? r.name : null;
  }
  if (k === 'player') {
    const p = s.players[n - 1];
    return p && (p.address || p.channel || p.name !== usual(n)) ? p.name : null;
  }
  const l = linesOf(s, k)[n - 1];
  return l && (l.source || l.name !== usual(n) || s.mics.some((m) => m.input === l.id)) ? l.name : null;
}

/** Une entrée s'en va : les micros des places qui y étaient n'en ont plus. */
export function dropMics(s: StudioDoc) {
  const has = (id: string) => s.cameras.some((c) => c.id === id) || !!s.lines?.some((l) => l.id === id);
  s.mics = s.mics.slice(0, s.set.table.places.length).map((m) => (has(m.input) ? m : { input: '', channel: 0 }));
}

export function setMic(s: StudioDoc, seat: number, m: Mic) {
  while (s.mics.length <= seat) s.mics.push({ input: '', channel: 0 });
  s.mics[seat] = m;
}

/** Les voies d'une entrée son qu'on peut choisir ; `most` : ce qu'elle porte (0 : on ne sait pas). */
export function ranges(most: number): [number, number][] {
  const n = most || 16;
  const by = (size: number) => Array.from({ length: Math.floor(n / size) }, (_, i): [number, number] => [i * size + 1, (i + 1) * size]);
  return [...by(8), ...by(4), ...by(2), ...by(1)];
}
/** Les voies dont un micro peut se servir. */
export const voices = (l: Pick<Line, 'first' | 'last'>, most: number): number[] => {
  const [a, b] = l.first ? [l.first, l.last] : [1, most || 16];
  return Array.from({ length: b - a + 1 }, (_, i) => a + i);
};

/** Le canal de Strata Call derrière ce port (`o:call/ch:2` : « 2 »). */
export const callOf = (port: string | undefined) => /^o:call\/ch:([^/]+)$/.exec(port ?? '')?.[1] ?? '';

// ---------- Les onglets ----------

export type StudioTab = 'reglages' | 'cameras' | 'calls' | 'graphics' | 'players' | 'recorders' | 'audio' | 'melangeur' | 'ecrans' | 'plateau' | 'lumieres' | 'stockage' | 'ia';
/** Le player n'a pas encore de quoi jouer ; l'enregistreur, de quoi enregistrer. */
export const bareDevice = (d: { kind: string; channel: string; address: string }) => (d.kind === 'air' ? !d.channel : d.kind !== 'mixer' && !d.address);
/** Ce qui est prévu dans chaque onglet et pas encore branché. */
export function todo(s: StudioDoc): Partial<Record<StudioTab, number>> {
  const bare = (l: { source: string }[]) => l.filter((x) => !x.source).length;
  return {
    cameras: bare(s.cameras) + bare(linesOf(s, 'other')),
    calls: bare(linesOf(s, 'call')),
    graphics: bare(linesOf(s, 'graphics')),
    players: s.players.filter((p) => bareDevice(p) || !(linesOf(s, 'player').find((l) => l.id === p.id)?.source || s.mixer.inputs.some((x) => x.what === `deck:${p.id}`))).length,
    recorders: s.recorders.filter(bareDevice).length,
    audio: bare(linesOf(s, 'audio')),
  };
}
export const unlinked = (s: StudioDoc) => Object.values(todo(s)).reduce((a, b) => a + b, 0);

/** Un player arrive ou s'en va avec l'entrée où arrive son image. */
export function addPlayer(s: StudioDoc, name: string) {
  const id = newId('p');
  s.players.push({ id, kind: 'air', name, channel: '', address: '', user: '', password: '' });
  s.lines = [...(s.lines ?? []), { id, kind: 'player', name, first: 0, last: 0, source: '' }];
}
export function dropPlayer(s: StudioDoc) {
  const p = s.players.pop();
  s.lines = (s.lines ?? []).filter((l) => l.id !== p?.id);
  s.mixer.inputs = s.mixer.inputs.filter((x) => x.what !== `deck:${p?.id}`);
}
/** Ses réglages, et son entrée : le même nom ; une voie d'Air donne aussi l'image. */
export function setPlayer(s: StudioDoc, id: string, fn: (p: Player) => void) {
  const p = s.players.find((x) => x.id === id);
  const l = s.lines?.find((x) => x.id === id);
  if (!p) return;
  const was = `${p.kind} ${p.channel}`;
  fn(p);
  if (!l) return;
  if (p.name.trim()) l.name = p.name;
  if (p.kind === 'air' && was !== `${p.kind} ${p.channel}`) l.source = p.channel ? `o:air/ch:${p.channel}` : '';
  if (p.kind !== 'air' && l.source.startsWith('o:air/')) l.source = '';
}

/** Ce qui manque avant d'enregistrer (null : rien). */
export function wrong(d: StudiosDoc): 'number' | 'numbers' | 'name' | 'names' | 'channels' | 'cue' | null {
  const l = d.studios;
  if (l.some((x) => !Number.isInteger(x.number) || x.number < 1 || x.number > 999)) return 'number';
  if (new Set(l.map((x) => x.number)).size !== l.length) return 'numbers';
  if (l.some((x) => !x.name.trim() || [...x.cameras, ...(x.lines ?? []), ...x.controls, ...x.recorders, ...x.players, ...x.lights.fixtures, ...x.lights.scenes, ...x.set.screens].some((c) => !c.name.trim()))) return 'name';
  if (new Set(l.map((x) => x.name.trim().toLowerCase())).size !== l.length) return 'names';
  if (l.some((x) => x.lights.kind === 'node' && x.lights.fixtures.some((f) => misplaced(f, x.lights.fixtures)))) return 'channels';
  if (l.some((x) => ['ma3', 'cuecore'].includes(x.lights.kind) && x.lights.scenes.some((c) => !c.cue || !c.sequence))) return 'cue';
  return null;
}

/** Ce qu'enregistre un recorder du studio, dans le Routage. */
const taped = (x: StudioDoc | undefined, r: Recorder, app: string) => (r.records === 'pgm' || r.records === 'clean' ? chanPort(app, x?.id ?? '', r.records) : (x?.cameras.find((c) => c.id === r.records)?.source ?? ''));
/** Les voies d'Air qui enregistrent et que rien n'alimente (une source coupée puis revenue, un lien refusé). */
export const idleTapes = (d: StudiosDoc, g: Graph, app: string): LinkBody[] =>
  d.studios.flatMap((x) => x.recorders.filter((r) => r.kind === 'air' && r.channel && !g.links.some((l) => l.to === `i:air/${r.channel}`)).map((r) => ({ to: `i:air/${r.channel}`, from: taped(x, r, app) }))).filter((l) => l.from);

/** Les liens du Routage à faire ensuite : la source de chaque caméra, la sortie de l'écran de contrôle. */
export function linksOf(next: StudiosDoc, base: StudiosDoc, app: string, screen: (studio: string) => string): LinkBody[] {
  const out: LinkBody[] = [];
  const inputs = (x: StudioDoc) => [...x.cameras, ...(x.lines ?? [])];
  const was = new Map(base.studios.flatMap((x) => inputs(x).map((c) => [c.id, c.source] as const)));
  for (const x of next.studios) {
    for (const c of inputs(x)) if (c.source !== (was.get(c.id) ?? '')) out.push({ to: camPort(app, c.id), from: c.source });
    const before = base.studios.find((y) => y.id === x.id);
    for (const k of EXTRAS) if (has(x) && x.extra[k] !== (before?.extra[k] ?? '')) out.push({ to: extraPort(app, x.id, k), from: x.extra[k] });
    // Ce qu'il envoie, et ce que reçoivent ses recorders d'Air.
    const had = before?.sends ?? {};
    for (const to of new Set([...Object.keys(had), ...Object.keys(x.sends)])) if ((x.sends[to] ?? '') !== (had[to] ?? '')) out.push({ to, from: x.sends[to] ?? '' });
    for (const r of x.recorders.filter((y) => y.kind === 'air' && y.channel)) {
      const o = before?.recorders.find((y) => y.id === r.id && y.kind === 'air' && y.channel === r.channel);
      const from = taped(x, r, app);
      if (from && (!o || taped(before, o, app) !== from)) out.push({ to: `i:air/${r.channel}`, from });
    }
    const old = before?.output ?? '';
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
