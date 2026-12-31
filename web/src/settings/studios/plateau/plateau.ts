// Le plateau d'un studio en trois dimensions (three.js) : la table, les personnes, les caméras, les projecteurs, les
// écrans, dans le décor d'usage ou dans un fichier GLB. `set` donne ce qu'il y a, `light` ce que donnent les
// projecteurs, `show` ce qui se passe ; la page y lit où tombe un point (`px`) et ce qui est sous le doigt (`hit`).
import * as T from 'three';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import { RoundedBoxGeometry } from 'three/examples/jsm/geometries/RoundedBoxGeometry.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { around, radioEdge, radioHole, SIT, type LampKind, type Mood, type TableShape } from './set';

export interface Seat {
  id: string;
  at: number;
  /** L'apparence : le haut, les cheveux, la peau (des rangs), les cheveux longs. */
  look: [number, number, number, number];
  remote?: boolean;
  empty?: boolean;
}
export interface Cam {
  id: string;
  x: number;
  z: number;
  h: number;
  /** La personne qu'elle regarde ('' : tout le monde). */
  to: string;
  /** Orientée à la main (degrés, 0 : le public) ; null : vers `to`. */
  turn?: number | null;
}
export interface Lamp {
  id: string;
  kind: LampKind;
  x: number;
  y: number;
  z: number;
  to: [number, number, number];
  /** Il éclaire, mais ne se voit pas. */
  ghost?: boolean;
}
export interface Screen {
  id: string;
  x: number;
  y: number;
  z: number;
  turn: number;
  w: number;
  h: number;
  stand: boolean;
}
export interface Decor {
  url: string;
  x: number;
  z: number;
  turn: number;
}
export interface Model {
  table: TableShape;
  seats: Seat[];
  cams: Cam[];
  lamps: Lamp[];
  screens: Screen[];
  decor: Decor | null;
}
/** D'où on regarde ; `size` : la hauteur vue, pour le décor d'usage (un plus grand se voit de plus loin). */
export interface View {
  turn: number;
  tilt: number;
  size: number;
  cx: number;
  cy: number;
}
export interface State {
  /** La personne choisie, celle qui parle, la caméra à l'antenne. */
  focus?: string;
  talks?: string[];
  air?: string;
  /** Ce qui est choisi : un projecteur, un écran, une caméra. */
  pick?: string;
  screen?: string;
  cam?: string;
  /** La caméra choisie montre son champ, et la poignée qui la tourne. */
  grip?: boolean;
  beams?: boolean;
  /** Faux : le gril et ses projecteurs ne se voient pas. */
  lamps?: boolean;
}
export type Hit = { kind: 'lamp' | 'seat' | 'screen' | 'cam' | 'turn'; id: string };

export const CLOTHS = ['#8c2a43', '#2c4a72', '#5b3f8f', '#2f7d68', '#a35a2a', '#3a3f52', '#c9ccd8', '#1b1e29'];
export const HAIRS = ['#1d1613', '#3b2219', '#7b5128', '#c79a5b', '#8f3f22', '#b9bcc6'];
export const SKINS = ['#f0c6a8', '#d9a27d', '#b67b55', '#8a5637', '#5c3825'];

