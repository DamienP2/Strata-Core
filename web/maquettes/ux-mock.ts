// Maquette « audit UX » : les données factices et les deux règles d'enregistrement.
// - Ce qui touche l'antenne (lien source → destination, marche / arrêt) s'applique tout de suite
//   (`useLive`).
// - La configuration attend « Enregistrer (n) » (`useCfg`) : repères ambre, récapitulatif.
// Copie propre à cette maquette (ne touche pas core-mock.ts).
import { create } from 'zustand';

// ---------- Les pages ----------
export type PageId =
  | 'overview'
  | 'routage'
  | 'entrees'
  | 'sorties'
  | 'regies'
  | 'mos'
  | 'bibliotheque'
  | 'plugin/air'
  | 'plugin/livecut'
  | 'plugin/graphics'
  | 'alertes'
  | 'journal'
  | 'notifications'
  | 'utilisateurs'
  | 'groupes'
  | 'annuaire'
  | 'serveur'
  | 'reseau'
  | 'synchro'
  | 'cartes'
  | 'stockage'
  | 'gpu'
  | 'profils'
  | 'fonctions'
  | 'ia'
  | 'capacites'
  | 'maj'
  | 'sauvegardes'
  | 'cluster';

export const PAGE_LABEL: Record<PageId, string> = {
  overview: "Vue d'ensemble",
  routage: 'Routage',
  entrees: 'Entrées',
  sorties: 'Sorties',
  regies: 'Régies',
  mos: 'MOS',
  bibliotheque: 'Bibliothèque',
  'plugin/air': 'Air',
  'plugin/livecut': 'LiveCut',
  'plugin/graphics': 'Graphics',
  alertes: 'Alertes',
  journal: 'Journal',
  notifications: 'Notifications',
  utilisateurs: 'Utilisateurs',
  groupes: 'Groupes',
  annuaire: 'Annuaire',
  serveur: 'Serveur',
  reseau: 'Réseau',
  synchro: 'Synchro',
  cartes: 'Cartes vidéo',
  stockage: 'Stockage',
  gpu: 'GPU',
  profils: "Profils d'encodage",
  fonctions: 'Fonctions',
  ia: 'IA',
  capacites: 'Capacités',
  maj: 'Mises à jour',
  sauvegardes: 'Sauvegardes',
  cluster: 'Cluster',
};

/** Où aller : une page, et ce qu'il faut y montrer (un champ à éclairer, un flux à ouvrir, un onglet). */
export interface Go {
  page: PageId;
  field?: string;
  open?: string;
  tab?: string;
}
export const useNav = create<{ go: Go; hl: string | null; nonce: number }>(() => ({ go: readHash(), hl: readHash().field ?? null, nonce: 0 }));
function readHash(): Go {
  const [p, q] = decodeURIComponent(location.hash.slice(1)).split('?');
  const page = (p && p in PAGE_LABEL ? p : 'overview') as PageId;
  const o: Go = { page };
  new URLSearchParams(q ?? '').forEach((v, k) => ((o as unknown as Record<string, string>)[k] = v));
  return o;
}
addEventListener('hashchange', () => {
  const g = readHash();
  useNav.setState((s) => ({ go: g, hl: g.field ?? null, nonce: s.nonce + 1 }));
});
export function go(g: Go | PageId) {
  const o = typeof g === 'string' ? { page: g } : g;
  useNav.setState((s) => ({ go: o, hl: o.field ?? null, nonce: s.nonce + 1 }));
  const q = new URLSearchParams();
  if (o.tab) q.set('tab', o.tab);
  history.replaceState(null, '', `#${o.page}${q.size ? `?${q}` : ''}`);
}