const V = (x: number, y: number, z: number) => new T.Vector3(x, y, z);
const mat = (color: string, rough = 0.75, metal = 0) => new T.MeshStandardMaterial({ color, roughness: rough, metalness: metal });
const M = {
  dark: mat('#15171f', 0.55, 0.35),
  steel: mat('#7d8494', 0.32, 0.9),
  black: mat('#0c0d12', 0.6, 0.2),
  chair: mat('#262a36', 0.85),
  wood: mat('#8a5f3d', 0.5),
  top: mat('#1d212e', 0.62),
  slat: mat('#6e4c33', 0.7),
  leg: mat('#20232e', 0.9),
  paper: mat('#e8eaf2', 0.9),
};
let oak: T.MeshStandardMaterial | null = null;
/** Le bois clair d'une table radio, ses lames en travers. */
function light(): T.MeshStandardMaterial {
  if (oak) return oak;
  const c = document.createElement('canvas');
  c.width = c.height = 512;
  const g = c.getContext('2d')!;
  g.fillStyle = '#d9cbb6';
  g.fillRect(0, 0, 512, 512);
  let n = 7;
  const some = () => (n = (n * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < 260; i++) {
    g.fillStyle = `rgba(${some() > 0.5 ? '255,248,235' : '150,122,92'},${0.05 + some() * 0.1})`;
    g.fillRect(some() * 512 - 90, some() * 512, 90 + some() * 330, 1 + some() * 5);
  }
  g.fillStyle = 'rgba(110,88,64,.28)';
  for (const y of [0, 128, 256, 384]) g.fillRect(0, y, 512, 1.5);
  const map = new T.CanvasTexture(c);
  map.colorSpace = T.SRGBColorSpace;
  map.wrapS = map.wrapT = T.RepeatWrapping;
  map.anisotropy = 8;
  oak = new T.MeshStandardMaterial({ map, roughness: 0.58 });
  kept.add(oak);
  return oak;
}
/** Un contour aux angles arrondis (un rayon par angle). */
function smooth<P extends T.Path>(p: P, l: [number, number][], r: number[]): P {
  const at = (i: number) => l[(i + l.length) % l.length];
  l.forEach(([x, z], i) => {
    const cut = ([u, v]: [number, number]) => {
      const d = Math.hypot(u - x, v - z);
      const k = Math.min(r[i], d / 2.1) / d;
      return [x + (u - x) * k, z + (v - z) * k] as const;
    };
    const [a, b] = [cut(at(i - 1)), cut(at(i + 1))];
    if (i) p.lineTo(a[0], a[1]);
    else p.moveTo(a[0], a[1]);
    p.quadraticCurveTo(x, z, b[0], b[1]);
  });
  p.closePath();
  return p;
}
/** Les matières partagées ne se jettent pas avec un objet. */
const kept = new Set<T.Material>(Object.values(M));
const shade = <O extends T.Object3D>(o: O, cast = true, get = true) => {
  o.traverse((m) => {
    if ((m as T.Mesh).isMesh) [m.castShadow, m.receiveShadow] = [cast, get];
  });
  return o;
};
const add = (g: T.Object3D, geo: T.BufferGeometry, m: T.Material, x = 0, y = 0, z = 0) => {
  const k = new T.Mesh(geo, m);
  k.position.set(x, y, z);
  g.add(k);
  return k;
};
const box = (w: number, h: number, d: number, r = 0.02) => new RoundedBoxGeometry(w, h, d, 3, Math.min(r, w / 2.01, h / 2.01, d / 2.01));
const cyl = (r: number, h: number, r2 = r, n = 32) => new T.CylinderGeometry(r2, r, h, n);
function drop(o: T.Object3D) {
  o.removeFromParent();
  o.traverse((x) => {
    const m = x as T.Mesh;
    m.geometry?.dispose();
    for (const k of m.material ? [m.material].flat() : []) {
      if (kept.has(k)) continue;
      for (const v of Object.values(k)) if (v instanceof T.Texture) v.dispose();
      k.dispose();
    }
    if (x instanceof T.SpotLight) x.dispose();
  });
}
/** Un membre, d'une articulation à l'autre. */
function limb(g: T.Object3D, a: T.Vector3, b: T.Vector3, r: number, m: T.Material, r2 = r) {
  const d = b.clone().sub(a);
  const l = d.length();
  const k = add(g, new T.CylinderGeometry(r2, r, l, 16), m);
  k.position.copy(a).addScaledVector(d, 0.5);
  k.quaternion.setFromUnitVectors(V(0, 1, 0), d.normalize());
  for (const [p, q] of [[a, r], [b, r2]] as const) add(g, new T.SphereGeometry(q, 16, 12), m, p.x, p.y, p.z);
}

/** Une personne assise, tournée vers +z, les avant-bras sur la table. */
function person(look: Seat['look']) {
  const g = new T.Group();
  const pick = (l: string[], i: number) => l[((i % l.length) + l.length) % l.length];
  const [cloth, hair, skin] = [mat(pick(CLOTHS, look[0]), 0.9), mat(pick(HAIRS, look[1]), 0.8), mat(pick(SKINS, look[2]), 0.62)];
  const pts = [[0, 0.46], [0.15, 0.47], [0.172, 0.54], [0.16, 0.66], [0.166, 0.8], [0.186, 0.93], [0.184, 1.01], [0.15, 1.08], [0.085, 1.125], [0.06, 1.15], [0, 1.16]].map(([x, y]) => new T.Vector2(x, y));
  add(g, new T.LatheGeometry(new T.SplineCurve(pts).getPoints(40), 36), cloth).scale.set(1.12, 1, 0.68);
  add(g, cyl(0.055, 0.13, 0.05), skin, 0, 1.17, 0.012);
  add(g, new T.SphereGeometry(0.105, 36, 28), skin, 0, 1.325, 0.03).scale.set(0.88, 1.18, 0.98);
  const cap = add(g, new T.SphereGeometry(0.118, 36, 24, 0, Math.PI * 2, 0, Math.PI * 0.56), hair, 0, 1.345, 0.008);
  cap.scale.set(0.93, 1.1, 1.02);
  cap.rotation.x = -0.42;
  if (look[3]) {
    add(g, new T.SphereGeometry(0.12, 28, 20), hair, 0, 1.24, -0.045).scale.set(0.98, 1.45, 0.6);
    for (const x of [-1, 1]) add(g, new T.SphereGeometry(0.045, 18, 14), hair, 0.088 * x, 1.22, 0.02).scale.set(0.7, 2.6, 1);
  }
  for (const x of [-1, 1]) {
    const [sh, el, ha] = [V(0.185 * x, 1.03, 0), V(0.25 * x, 0.79, 0.16), V(0.1 * x, 0.785, 0.4)];
    limb(g, sh, el, 0.056, cloth, 0.045);
    limb(g, el, ha, 0.044, cloth, 0.034);
    add(g, new T.SphereGeometry(0.043, 18, 14), skin, ha.x * 0.8, 0.79, 0.445).scale.set(0.9, 0.55, 1.3);
    limb(g, V(0.09 * x, 0.52, 0.03), V(0.11 * x, 0.53, 0.42), 0.078, M.leg, 0.062);
    limb(g, V(0.11 * x, 0.53, 0.42), V(0.11 * x, 0.09, 0.44), 0.056, M.leg, 0.042);
    add(g, box(0.09, 0.07, 0.24, 0.03), M.black, 0.11 * x, 0.045, 0.49);
  }
  return g;
}
function chair() {
  const g = new T.Group();
  add(g, box(0.48, 0.08, 0.46, 0.035), M.chair, 0, 0.43, 0.02);
  add(g, box(0.44, 0.5, 0.06, 0.03), M.chair, 0, 0.8, -0.235).rotation.x = -0.1;
  add(g, box(0.05, 0.3, 0.03), M.dark, 0, 0.52, -0.23);
  add(g, cyl(0.025, 0.34), M.steel, 0, 0.24, 0);
  for (let i = 0; i < 5; i++) {
    const a = (i * Math.PI * 2) / 5;
    limb(g, V(0, 0.09, 0), V(Math.cos(a) * 0.27, 0.05, Math.sin(a) * 0.27), 0.018, M.dark, 0.014);
    add(g, new T.SphereGeometry(0.03, 14, 10), M.black, Math.cos(a) * 0.27, 0.03, Math.sin(a) * 0.27);
  }
  return g;
}
/** Un micro sur son bras, la capsule devant la bouche. */
function mic(ring: T.Material) {
  const g = new T.Group();
  const [a, b, c, d] = [V(0.34, 0.77, 0.5), V(0.36, 1.12, 0.62), V(0.2, 1.2, 0.36), V(0.05, 1.21, 0.27)];
  add(g, cyl(0.045, 0.03), M.dark, a.x, a.y, a.z);
  limb(g, a, b, 0.011, M.dark);
  limb(g, b, c, 0.011, M.dark);
  limb(g, c, d, 0.008, M.dark);
  add(g, new T.CapsuleGeometry(0.03, 0.09, 8, 20), M.black, 0.03, 1.2, 0.235).rotation.x = Math.PI / 2 - 0.15;
  add(g, new T.TorusGeometry(0.031, 0.006, 10, 28), ring, 0.03, 1.207, 0.275).rotation.x = -0.15;
  return g;
}
/** L'écran d'un invité à distance, posé sur la table. */
function tablet(look: Seat['look']) {
  const g = new T.Group();
  const c = document.createElement('canvas');
  [c.width, c.height] = [640, 400];
  const x = c.getContext('2d')!;
  const gr = x.createLinearGradient(0, 0, 640, 400);
  gr.addColorStop(0, '#38507e');
  gr.addColorStop(1, '#73508a');
  x.fillStyle = gr;
  x.fillRect(0, 0, 640, 400);
  const blob = (fill: string, cx: number, cy: number, rx: number, ry: number) => {
    x.fillStyle = fill;
    x.beginPath();
    x.ellipse(cx, cy, rx, ry, 0, 0, 7);
    x.fill();
  };
  const [cloth, hair, skin] = [CLOTHS[look[0] % CLOTHS.length], HAIRS[look[1] % HAIRS.length], SKINS[look[2] % SKINS.length]];
  if (look[3]) blob(hair, 320, 215, 102, 142);
  blob(cloth, 320, 420, 190, 130);
  blob(hair, 320, 180, 88, 112);
  blob(skin, 320, 290, 34, 50);
  blob(skin, 320, 195, 66, 86);
  const t = new T.CanvasTexture(c);
  t.colorSpace = T.SRGBColorSpace;
  add(g, box(0.62, 0.4, 0.035, 0.015), M.black, 0, 1, 0);
  add(g, new T.PlaneGeometry(0.585, 0.365), new T.MeshBasicMaterial({ map: t, toneMapped: false }), 0, 1, 0.0185);
  add(g, box(0.05, 0.12, 0.03), M.dark, 0, 0.77, -0.02);
  add(g, box(0.24, 0.014, 0.18, 0.006), M.dark, 0, 0.72, 0);
  return g;
}
function camera(h: number, tally: T.Material) {
  const g = new T.Group();
  for (let i = 0; i < 3; i++) {
    const a = (i * Math.PI * 2) / 3 + 0.5;
    limb(g, V(0, h * 0.62, 0), V(Math.cos(a) * 0.36, 0.02, Math.sin(a) * 0.36), 0.02, M.dark, 0.014);
  }
  add(g, cyl(0.028, h * 0.5), M.steel, 0, h * 0.72, 0);
  add(g, cyl(0.09, 0.05), M.dark, 0, h - 0.03, 0);
  const top = new T.Group();
  top.position.y = h;
  g.add(top);
  add(top, box(0.2, 0.07, 0.2, 0.03), M.dark, 0, 0.035, 0);
  for (const x of [-1, 1]) add(top, box(0.03, 0.2, 0.12, 0.014), M.dark, 0.105 * x, 0.14, 0);
  const body = new T.Group();
  body.position.y = 0.17;
  body.name = 'body';
  top.add(body);
  add(body, box(0.17, 0.15, 0.2, 0.03), M.dark);
  add(body, cyl(0.055, 0.17), M.black, 0, 0, 0.17).rotation.x = Math.PI / 2;
  add(body, cyl(0.048, 0.01), mat('#26345c', 0.08, 0.6), 0, 0, 0.257).rotation.x = Math.PI / 2;
  add(body, box(0.08, 0.02, 0.02, 0.008), tally, 0, 0.09, 0.09);
  return g;
}
/** Un faisceau : clair près du projecteur, rien au bout. */
const beam = (c: T.Color) =>
  new T.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    side: T.DoubleSide,
    blending: T.AdditiveBlending,
    uniforms: { c: { value: c }, v: { value: 1 } },
    vertexShader: 'varying float h; varying vec3 n; void main(){ h = uv.y; n = normalize(normalMatrix*normal); gl_Position = projectionMatrix*modelViewMatrix*vec4(position,1.); }',
    fragmentShader: 'varying float h; varying vec3 n; uniform vec3 c; uniform float v; void main(){ gl_FragColor = vec4(c, v * pow(h, 2.2) * pow(abs(n.z), 1.6) * .42); }',
  });

interface Sat {
  s: Seat;
  g: T.Group;
  ring: T.Mesh;
  mic: T.MeshStandardMaterial;
}
interface Shot {
  c: Cam;
  g: T.Group;
  tally: T.MeshStandardMaterial;
  ring: T.Mesh;
  cone: T.Mesh;
}
interface Wall {
  s: Screen;
  g: T.Group;
  m: T.MeshBasicMaterial;
  edge: T.Mesh;
  glow: T.PointLight;
}
interface Lit {
  l: Lamp;
  g: T.Group;
  head: T.Group;
  /** Ce qui s'étire quand il monte ou descend. */
  rod: T.Mesh;
  foot?: T.Mesh;
  light?: T.SpotLight | T.PointLight;
  body: T.MeshStandardMaterial[];
  face: T.MeshStandardMaterial;
  edge: T.LineBasicMaterial;
  ray?: T.Mesh;
  now: T.Color;
  v: number;
}
/** Le côté du décor d'usage. */
const ROOM = 7.1;
/** Les projecteurs qui éclairent vraiment, ceux qui font une ombre : la carte graphique en suit peu à la fois. */
const REAL = 12;
const SHADOWS = 3;

export class Plateau {
  readonly canvas: HTMLCanvasElement;
  view: View = { turn: 45, tilt: 33, size: 5.6, cx: 0, cy: 0 };
  /** À chaque image, une fois dessinée. */
  onFrame?: () => void;
  /** Le décor est là : sa largeur, sa profondeur ; null : son fichier ne s'ouvre pas. */
  onDecor?: (size: { w: number; d: number } | null) => void;
  private gl: T.WebGLRenderer;
  private scene = new T.Scene();
  private eye = new T.OrthographicCamera(-1, 1, 1, -1, 0.1, 400);
  private aim: View = { ...this.view };
  private model: Model = { table: { shape: 'none', size: 0, depth: 0 }, seats: [], cams: [], lamps: [], screens: [], decor: null };
  private seats = new Map<string, Sat>();
  private cams = new Map<string, Shot>();
  private screens = new Map<string, Wall>();
  private lit = new Map<string, Lit>();
  private room = new T.Group();
  private grid = new T.Group();
  private table: T.Group | null = null;
  private rug: T.Group | null = null;
  private decor: { url: string; g: T.Group; parts: { o: T.Object3D; at: T.Vector3; high: number; low: number }[]; span: number } | null = null;
  private loading = '';
  private mood: Mood = {};
  private st: State = {};
  private raf = 0;
  private then = 0;
  private done = false;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    this.gl = new T.WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: 'high-performance' });
    this.gl.shadowMap.enabled = true;
    this.gl.shadowMap.type = T.PCFShadowMap;
    this.gl.toneMapping = T.ACESFilmicToneMapping;
    this.gl.toneMappingExposure = 1.12;
    const gen = new T.PMREMGenerator(this.gl);
    this.scene.environment = gen.fromScene(new RoomEnvironment(), 0.05).texture;
    this.scene.environmentIntensity = 0.2;
    gen.dispose();
    this.scene.add(new T.HemisphereLight('#aab6ff', '#141219', 0.34), this.room, this.grid);
    this.build();
  }

  /** Le décor d'usage : deux murs de fond, l'un en lames de bois, l'autre en panneaux acoustiques, et le gril. */
  private build() {
    const W = ROOM / 2;
    const H = 2.75;
    const floor = new T.Group();
    const walls = new T.Group();
    this.room.add(floor, walls);
    add(floor, box(W * 2, 0.18, W * 2, 0.05), mat('#1a1d29', 0.7), 0, -0.09, 0);
    for (let i = -6; i <= 6; i++) add(floor, new T.BoxGeometry(W * 2 - 0.1, 0.002, 0.006), mat('#0e1018', 1), 0, 0.001, i * 0.55);
    add(walls, box(0.12, H, W * 2, 0.03), mat('#1d202d', 0.9), -W + 0.06, H / 2, 0);
    add(walls, box(W * 2, H, 0.12, 0.03), mat('#1d202d', 0.9), 0, H / 2, -W + 0.06);
    const slats = new T.InstancedMesh(new T.BoxGeometry(0.05, H - 0.3, 0.075), M.slat, 60);
    const at = new T.Matrix4();
    let n = 0;
    for (let z = -W + 0.28; z < W - 0.1 && n < 60; z += 0.115) slats.setMatrixAt(n++, at.makeTranslation(-W + 0.145, H / 2, z));
    slats.count = n;
    walls.add(slats);
    for (let i = 0; i < 7; i++) for (let j = 0; j < 3; j++) add(walls, box(0.84, 0.74, 0.07, 0.035), mat(['#23283c', '#1f2435', '#272c42'][(i * 2 + j) % 3], 0.98), -W + 0.72 + i * 0.93, 0.53 + j * 0.83, -W + 0.155);
    shade(floor, false);
    shade(walls);
    const pipe = new T.MeshStandardMaterial({ color: '#6d7488', roughness: 0.4, metalness: 0.8, transparent: true, opacity: 0.2 });
    for (const p of [-2.6, 0, 2.6]) {
      add(this.grid, cyl(0.022, 6.2), pipe, p, 3.1, 0).rotation.x = Math.PI / 2;
      add(this.grid, cyl(0.022, 6.2), pipe, 0, 3.12, p).rotation.z = Math.PI / 2;
    }
  }

  /** Ce qu'il y a sur le plateau : seul ce qui change est refait. */
  set(m: Model) {
    const was = this.model;
    this.model = m;
    const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
    const moved = !same(was.table, m.table);
    if (moved || !same(was.seats, m.seats)) this.setTable();
    const each = <X extends { id: string }, K>(old: X[], now: X[], have: Map<string, K>, make: (x: X) => void, out: (k: K) => void, force = false) => {
      for (const [id, k] of have) if (!now.some((x) => x.id === id)) (out(k), have.delete(id));
      for (const x of now) {
        const h = have.get(x.id);
        if (h && !force && same(old.find((y) => y.id === x.id), x)) continue;
        if (h) (out(h), have.delete(x.id));
        make(x);
      }
    };
    each(was.seats, m.seats, this.seats, (s) => this.seat(s), (k) => (drop(k.g), drop(k.ring)), moved);
    each(was.cams, m.cams, this.cams, (c) => this.camera(c), (k) => (drop(k.g), drop(k.cone), drop(k.ring)), moved || !same(was.seats, m.seats));
    // Un écran déplacé garde son image ; un projecteur déplacé n'est pas refait.
    for (const s of m.screens) {
      const h = this.screens.get(s.id);
      if (h && !same(h.s, s)) {
        const map = h.m.map;
        h.m.map = null;
        drop(h.g);
        this.screens.delete(s.id);
        this.screen(s, map);
      } else if (!h) this.screen(s, null);
    }
    for (const [id, k] of this.screens) if (!m.screens.some((s) => s.id === id)) (drop(k.g), this.screens.delete(id));
    for (const [id, k] of this.lit) if (!m.lamps.some((l) => l.id === id && l.kind === k.l.kind)) (this.dropLamp(k), this.lit.delete(id));
    m.lamps.forEach((l, i) => {
      const h = this.lit.get(l.id) ?? this.lamp(l, i);
      h.l = l;
      this.hang(h);
    });
    this.load(m.decor);
  }

  private setTable() {
    const { table: t, seats } = this.model;
    if (this.table) drop(this.table);
    if (this.rug) drop(this.rug);
    const g = (this.table = new T.Group());
    const rug = (this.rug = new T.Group());
    const r = Math.max(t.size, t.shape === 'rect' || t.shape === 'radio' ? Math.hypot(t.size, t.depth) : 0) / 2;
    const flat = new T.Group();
    flat.rotation.y = (-(t.turn ?? 0) * Math.PI) / 180;
    g.add(flat);
    if (t.shape === 'round') {
      add(g, cyl(r, 0.045, r, 96), M.top, 0, 0.735, 0);
      add(g, cyl(r - 0.02, 0.05, r + 0.012, 96), M.wood, 0, 0.695, 0);
      add(g, cyl(r * 0.42, 0.62, r * 0.25, 64), M.wood, 0, 0.38, 0);
      add(g, cyl(r * 0.52, 0.04, r * 0.5, 64), M.dark, 0, 0.07, 0);
    } else if (t.shape === 'rect') {
      add(flat, box(t.size, 0.045, t.depth, 0.02), M.top, 0, 0.735, 0);
      add(flat, box(t.size - 0.03, 0.05, t.depth - 0.03, 0.02), M.wood, 0, 0.695, 0);
      for (const x of [-1, 1]) add(flat, box(0.09, 0.64, t.depth * 0.62, 0.03), M.wood, (t.size / 2 - 0.3) * x, 0.37, 0);
      add(flat, box(t.size - 0.6, 0.3, 0.05), M.wood, 0, 0.5, 0);
    } else if (t.shape === 'radio') {
      const [l, d] = [t.size, t.depth];
      const top = smooth(new T.Shape(), radioEdge(t), [0.03, 0.05, 0.24, 0.24, 0.05, 0.03].map((x) => (x * d) / 1.7));
      const hole = radioHole(t);
      top.holes.push(smooth(new T.Path(), hole, [0.02, 0.07, 0.07, 0.02]));
      const geo = new T.ExtrudeGeometry(top, { depth: 0.05, bevelEnabled: true, bevelSize: 0.004, bevelThickness: 0.004, bevelSegments: 2, curveSegments: 20 });
      geo.rotateX(Math.PI / 2);
      add(flat, geo, light(), 0, 0.753, 0);
      // Le bac au milieu, puis ce qui la porte : la baie au grand bout, deux caissons, deux pieds.
      const [w, e] = [hole[2][0] - hole[0][0], hole[2][1] - hole[0][1]];
      const tray = new T.ExtrudeGeometry(smooth(new T.Shape(), hole.map(([x, z]) => [x * 1.06, z * 1.12]), [0.02, 0.05, 0.05, 0.02]), { depth: 0.02, bevelEnabled: false });
      tray.rotateX(Math.PI / 2);
      add(flat, tray, M.dark, 0, 0.56, 0);
      hole.forEach(([x, z], i) => {
        const [u, v] = hole[(i + 1) % 4];
        const side = add(flat, box(Math.hypot(u - x, v - z) + 0.02, 0.17, 0.02, 0.004), M.dark, ((x + u) / 2) * 1.03, 0.635, ((z + v) / 2) * 1.05);
        side.rotation.y = -Math.atan2(v - z, u - x);
      });
      add(flat, box(0.2 * l, 0.63, 0.36 * d, 0.01), M.dark, -0.34 * l, 0.36, 0);
      add(flat, box(0.13 * l, 0.5, 0.2 * d, 0.01), M.dark, hole[0][0] + w * 0.62, 0.3, e * 0);
      add(flat, box(0.1 * l, 0.63, 0.18 * d, 0.01), M.dark, 0.39 * l, 0.36, 0);
      for (const z of [-1, 1]) add(flat, cyl(0.036, 0.66), M.dark, -0.05 * l, 0.37, 0.32 * d * z);
    }
    if (t.shape !== 'none') {
      const glass = new T.MeshPhysicalMaterial({ color: '#dfe8ff', roughness: 0.05, transparent: true, opacity: 0.35 });
      for (const s of seats.filter((k) => !k.empty && !k.remote)) {
        const p = around(t, s.at + (t.shape === 'radio' ? 9 : 17), t.shape === 'radio' ? -0.22 : -0.36);
        add(g, cyl(0.032, 0.11, 0.038), glass, p.x, 0.815, p.z);
        const q = around(t, s.at - (t.shape === 'radio' ? 5 : 9), t.shape === 'radio' ? -0.2 : -0.38);
        add(g, box(0.21, 0.008, 0.29, 0.003), M.paper, q.x, 0.763, q.z).rotation.y = Math.PI / 2 - ((s.at - 9) * Math.PI) / 180;
      }
    }
    const R = Math.max(2.45, r + 1.27);
    add(rug, cyl(R, 0.05, R - 0.03, 96), mat('#262b3f', 0.95), 0, 0.02, 0);
    add(rug, new T.TorusGeometry(R - 0.02, 0.012, 10, 128), new T.MeshStandardMaterial({ color: '#8f9dff', emissive: '#6f7dff', emissiveIntensity: 1.3 }), 0, 0.045, 0).rotation.x = Math.PI / 2;
    shade(rug, false);
    rug.visible = this.room.visible;
    this.scene.add(shade(g), rug);
  }

  private spot(s: Seat) {
    return around(this.model.table, s.at, s.remote ? -0.3 : SIT);
  }
  /** Le visage d'une personne, sinon le milieu de la table. */
  head(id: string, up = 0): T.Vector3 {
    const s = this.model.seats.find((x) => x.id === id);
    if (!s) return V(0, 0.95 + up, 0);
    const p = this.spot(s);
    return V(p.x * 0.99, (s.remote ? 1.05 : 1.33) + up, p.z * 0.99);
  }

  private halo(x: number, z: number, from: number, to: number) {
    const ring = add(this.scene, new T.RingGeometry(from, to, 72), new T.MeshBasicMaterial({ color: '#98a7ff', transparent: true, opacity: 0, side: T.DoubleSide, toneMapped: false }), x, 0.052, z);
    ring.rotation.x = -Math.PI / 2;
    return ring;
  }

  private seat(s: Seat) {
    const g = new T.Group();
    const p = this.spot(s);
    g.position.set(p.x, this.room.visible ? 0.045 : 0, p.z);
    g.rotation.y = Math.atan2(-p.x, -p.z);
    const m = new T.MeshStandardMaterial({ color: '#2b2f3c', emissive: '#3ddc84', emissiveIntensity: 0 });
    if (s.remote) g.add(tablet(s.look));
    else {
      g.add(chair());
      if (!s.empty) g.add(person(s.look), mic(m));
    }
    shade(g);
    g.userData = { kind: 'seat', id: s.id };
    this.scene.add(g);
    this.seats.set(s.id, { s, g, ring: this.halo(p.x, p.z, 0.46, 0.5), mic: m });
  }

  private screen(s: Screen, map: T.Texture | null) {
    const g = new T.Group();
    g.position.set(s.x, s.y, s.z);
    g.rotation.y = (s.turn * Math.PI) / 180;
    add(g, box(s.w + 0.07, s.h + 0.07, 0.07, 0.025), M.black);
    const m = new T.MeshBasicMaterial({ color: map ? '#c4c4c4' : '#050508', map, toneMapped: false });
    add(g, new T.PlaneGeometry(s.w, s.h), m, 0, 0, 0.0362);
    if (s.stand) {
      const low = Math.max(0.05, s.y - s.h / 2);
      add(g, cyl(0.03, low), M.dark, 0, -s.h / 2 - low / 2, -0.02);
      add(g, box(0.62, 0.03, 0.42, 0.012), M.dark, 0, -s.y + 0.015, 0);
    }
    shade(g);
    const edge = add(g, new T.PlaneGeometry(s.w + 0.15, s.h + 0.15), new T.MeshBasicMaterial({ color: '#98a7ff', toneMapped: false }), 0, 0, 0.03);
    edge.visible = false;
    const glow = new T.PointLight('#8a7dff', map ? 1.6 : 0, 3.2, 1.8);
    glow.position.set(0, 0, 0.5);
    if (this.screens.size < 4) g.add(glow);
    g.userData = { kind: 'screen', id: s.id };
    this.scene.add(g);
    this.screens.set(s.id, { g, m, edge, s, glow });
  }
  /** Ce que montre un écran : une toile (null : éteint), et la lueur qu'il donne. */
  media(id: string, c: HTMLCanvasElement | null, glow = '#8a7dff') {
    const x = this.screens.get(id);
    if (!x) return;
    x.glow.color.set(glow);
    x.glow.intensity = c ? 1.6 : 0;
    if (x.m.map?.image === c || (!c && !x.m.map)) {
      if (x.m.map) x.m.map.needsUpdate = true;
      return;
    }
    x.m.map?.dispose();
    x.m.map = null;
    if (c) {
      x.m.map = new T.CanvasTexture(c);
      x.m.map.colorSpace = T.SRGBColorSpace;
      x.m.map.anisotropy = 8;
    }
    x.m.color.set(c ? '#c4c4c4' : '#050508');
    x.m.needsUpdate = true;
  }

  private camera(c: Cam) {
    const tally = new T.MeshStandardMaterial({ color: '#333', emissive: '#ff3355', emissiveIntensity: 0 });
    const g = shade(camera(c.h, tally));
    const from = V(c.x, c.h + 0.17, c.z);
    const turn = ((c.turn ?? 0) * Math.PI) / 180;
    const to = c.turn == null ? this.head(c.to) : V(c.x + Math.sin(turn) * 3, Math.min(1.2, c.h + 0.1), c.z + Math.cos(turn) * 3);
    g.position.set(c.x, 0, c.z);
    g.rotation.y = Math.atan2(to.x - c.x, to.z - c.z);
    g.getObjectByName('body')!.rotation.x = -Math.atan2(to.y - from.y, Math.hypot(to.x - from.x, to.z - from.z));
    const l = from.distanceTo(to);
    const geo = new T.ConeGeometry(l * (c.to ? 0.17 : 0.42), l, 4, 1, true);
    geo.rotateY(Math.PI / 4);
    geo.translate(0, -l / 2, 0);
    geo.scale(1.35, 1, 0.8);
    geo.rotateX(-Math.PI / 2);
    const cone = new T.Mesh(geo, beam(new T.Color('#ff4d6a')));
    cone.position.copy(from);
    cone.lookAt(to);
    cone.visible = false;
    g.userData = { kind: 'cam', id: c.id };
    // La poignée qui la tourne, au sol devant elle.
    const grip = new T.Group();
    grip.name = 'grip';
    const ink = new T.MeshBasicMaterial({ color: '#98a7ff', toneMapped: false });
    add(grip, box(0.02, 0.008, 0.62, 0.003), ink, 0, 0.066, 0.72);
    add(grip, cyl(0.085, 0.03), ink, 0, 0.075, 1.08);
    add(grip, cyl(0.2, 0.08), new T.MeshBasicMaterial({ visible: false }), 0, 0.075, 1.08);
    grip.userData = { kind: 'turn', id: c.id };
    grip.visible = false;
    g.add(grip);
    // De quoi la prendre au doigt.
    add(g, cyl(0.24, c.h + 0.3), new T.MeshBasicMaterial({ visible: false }), 0, (c.h + 0.3) / 2, 0);
    this.scene.add(cone, g);
    this.cams.set(c.id, { c, g, tally, cone, ring: this.halo(c.x, c.z, 0.42, 0.46) });
  }

  private lamp(l: Lamp, i: number): Lit {
    const g = new T.Group();
    const head = new T.Group();
    g.add(head);
    const own = (m: T.MeshStandardMaterial) => Object.assign(m.clone(), { transparent: true });
    const [D, B, S] = [own(M.dark), own(M.black), own(M.steel)];
    const face = new T.MeshStandardMaterial({ color: '#d9dbe4', emissive: '#fff', emissiveIntensity: 0 });
    const edge = new T.LineBasicMaterial({ color: '#aeb9e6', transparent: true, opacity: 0 });
    const real = i < REAL;
    let light: Lit['light'];
    let ray: T.Mesh | undefined;
    let foot: T.Mesh | undefined;
    const rod = add(g, cyl(1, 1), l.kind === 'tube' ? M.dark : S);
    if (l.kind === 'tube') {
      add(head, new T.CapsuleGeometry(0.03, 1.5, 8, 18), face);
      for (const y of [-0.78, 0.78]) add(head, cyl(0.036, 0.09), M.dark, 0, y, 0);
      foot = add(g, cyl(0.13, 0.02), M.dark);
      if (real) g.add((light = new T.PointLight('#fff', 0, 5.5, 1.7)));
    } else {
      const panel = l.kind === 'panel';
      if (panel) {
        add(head, box(0.68, 0.32, 0.11, 0.025), D);
        add(head, new T.PlaneGeometry(0.62, 0.26), face, 0, 0, 0.057);
        for (const y of [-1, 1]) add(head, box(0.68, 0.012, 0.16), B, 0, 0.19 * y, 0.12).rotation.x = -0.5 * y;
        for (const x of [-1, 1]) add(head, box(0.02, 0.24, 0.05), S, 0.355 * x, 0.06, 0);
      } else {
        add(head, cyl(0.075, 0.26, 0.085), D, 0, 0, -0.06).rotation.x = Math.PI / 2;
        add(head, cyl(0.1, 0.14, 0.075), B, 0, 0, 0.12).rotation.x = -Math.PI / 2;
        add(head, new T.CircleGeometry(0.085, 32), face, 0, 0, 0.192).renderOrder = 1;
      }
      face.transparent = true;
      const out = new T.LineSegments(new T.EdgesGeometry(panel ? new T.BoxGeometry(0.69, 0.33, 0.12) : new T.CylinderGeometry(0.1, 0.08, 0.36, 14)), edge);
      if (!panel) out.rotation.x = Math.PI / 2;
      head.add(out);
      if (real) {
        const s = (light = new T.SpotLight('#fff', 0, 12, panel ? 0.62 : 0.4, 0.85, 1.4));
        this.scene.add(s, s.target);
        s.castShadow = panel && [...this.lit.values()].filter((x) => x.light?.castShadow).length < SHADOWS;
        s.shadow.mapSize.set(1024, 1024);
        s.shadow.bias = -0.0006;
        s.shadow.normalBias = 0.02;
        s.shadow.radius = 5;
      }
      const geo = new T.CylinderGeometry(panel ? 0.2 : 0.07, 1, 1, 48, 1, true);
      geo.translate(0, -0.5, 0);
      geo.rotateX(-Math.PI / 2);
      ray = new T.Mesh(geo, beam(new T.Color('#fff')));
      this.scene.add(ray);
    }
    // De quoi le prendre au doigt.
    const near = add(g, new T.SphereGeometry(l.kind === 'tube' ? 0.95 : 0.42, 20, 14), new T.MeshBasicMaterial({ visible: false }));
    if (l.kind === 'tube') near.scale.set(0.3, 1, 0.3);
    shade(g, false, false);
    g.userData = { kind: 'lamp', id: l.id };
    this.scene.add(g);
    const h: Lit = { l, g, head, rod, foot, light, body: [D, B, S], face, edge, ray, now: new T.Color('#fff'), v: 0 };
    this.lit.set(l.id, h);
    return h;
  }
  /** Accroche un projecteur où il est, tourné vers ce qu'il éclaire. */
  private hang(h: Lit) {
    const { l } = h;
    const at = V(l.x, l.y, l.z);
    const to = V(...l.to);
    h.g.position.copy(at);
    if (l.kind === 'tube') {
      const low = Math.max(0.02, l.y - 0.8);
      h.rod.scale.set(0.012, low, 0.012);
      h.rod.position.y = -0.8 - low / 2;
      h.foot?.position.set(0, 0.01 - l.y, 0);
      h.light?.position.copy(to.clone().sub(at).setY(0).setLength(0.3));
      return;
    }
    const up = Math.max(0.05, 3.1 - l.y);
    h.rod.scale.set(0.014, up, 0.014);
    h.rod.position.y = up / 2;
    h.head.lookAt(to);
    if (h.light instanceof T.SpotLight) {
      h.light.position.copy(at);
      h.light.target.position.copy(to);
    }
    if (h.ray) {
      const far = at.distanceTo(to) * 0.94;
      h.ray.position.copy(at);
      h.ray.lookAt(to);
      h.ray.scale.set(1, 1, far);
    }
  }
  private dropLamp(k: Lit) {
    if (k.light instanceof T.SpotLight) k.light.target.removeFromParent();
    for (const o of [k.light, k.ray, k.g]) if (o) drop(o);
  }

  /** Le décor : son fichier remplace celui d'usage. */
  private load(d: Decor | null) {
    const own = (on: boolean) => {
      this.room.visible = this.grid.visible = !on;
      if (this.rug) this.rug.visible = !on;
    };
    if (this.decor && this.decor.url !== d?.url) {
      drop(this.decor.g);
      this.decor = null;
    }
    if (!d) {
      this.loading = '';
      return own(false);
    }
    if (this.decor) {
      this.decor.g.position.set(d.x, 0, d.z);
      this.decor.g.rotation.y = (d.turn * Math.PI) / 180;
      this.measure();
      return own(true);
    }
    if (this.loading === d.url) return;
    this.loading = d.url;
    // Le décor d'usage ne se montre pas en attendant le vrai.
    own(true);
    // Ses images par une balise : la page n'a pas à ouvrir ses connexions aux « blob: ».
    const l = new GLTFLoader().register((p) => {
      p.textureLoader = new T.TextureLoader(p.options.manager);
      return { name: 'images' };
    });
    l.loadAsync(d.url).then(
      (f) => {
        if (this.done || this.loading !== d.url) return;
        const [g, inner] = [new T.Group(), f.scene];
        const out: T.Object3D[] = [];
        inner.traverse((o) => ((o as T.Light).isLight || (o as T.Camera).isCamera) && out.push(o));
        out.forEach((o) => o.removeFromParent());
        // Posé au sol, centré ; un modèle en centimètres ou en millimètres revient en mètres.
        const size = new T.Box3().setFromObject(inner).getSize(V(0, 0, 0));
        let k = 1;
        while (Math.max(size.x, size.z) * k > 60) k /= 10;
        inner.scale.multiplyScalar(k);
        const b = new T.Box3().setFromObject(inner);
        const mid = b.getCenter(V(0, 0, 0));
        inner.position.sub(V(mid.x, b.min.y, mid.z));
        g.add(shade(inner));
        this.scene.add(g);
        this.decor = { url: d.url, g, parts: [], span: Math.max(size.x, size.z) * k };
        this.onDecor?.({ w: size.x * k, d: size.z * k });
        this.load(this.model.decor);
      },
      () => {
        if (this.done || this.loading !== d.url) return;
        own(false);
        this.onDecor?.(null);
      },
    );
  }
  /** Où est chaque morceau du décor : un mur devant les personnes, un plafond, ne se montrent pas. */
  private measure() {
    const d = this.decor!;
    d.g.updateMatrixWorld(true);
    d.parts = [];
    d.g.traverse((o) => {
      if (!(o as T.Mesh).isMesh) return;
      const b = new T.Box3().setFromObject(o);
      d.parts.push({ o, at: b.getCenter(V(0, 0, 0)), high: b.max.y, low: b.min.y });
    });
  }

  light(m: Mood) {
    this.mood = m;
  }
  show(s: State) {
    this.st = s;
  }
  look(v: Partial<View>, now = false) {
    Object.assign(this.aim, v);
    if (now) Object.assign(this.view, this.aim);
  }

  private step(dt: number, t: number) {
    const k = 1 - Math.exp(-dt * 6);
    const { st, view, aim } = this;
    for (const p of ['turn', 'tilt', 'size', 'cx', 'cy'] as const) view[p] += (aim[p] - view[p]) * k;
    const [a, b] = [(view.turn * Math.PI) / 180, (view.tilt * Math.PI) / 180];
    const [ca, sa] = [Math.cos(a), Math.sin(a)];
    const r = (this.canvas.clientWidth || 1) / (this.canvas.clientHeight || 1);
    const span = this.decor ? this.decor.span / ROOM : 1;
    // Une toile étroite le montre de plus loin.
    const size = view.size * Math.max(0.8, span) * Math.max(1, 1.28 / r);
    this.eye.position.set(ca * Math.cos(b) * 100, Math.sin(b) * 100 + 0.95, sa * Math.cos(b) * 100);
    this.eye.lookAt(0, 0.95, 0);
    Object.assign(this.eye, { left: -size * (r / 2 + view.cx), right: size * (r / 2 - view.cx), top: size * (0.5 + view.cy), bottom: size * (view.cy - 0.5) });
    this.eye.updateProjectionMatrix();
    for (const p of this.decor?.parts ?? []) {
      const front = p.at.x * ca + p.at.z * sa > 1.6 && p.high > 1.4;
      p.o.visible = !front && p.low < 2.2;
    }
    const seen = st.lamps !== false;
    const c = new T.Color();
    for (const h of this.lit.values()) {
      const m = this.mood[h.l.id] ?? { v: 0, c: '#fff' };
      const [tube, panel, on] = [h.l.kind === 'tube', h.l.kind === 'panel', st.pick === h.l.id];
      h.v += (m.v - h.v) * k;
      h.now.lerp(c.set(m.c), k);
      if (h.light) {
        h.light.color.copy(h.now);
        h.light.intensity = h.v * (tube ? 7 : panel ? 26 : 34);
      }
      h.face.emissive.copy(h.now);
      h.face.emissiveIntensity = h.v * (tube ? 2.6 : 2.2);
      h.g.visible = !h.l.ghost && (tube || seen);
      // Un projecteur devant les personnes ne les cache pas : il n'en reste que le trait.
      const front = h.l.x * ca + h.l.z * sa > 0.6 && !on;
      for (const x of h.body) {
        x.opacity += ((front ? 0.1 : 1) - x.opacity) * k;
        x.depthWrite = x.opacity > 0.6;
      }
      if (!tube) h.face.opacity = h.body[0].opacity;
      h.edge.opacity += ((on ? 1 : front ? 0.5 : 0) - h.edge.opacity) * k;
      h.edge.color.set(on ? '#98a7ff' : '#aeb9e6');
      if (h.ray) {
        const u = (h.ray.material as T.ShaderMaterial).uniforms;
        u.c.value.copy(h.now);
        u.v.value = st.beams ? h.v * (on ? 1.7 : st.pick ? 0.25 : 0.62) : 0;
        h.ray.visible = !h.l.ghost && !!st.beams && h.v > 0.01;
      }
    }
    if (!this.decor) this.grid.visible = seen;
    for (const { s, ring, mic: m } of this.seats.values()) {
      const [on, talk] = [st.focus === s.id, !!st.talks?.includes(s.id)];
      const x = ring.material as T.MeshBasicMaterial;
      x.color.set(talk && !on ? '#3ddc84' : '#98a7ff');
      x.opacity += ((on || talk ? 0.95 : 0) - x.opacity) * k;
      ring.scale.setScalar(1 + (on ? Math.sin(t * 3) * 0.02 : 0));
      m.emissiveIntensity += ((talk ? 2.4 + Math.sin(t * 14) * 0.5 : 0) - m.emissiveIntensity) * k;
    }
    for (const x of this.screens.values()) x.edge.visible = st.screen === x.s.id;
    for (const x of this.cams.values()) {
      const on = st.air === x.c.id;
      x.tally.emissiveIntensity = on ? 3 : 0;
      const held = !!st.grip && st.cam === x.c.id;
      x.cone.visible = on || held;
      const { c, v } = (x.cone.material as T.ShaderMaterial).uniforms;
      c.value.set(held ? '#8f9dff' : '#ff4d6a');
      v.value = held ? 3 : 1;
      x.g.getObjectByName('grip')!.visible = held;
      (x.ring.material as T.MeshBasicMaterial).opacity = st.cam === x.c.id ? 0.95 : 0;
    }
  }
  private render() {
    const c = this.canvas;
    const d = Math.min(2, devicePixelRatio);
    const [w, h] = [c.clientWidth, c.clientHeight];
    if (!w || !h) return;
    if (c.width !== Math.floor(w * d) || c.height !== Math.floor(h * d)) {
      this.gl.setPixelRatio(d);
      this.gl.setSize(w, h, false);
    }
    this.gl.render(this.scene, this.eye);
  }
  /** Dessine jusqu'à `stop`, au plus `fps` fois par seconde. */
  run(fps = 60) {
    const go = (n: number) => {
      this.raf = requestAnimationFrame(go);
      if (n - this.then < 1000 / fps - 3) return;
      const dt = Math.min(0.1, (n - this.then) / 1000);
      this.then = n;
      this.step(dt, n / 1000);
      this.render();
      this.onFrame?.();
    };
    this.raf = requestAnimationFrame(go);
  }
  stop() {
    this.done = true;
    cancelAnimationFrame(this.raf);
    drop(this.scene);
    this.scene.environment?.dispose();
    this.gl.dispose();
    this.gl.forceContextLoss();
  }

  /** Où tombe un point du plateau sur la toile, en pixels. */
  px(x: number, y: number, z: number): [number, number] {
    const p = V(x, y, z).project(this.eye);
    return [((p.x + 1) / 2) * this.canvas.clientWidth, ((1 - p.y) / 2) * this.canvas.clientHeight];
  }
  private ray(x: number, y: number) {
    const r = new T.Raycaster();
    r.setFromCamera(new T.Vector2((x / this.canvas.clientWidth) * 2 - 1, 1 - (y / this.canvas.clientHeight) * 2), this.eye);
    return r;
  }
  /** Ce qu'il y a sous le doigt. */
  hit(x: number, y: number): Hit | null {
    const all: T.Object3D[] = [this.seats, this.cams, this.screens, this.lit].flatMap((m) => [...m.values()].map((k) => k.g)).filter((g) => g.visible);
    for (const h of this.ray(x, y).intersectObjects(all, true)) {
      for (let o: T.Object3D | null = h.object; o; o = o.parent) {
        if (!o.visible) break;
        if (o.userData.kind) return o.userData as Hit;
      }
    }
    return null;
  }
  /** Le point à cette hauteur sous le doigt. */
  at(x: number, y: number, h: number): { x: number; z: number } | null {
    const p = this.ray(x, y).ray.intersectPlane(new T.Plane(V(0, 1, 0), -h), V(0, 0, 0));
    return p && { x: p.x, z: p.z };
  }
}