// ---------- Les plugins ----------
export interface Plugin {
  id: 'air' | 'livecut' | 'graphics';
  name: string;
  icon: string;
  version: string;
  update?: string;
  archive?: boolean;
  on: boolean;
}
export const PLUGINS: Plugin[] = [
  {
    id: 'air',
    name: 'Air',
    icon: 'recplay',
    version: '1.4.2',
    update: '1.5.0',
    on: true,
  },
  {
    id: 'livecut',
    name: 'LiveCut',
    icon: 'scissors',
    version: '2.0.1',
    on: true,
  },
  {
    id: 'graphics',
    name: 'Graphics',
    icon: 'layers',
    version: '0.9.4',
    archive: true,
    on: true,
  },
];
export const pluginOf = (id?: string) => PLUGINS.find((p) => p.id === id);

// ---------- Les flux ----------
export type Kind = '2110' | 'sdi' | 'ndi' | 'ip' | 'mire' | 'plugin';
export const KIND_LABEL: Record<Kind, string> = {
  '2110': '2110',
  sdi: 'SDI',
  ndi: 'NDI',
  ip: 'IP',
  mire: 'Mires',
  plugin: 'Plugins',
};

const scene = (a: string, b: string) => `radial-gradient(70% 90% at 30% 35%, ${a}, transparent 70%), linear-gradient(160deg, ${b}, #0b0d10)`;
const BARS = 'linear-gradient(90deg,#c0c0c0 0 14%,#c0c000 0 28%,#00c0c0 0 42%,#00c000 0 57%,#c000c0 0 71%,#c00000 0 85%,#0000c0 0)';

/** Une source : une entrée du serveur, une mire, ou une sortie d'un plugin. */
export interface Src {
  id: string;
  name: string;
  kind: Kind;
  /** « DeckLink Quad 2 · SDI 1 », « SRT », … */
  where?: string;
  format?: string;
  plugin?: Plugin['id'];
  pic?: string;
  /** Ce qui arrive vraiment. */
  signal: 'ok' | 'none';
  /** Garder active même sans lien. */
  pin?: boolean;
  addr?: { a: string; b?: string; port: number };
}
export const SOURCES: Src[] = [
  {
    id: 'cam1',
    name: 'CAM 1',
    kind: '2110',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#c9a27a', '#3b4a5a'),
    addr: { a: '239.10.20.1', b: '239.11.20.1', port: 5004 },
  },
  {
    id: 'cam2',
    name: 'CAM 2',
    kind: '2110',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#b48c6a', '#2f3e52'),
    addr: { a: '239.10.20.2', b: '239.11.20.2', port: 5004 },
  },
  {
    id: 'cam3',
    name: 'CAM 3',
    kind: '2110',
    format: '1080i50',
    signal: 'none',
    addr: { a: '239.10.20.3', b: '239.11.20.3', port: 5004 },
  },
  {
    id: 'plateau',
    name: 'Plateau large',
    kind: 'sdi',
    where: 'DeckLink Quad 2 · SDI 1',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#d1b48c', '#4a3b2a'),
  },
  {
    id: 'duplex',
    name: 'Duplex',
    kind: 'sdi',
    where: 'DeckLink Quad 2 · SDI 2',
    format: '720p25',
    signal: 'ok',
    pic: scene('#8aa0b8', '#263445'),
  },
  {
    id: 'q2sdi3',
    name: 'DeckLink Quad 2 · SDI 3',
    kind: 'sdi',
    where: 'DeckLink Quad 2 · SDI 3',
    signal: 'none',
  },
  {
    id: 'ptz',
    name: 'PTZ Plateau',
    kind: 'ndi',
    where: 'PTZ-01 (Plateau)',
    format: '1080p50',
    signal: 'ok',
    pic: scene('#9fb59a', '#2a3a2c'),
  },
  {
    id: 'lyon',
    name: 'Correspondant Lyon',
    kind: 'ip',
    where: 'SRT',
    format: '1080p25',
    signal: 'ok',
    pic: scene('#c08a7a', '#3a2626'),
  },
  {
    id: 'rtmp',
    name: 'RTMP Régions',
    kind: 'ip',
    where: 'RTMP',
    signal: 'none',
  },
  {
    id: 'barres',
    name: 'Barres',
    kind: 'mire',
    format: '1080i50',
    signal: 'ok',
    pic: BARS,
  },
  {
    id: 'air/p1',
    name: 'Player 1',
    kind: 'plugin',
    plugin: 'air',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#7a8fa8', '#1e2733'),
  },
  {
    id: 'air/p2',
    name: 'Player 2',
    kind: 'plugin',
    plugin: 'air',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#8fa87a', '#1f2a1a'),
  },
  {
    id: 'livecut/pgm',
    name: 'PGM',
    kind: 'plugin',
    plugin: 'livecut',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#c9a27a', '#3b4a5a'),
  },
  {
    id: 'graphics/a',
    name: 'PGM A',
    kind: 'plugin',
    plugin: 'graphics',
    format: '1080i50',
    signal: 'ok',
    pic: scene('#5a7bd1', '#141c33'),
  },
];

/** Une destination : une sortie du serveur, ou une entrée d'un plugin. */
export interface Dst {
  id: string;
  name: string;
  kind: Exclude<Kind, 'mire'>;
  where?: string;
  format?: string;
  plugin?: Plugin['id'];
  /** Une sortie SDI garde le noir et le calage sans source. */
  keep?: boolean;
  addr?: { a: string; b?: string; port: number };
}
export const DESTS: Dst[] = [
  {
    id: 'pgm',
    name: 'PGM',
    kind: '2110',
    format: '1080i50',
    addr: { a: '239.10.1.1', b: '239.11.1.1', port: 5004 },
  },
  {
    id: 'retour',
    name: 'Retour plateau',
    kind: '2110',
    format: '1080i50',
    addr: { a: '239.10.1.2', b: '239.11.1.2', port: 5004 },
  },
  {
    id: 'aux1',
    name: 'Aux 1',
    kind: '2110',
    format: '1080i50',
    addr: { a: '239.10.1.3', b: '239.11.1.3', port: 5004 },
  },
  {
    id: 'd2sdi1',
    name: 'DeckLink Duo 2 · SDI 1',
    kind: 'sdi',
    where: 'DeckLink Duo 2 · SDI 1',
    format: '1080i50',
    keep: true,
  },
  {
    id: 'd2sdi2',
    name: 'DeckLink Duo 2 · SDI 2',
    kind: 'sdi',
    where: 'DeckLink Duo 2 · SDI 2',
    format: '1080i50',
    keep: true,
  },
  {
    id: 'q2sdi4',
    name: 'DeckLink Quad 2 · SDI 4',
    kind: 'sdi',
    where: 'DeckLink Quad 2 · SDI 4',
    format: '1080i50',
    keep: true,
  },
  {
    id: 'habillage',
    name: 'Habillage',
    kind: 'ndi',
    where: 'STRATA-01 (Habillage)',
    format: '1080i50',
  },
  {
    id: 'diffusion',
    name: 'Diffusion',
    kind: 'ip',
    where: 'SRT',
    format: '1080i50',
  },
  {
    id: 'youtube',
    name: 'YouTube',
    kind: 'ip',
    where: 'RTMP',
    format: '1080p25',
  },
  { id: 'livecut/c1', name: 'Cam 1', kind: 'plugin', plugin: 'livecut' },
  { id: 'livecut/c2', name: 'Cam 2', kind: 'plugin', plugin: 'livecut' },
  { id: 'livecut/c3', name: 'Cam 3', kind: 'plugin', plugin: 'livecut' },
  { id: 'livecut/c4', name: 'Cam 4', kind: 'plugin', plugin: 'livecut' },
  { id: 'air/r1', name: 'Rec 1', kind: 'plugin', plugin: 'air' },
  { id: 'graphics/i1', name: 'Entrée 1', kind: 'plugin', plugin: 'graphics' },
];
export const srcOf = (id?: string) => SOURCES.find((s) => s.id === id);
export const dstOf = (id?: string) => DESTS.find((d) => d.id === id);
/** « LiveCut · PGM » pour un plugin, le nom sinon. */
export const fullName = (f: { name: string; plugin?: string }) => (f.plugin ? `${pluginOf(f.plugin)!.name} · ${f.name}` : f.name);

// ---------- L'antenne : immédiat ----------
interface Live {
  /** destination → source */
  routes: Record<string, string>;
  /** marche / arrêt (sources et destinations) */
  on: Record<string, boolean>;
}
export const useLive = create<Live>(() => ({
  routes: {
    pgm: 'livecut/pgm',
    retour: 'duplex',
    aux1: '',
    d2sdi1: 'air/p1',
    d2sdi2: '',
    q2sdi4: 'barres',
    habillage: 'graphics/a',
    diffusion: 'livecut/pgm',
    youtube: 'livecut/pgm',
    'livecut/c1': 'cam1',
    'livecut/c2': 'cam2',
    'livecut/c3': 'cam3',
    'livecut/c4': 'lyon',
    'air/r1': 'plateau',
    'graphics/i1': '',
  },
  on: { youtube: false, rtmp: false },
}));
export const isOn = (l: Live, id: string) => l.on[id] !== false;
export const usersOf = (l: Live, src: string) => DESTS.filter((d) => l.routes[d.id] === src);

export type Tone = 'ok' | 'warn' | 'bad' | 'off';
/** L'état d'un flux, le même partout (liste, routage, fenêtre) : pastille, mot, cause. */
export interface State {
  tone: Tone;
  label: string;
  cause?: string;
  /** Où le régler. */
  fix?: Go;
}

export function srcState(l: Live, s: Src): State {
  if (!isOn(l, s.id)) return { tone: 'off', label: 'Coupée' };
  if (s.kind === 'plugin') return { tone: 'ok', label: 'Envoie', cause: fmtOf(s) };
  const used = usersOf(l, s.id).length > 0;
  if (!used && !s.pin && s.kind !== 'sdi' && s.kind !== 'mire') return { tone: 'off', label: 'En veille', cause: 'Non reliée' };
  if (s.signal === 'none') {
    if (s.kind === '2110')
      return {
        tone: 'bad',
        label: 'Rien n’arrive',
        cause: 'Aucun paquet sur A ni B',
        fix: { page: 'entrees', open: s.id },
      };
    return {
      tone: 'warn',
      label: 'Pas de signal',
      cause: s.kind === 'sdi' ? 'Rien sur le connecteur' : undefined,
    };
  }
  return { tone: 'ok', label: 'Reçue', cause: fmtOf(s) };
}

export function dstState(l: Live, d: Dst): State {
  if (!isOn(l, d.id)) return { tone: 'off', label: 'Arrêtée' };
  const s = srcOf(l.routes[d.id]);
  if (d.kind === 'plugin') {
    if (!s) return { tone: 'off', label: 'Libre' };
    const st = srcState(l, s);
    return st.tone === 'ok'
      ? { tone: 'ok', label: 'Reçoit' }
      : {
          tone: 'warn',
          label: 'Noir',
          cause: `${fullName(s)} : ${st.label.toLowerCase()}`,
        };
  }
  if (!s) return d.keep ? { tone: 'off', label: 'Noir', cause: 'Sans source · gardée active' } : { tone: 'off', label: 'Arrêtée', cause: 'Non reliée' };
  if (d.kind === 'ndi')
    return {
      tone: 'warn',
      label: 'Arrêtée',
      cause: 'NDI n’est pas installé',
      fix: { page: 'fonctions', field: 'fn.ndi' },
    };
  const st = srcState(l, s);
  if (st.tone === 'off' || st.tone === 'bad' || s.signal === 'none')
    return {
      tone: 'warn',
      label: 'Noir',
      cause: `${fullName(s)} : ${st.label.toLowerCase()}`,
    };
  const a = fmtOf(s);
  const b = fmtOf(d);
  if (a && b && a !== b)
    return {
      tone: 'warn',
      label: 'Noir',
      cause: `La source est en ${a}, la sortie en ${b}`,
      fix: { page: 'sorties', open: d.id },
    };
  return { tone: 'ok', label: 'Envoie', cause: b };
}

// ---------- La configuration : en attente ----------
type V = string | number | boolean;
export interface Meta {
  page: PageId;
  path: string;
  field: string;
  show?: (v: V) => string;
}
interface Cfg {
  saved: Record<string, V>;
  vals: Record<string, V>;
  meta: Record<string, Meta>;
}
export const CFG0: Record<string, V> = {
  'srv.name': 'strata-01',
  'srv.tz': 'Europe/Paris',
  'srv.https': true,
  'ptp.profile': 'smpte',
  'ptp.domain': 127,
  'ptp.house': '1080i50',
  'ntp.servers': 'ntp1.regie.local, ntp2.regie.local',
  'tc.source': 'ptp',
  'tc.offset': 0,
  'sdi.q2.sync': 'ref',
  'sdi.q2.lines': 0,
  'sdi.q2.px': 0,
  'sdi.d2.sync': 'int',
  'sdi.d2.lines': 0,
  'sdi.d2.px': 0,
  'sto.warn': 75,
  'sto.crit': 90,
  'sto.stop': true,
  'sto.stopAt': 97,
  'notif.mail': true,
  'notif.smtp': 'smtp.regie.local:587',
  'notif.to': 'technique@regie.local',
  'notif.hook': false,
  'notif.hookUrl': '',
  'notif.snmp': true,
  'notif.community': 'strata',
  'notif.level': 'warn',
  'fn.ndi': false,
  'fn.2110': true,
  'fn.ip': true,
  'fn.mxl': true,
  'fn.ai': true,
  'maj.auto': false,
  'maj.channel': 'stable',
  'dir.on': true,
  'dir.url': 'https://sso.regie.local',
  'dir.client': 'strata-core',
};
// Système › Réseau : le rôle de chaque interface (le seul endroit où il se règle).
export const NICS: {
  card: string;
  list: {
    id: string;
    kind?: string;
    addr: string;
    speed: string;
    up: boolean;
    mtu: number;
    warn?: string;
  }[];
}[] = [
  {
    card: 'Mellanox ConnectX-6',
    list: [
      {
        id: 'ens2f0',
        kind: 'SFP',
        addr: '192.168.110.20/24',
        speed: '25 Gb/s',
        up: true,
        mtu: 9000,
      },
      {
        id: 'ens2f1',
        kind: 'SFP',
        addr: '192.168.120.20/24',
        speed: '25 Gb/s',
        up: true,
        mtu: 9000,
      },
    ],
  },
  {
    card: 'Intel E810',
    list: [
      {
        id: 'ens3f0',
        kind: 'SFP',
        addr: '192.168.210.20/24',
        speed: '100 Gb/s',
        up: true,
        mtu: 9000,
      },
      {
        id: 'ens3f1',
        kind: 'SFP',
        addr: '—',
        speed: 'Pas de lien',
        up: false,
        mtu: 1500,
      },
    ],
  },
  {
    card: 'Intel I350',
    list: [
      {
        id: 'ens4f0',
        addr: '10.0.0.20/24',
        speed: '1 Gb/s',
        up: true,
        mtu: 1500,
      },
      {
        id: 'ens4f1',
        addr: '10.0.1.20/24',
        speed: '1 Gb/s',
        up: true,
        mtu: 1500,
      },
    ],
  },
  {
    card: 'Carte mère',
    list: [
      {
        id: 'eno1',
        addr: '192.168.130.20/24',
        speed: '1 Gb/s',
        up: true,
        mtu: 1500,
        warn: '1,1 Gb/s demandés',
      },
    ],
  },
];
Object.assign(CFG0, {
  'role.ens2f0': '',
  'role.ens2f1': 'B',
  'role.ens3f0': 'NDI',
  'role.ens3f1': '',
  'role.ens4f0': 'Gestion',
  'role.ens4f1': 'PTP',
  'role.eno1': 'A',
});

// Système › Cartes vidéo : le sens de chaque connecteur.
export const CARDS = [
  { id: 'q2', name: 'DeckLink Quad 2', n: 8, ref: '1080i50' as string | null },
  { id: 'd2', name: 'DeckLink Duo 2', n: 4, ref: null as string | null },
];
for (const c of CARDS) for (let i = 1; i <= c.n; i++) CFG0[`sdi.${c.id}.c${i}`] = (c.id === 'q2' ? i === 4 : i <= 2) ? 'out' : 'in';

// Système › Stockage : les espaces des plugins.
Object.assign(CFG0, {
  'sto.air.place': 'data',
  'sto.air.limit': 500,
  'sto.livecut.place': 'nas',
  'sto.livecut.limit': 1000,
  'sto.graphics.place': 'data',
  'sto.graphics.limit': 50,
});

// Accès : les groupes, leurs plugins et leurs droits.
export const RIGHTS: Record<string, string[]> = {
  air: ['Lire', 'Programmer', 'Supprimer'],
  livecut: ['Créer des clips', 'Exporter', 'Mélanger'],
  graphics: ['Modifier les modèles', 'Envoyer à l’antenne'],
};
export const GROUPS = [
  {
    id: 'realisation',
    name: 'Réalisation',
    members: ['Julie Martin', 'Marc Dubois', 'Sofia Benali', 'Paul Girard'],
  },
  {
    id: 'technique',
    name: 'Technique',
    members: ['Hugo Lefèvre', 'Nina Roche', 'Admin'],
  },
  {
    id: 'journalistes',
    name: 'Journalistes',
    members: ['Léa Morel', 'Yanis Haddad', 'Claire Petit', 'Tom Garnier', 'Inès Faure', 'Hélène Blanc'],
  },
];
const grant = (g: string, p: string, rights: string[]) => {
  CFG0[`grp.${g}.${p}`] = true;
  for (const r of RIGHTS[p]) CFG0[`grp.${g}.${p}.${r}`] = rights.includes(r);
};
for (const g of GROUPS)
  for (const p of Object.keys(RIGHTS)) {
    CFG0[`grp.${g.id}.${p}`] = false;
    for (const r of RIGHTS[p]) CFG0[`grp.${g.id}.${p}.${r}`] = false;
  }
grant('realisation', 'air', ['Lire', 'Programmer']);
grant('realisation', 'livecut', RIGHTS.livecut);
grant('realisation', 'graphics', ['Envoyer à l’antenne']);
for (const p of Object.keys(RIGHTS)) grant('technique', p, RIGHTS[p]);
grant('journalistes', 'livecut', ['Créer des clips']);

for (const f of [...SOURCES, ...DESTS]) {
  CFG0[`flow.${f.id}.name`] = f.name;
  if (f.format) CFG0[`flow.${f.id}.format`] = f.format;
  if (f.addr) {
    CFG0[`flow.${f.id}.a`] = f.addr.a;
    CFG0[`flow.${f.id}.b`] = f.addr.b ?? '';
    CFG0[`flow.${f.id}.port`] = f.addr.port;
  }
}
export const useCfg = create<Cfg>(() => ({
  saved: { ...CFG0 },
  vals: { ...CFG0 },
  meta: {},
}));
/** Le format enregistré d'un flux (l'état se calcule sur ce qui est enregistré). */
const fmtOf = (f: { id: string; format?: string }) => (useCfg.getState().saved[`flow.${f.id}.format`] as string | undefined) ?? f.format;
export const showV = (v: V | undefined) => (v === true ? 'Oui' : v === false ? 'Non' : v === '' || v === undefined ? '—' : String(v));

/** Un réglage : sa valeur, la changer (en attente), et ce qu'il faut pour les repères ambre. */
export function useSetting<T extends V>(key: string, meta: Meta) {
  const v = useCfg((s) => s.vals[key]) as T;
  const was = useCfg((s) => s.saved[key]) as T;
  const set = (n: T) =>
    useCfg.setState((s) => ({
      vals: { ...s.vals, [key]: n },
      meta: { ...s.meta, [key]: meta },
    }));
  const changed = v !== was ? { old: (meta.show ?? showV)(was), revert: () => set(was) } : undefined;
  return { v, set, changed };
}
export const isChanged = (c: Cfg, k: string) => c.vals[k] !== c.saved[k];
export function pendingOf(c: Cfg, page?: PageId) {
  return Object.keys(c.vals).filter((k) => isChanged(c, k) && (!page || c.meta[k]?.page === page));
}
export const usePending = (page?: PageId) => useCfg((c) => pendingOf(c, page).length);

/** Les objets créés (groupes, serveurs…), en attente eux aussi. */
export interface Added {
  key: string;
  page: PageId;
  path: string;
  label: string;
}
export const useAdded = create<{ list: Added[]; saved: Added[] }>(() => ({
  list: [],
  saved: [],
}));
export const useAddedCount = (page?: PageId) => useAdded((a) => a.list.filter((x) => !a.saved.includes(x) && (!page || x.page === page)).length);
export function add(x: Added) {
  useAdded.setState((a) => ({ list: [...a.list, x] }));
}
export const isNew = (key: string) => {
  const a = useAdded.getState();
  return a.list.some((x) => x.key === key) && !a.saved.some((x) => x.key === key);
};

export function saveAll() {
  useCfg.setState((s) => ({ saved: { ...s.vals } }));
  useAdded.setState((a) => ({ saved: [...a.list] }));
}
export function discardAll() {
  useCfg.setState((s) => ({ vals: { ...s.saved } }));
  useAdded.setState((a) => ({ list: [...a.saved] }));
}

// ---------- Les alertes en cours ----------
export interface Alert {
  id: string;
  tone: 'warn' | 'bad';
  what: string;
  where: string;
  since: string;
  fix: Go;
  detail?: string;
}
export const ALERTS: Alert[] = [
  {
    id: 'disk',
    tone: 'bad',
    what: 'Disque / rempli à 93 %',
    where: 'Stockage',
    since: '09:12',
    fix: { page: 'stockage', field: 'sto.warn' },
  },
  {
    id: 'fmt',
    tone: 'warn',
    what: 'Retour plateau : la source est en 720p25, la sortie en 1080i50',
    where: 'Sorties',
    since: '10:03',
    fix: { page: 'sorties', open: 'retour' },
  },
  {
    id: 'cam3',
    tone: 'warn',
    what: 'CAM 3 : rien n’arrive sur A ni B',
    where: 'Entrées',
    since: '10:20',
    fix: { page: 'entrees', open: 'cam3' },
  },
  {
    id: 'eno1',
    tone: 'warn',
    what: 'Port A (eno1) : 1,1 Gb/s demandés sur un lien de 1 Gb/s',
    where: 'Réseau',
    since: '08:47',
    fix: { page: 'reseau', field: 'role.eno1' },
  },
  {
    id: 'mxl',
    tone: 'warn',
    what: 'MXL ne se charge pas : images non partagées avec les plugins',
    where: 'Fonctions',
    since: '08:30',
    fix: { page: 'fonctions', field: 'fn.mxl' },
    detail: 'libmxl.so: cannot open shared object file: No such file or directory',
  },
  {
    id: 'ndi',
    tone: 'warn',
    what: 'Habillage : NDI n’est pas installé',
    where: 'Sorties',
    since: '08:30',
    fix: { page: 'fonctions', field: 'fn.ndi' },
  },
];
