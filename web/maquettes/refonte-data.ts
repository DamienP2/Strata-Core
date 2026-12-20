// Maquette « refonte » : les données factices et l'état partagé (la page montrée, les changements en
// attente, les mises à jour). Voir refonte.tsx.
import { useEffect, useState } from 'react';
import { create } from 'zustand';

// ---------- La page montrée ----------
export type PageId = string;
export const useNav = create<{ page: PageId }>(() => ({ page: 'serveur' }));
export const go = (page: PageId) => {
  useNav.setState({ page });
  document.querySelector('.st-page-main')?.scrollTo({ top: 0 });
};

/** Les quatre vues de la maquette (le choix discret en haut). */
export const VIEWS = [
  { id: 'serveur', label: "Vue d'ensemble" },
  { id: 'regies', label: 'Régies' },
  { id: 'groupes', label: 'Groupes' },
  { id: 'mises-a-jour', label: 'Mises à jour' },
];

// ---------- Les changements en attente (Annuler / Enregistrer du Core) ----------
type Undo = () => void;
export const usePending = create<{ undo: Undo[]; at: Record<string, number> }>(() => ({ undo: [], at: {} }));
/** Note un changement de la page `page` ; `undo` le défait (Annuler). */
export function note(page: string, undo: Undo) {
  usePending.setState((s) => ({ undo: [...s.undo, undo], at: { ...s.at, [page]: (s.at[page] ?? 0) + 1 } }));
}
export function discardAll() {
  const u = usePending.getState().undo;
  for (let i = u.length - 1; i >= 0; i--) u[i]();
  usePending.setState({ undo: [], at: {} });
}
export function saveAll() {
  usePending.setState({ undo: [], at: {} });
  for (const f of onSave) f();
}
const onSave: (() => void)[] = [];
export const whenSaved = (f: () => void) => onSave.push(f);

// ---------- Le temps qui passe (les valeurs en direct) ----------
export function useTick(ms = 2000) {
  const [n, setN] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setN((x) => x + 1), ms);
    return () => clearInterval(id);
  }, [ms]);
  return n;
}
/** Une valeur qui bouge doucement autour de `base` (±`amp`, en part). */
export const wobble = (base: number, amp: number, k: number, seed = 0) => base * (1 + amp * (Math.sin(k * 0.7 + seed) * 0.6 + Math.sin(k * 1.9 + seed * 3) * 0.4));
/** Les 30 dernières valeurs (10 min à 20 s). */
export const history = (base: number, amp: number, k: number, seed = 0) => Array.from({ length: 30 }, (_, i) => wobble(base, amp, k - 29 + i, seed));

// ---------- Les plugins ----------
export interface App {
  id: string;
  name: string;
  icon: string;
  version: string;
  latest?: string;
  notes?: string[];
  on: boolean;
}
export const APPS: App[] = [
  { id: 'call', name: 'Call', icon: 'phone', version: '1.4.2', on: true },
  { id: 'graphics', name: 'Graphics', icon: 'layers', version: '3.1.0', latest: '3.1.2', notes: ['Playlists : reprise après coupure', 'Polices variables'], on: true },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors', version: '2.3.4', latest: '2.4.0', notes: ['Export MXF OP1a', 'Clips : marqueurs de chapitre', 'Correctif : timecode après minuit'], on: true },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid', version: '1.9.1', on: true },
  { id: 'newsroom', name: 'Newsroom', icon: 'newspaper', version: '2.0.3', on: true },
  { id: 'recplay', name: 'RecPlay', icon: 'recplay', version: '1.6.2', on: true },
  { id: 'restream', name: 'Restream', icon: 'radio', version: '0.9.8', latest: '1.0.0', notes: ['SRT en mode écoute', 'Plusieurs destinations par flux'], on: false },
];
export const appOf = (id: string) => APPS.find((a) => a.id === id)!;

// ---------- Les mises à jour ----------
export type SysFiles = 'ok' | 'running' | 'failed' | 'installer' | 'restart';
export interface HistLine {
  at: number;
  what: string;
  icon?: string;
  from: string;
  to: string;
  ok: boolean;
}
const H = 3600 * 1000;
const D = 24 * H;
const now = Date.now();
export interface UpdState {
  core: { version: string; latest?: string; notes: string[] };
  apps: Record<string, { version: string; latest?: string }>;
  system: { nvidia: string; nvidiaNext?: string; kernel: string; kernelNext?: string };
  sysfiles: SysFiles;
  checkedAt: number;
  daily: boolean;
  key: boolean;
  /** Ce qui se met à jour : son id (core, system, un plugin) et l'avancement (0–1). */
  jobs: Record<string, number>;
  hist: HistLine[];
}
export const useUpd = create<UpdState>(() => ({
  core: {
    version: '1.8.4',
    latest: '1.9.0',
    notes: ['Routage : liens par glisser-déposer', 'Entrées SDI : aperçu dans la fenêtre', 'Serveurs de fichiers', 'Mires : incrustation de logo animé', 'Correctif : PTP en DPDK après redémarrage'],
  },
  apps: Object.fromEntries(APPS.map((a) => [a.id, { version: a.version, latest: a.latest }])),
  system: { nvidia: '580.95.05', nvidiaNext: '580.105.08', kernel: '6.8.0-49', kernelNext: '6.8.0-51' },
  sysfiles: 'ok',
  checkedAt: now - 12 * 60 * 1000,
  daily: true,
  key: true,
  jobs: {},
  hist: [
    { at: now - 2 * D - 3 * H, what: 'Strata Core', from: '1.8.3', to: '1.8.4', ok: true },
    { at: now - 2 * D - 3 * H + 120000, what: 'Fichiers du système', from: '1.8.3', to: '1.8.4', ok: true },
    { at: now - 6 * D, what: 'RecPlay', icon: 'recplay', from: '1.6.1', to: '1.6.2', ok: true },
    { at: now - 9 * D, what: 'Noyau', from: '6.8.0-47', to: '6.8.0-49', ok: true },
    { at: now - 13 * D, what: 'Multiview', icon: 'layout-grid', from: '1.9.0', to: '1.9.1', ok: false },
    { at: now - 13 * D + 600000, what: 'Multiview', icon: 'layout-grid', from: '1.9.0', to: '1.9.1', ok: true },
  ],
}));
/** Ce qui attend : le Core, les plugins, le système. */
export function pendingUpdates(s: UpdState) {
  const apps = APPS.filter((a) => s.apps[a.id].latest);
  const sys = !!(s.system.nvidiaNext || s.system.kernelNext);
  return { core: !!s.core.latest, apps, sys, n: (s.core.latest ? 1 : 0) + apps.length + (sys ? 1 : 0) };
}

// ---------- Les régies ----------
export type Cat = 'play' | 'rec' | 'gfx' | 'str';
export interface Item {
  key: string;
  plugin: string;
  name: string;
  tag?: string;
  cat: Cat;
}
export const ITEMS: Item[] = [
  { key: 'graphics/pgm-a', plugin: 'graphics', name: 'PGM A', cat: 'gfx' },
  { key: 'graphics/pgm-b', plugin: 'graphics', name: 'PGM B', cat: 'gfx' },
  { key: 'graphics/pgm-c', plugin: 'graphics', name: 'PGM C', cat: 'gfx' },
  { key: 'livecut/in1', plugin: 'livecut', name: 'Ingest 1', cat: 'rec' },
  { key: 'livecut/in2', plugin: 'livecut', name: 'Ingest 2', cat: 'rec' },
  { key: 'livecut/in3', plugin: 'livecut', name: 'Ingest 3', cat: 'rec' },
  { key: 'recplay/p1', plugin: 'recplay', name: 'Player 1', tag: 'SDI', cat: 'play' },
  { key: 'recplay/p2', plugin: 'recplay', name: 'Player 2', tag: 'SDI', cat: 'play' },
  { key: 'recplay/p3', plugin: 'recplay', name: 'Player 3', tag: 'NDI', cat: 'play' },
  { key: 'recplay/p4', plugin: 'recplay', name: 'Player 4', tag: '2110', cat: 'play' },
  { key: 'recplay/r1', plugin: 'recplay', name: 'Rec 1', cat: 'rec' },
  { key: 'recplay/r2', plugin: 'recplay', name: 'Rec 2', cat: 'rec' },
  { key: 'restream/st1', plugin: 'restream', name: 'Stream 1', tag: 'SRT', cat: 'str' },
  { key: 'restream/st2', plugin: 'restream', name: 'Stream 2', tag: 'RTMP', cat: 'str' },
];
export interface Station {
  id: string;
  name: string;
  online: boolean;
  here?: boolean;
}
export const STATIONS: Station[] = [
  { id: 'st1', name: 'Réal A', online: true, here: true },
  { id: 'st2', name: 'Scripte A', online: true },
  { id: 'st3', name: 'Truquiste A', online: false },
  { id: 'st4', name: 'Réal B', online: true },
  { id: 'st5', name: 'Scripte B', online: false },
  { id: 'st6', name: 'Habillage', online: true },
];
export interface Seat {
  id: string;
  apps: string[];
}
export interface Room {
  id: string;
  name: string;
  items: string[];
  seats: Seat[];
}
const ROOM_APPS = ['graphics', 'livecut', 'recplay', 'restream', 'call'];
export const ROOM_PLUGINS = ROOM_APPS;
export const useRooms = create<{ rooms: Room[] }>(() => ({
  rooms: [
    {
      id: 'a',
      name: 'Régie A',
      items: ['graphics/pgm-a', 'livecut/in1', 'livecut/in2', 'recplay/p1', 'recplay/p2', 'recplay/r1'],
      seats: [
        { id: 'st1', apps: ['graphics', 'livecut', 'recplay', 'call'] },
        { id: 'st2', apps: ['livecut', 'recplay'] },
        { id: 'st3', apps: ['graphics'] },
      ],
    },
    {
      id: 'b',
      name: 'Régie B',
      items: ['graphics/pgm-b', 'recplay/p3', 'recplay/r2', 'restream/st1'],
      seats: [
        { id: 'st4', apps: ['graphics', 'recplay', 'restream', 'call'] },
        { id: 'st5', apps: ['recplay'] },
      ],
    },
    { id: 'c', name: 'Studio 3', items: [], seats: [] },
  ],
}));

// ---------- Les groupes et leurs droits ----------
export interface Right {
  id: string;
  name: string;
  rubric?: string;
  /** Le droit d'accès de sa rubrique (son interrupteur). */
  access?: boolean;
}
export const RIGHTS: Record<string, Right[]> = {
  call: [
    { id: 'take', name: 'Prendre un appel' },
    { id: 'air', name: "Mettre à l'antenne" },
    { id: 'book', name: 'Carnet de contacts' },
  ],
  graphics: [
    { id: 'play', name: "Lancer à l'antenne" },
    { id: 'playlist', name: 'Gérer les playlists' },
    { id: 'templates', name: 'Modifier les modèles' },
    { id: 'data', name: 'Sources de données' },
  ],
  livecut: [
    { id: 'clips.access', name: 'Accès', rubric: 'Clips', access: true },
    { id: 'clips.create', name: 'Créer des clips', rubric: 'Clips' },
    { id: 'clips.delete', name: 'Supprimer des clips', rubric: 'Clips' },
    { id: 'clips.export', name: 'Exporter', rubric: 'Clips' },
    { id: 'rec.access', name: 'Accès', rubric: 'Enregistrements', access: true },
    { id: 'rec.plan', name: 'Programmer', rubric: 'Enregistrements' },
    { id: 'rec.stop', name: 'Arrêter', rubric: 'Enregistrements' },
    { id: 'keep', name: 'Durée de conservation', rubric: 'Stockage' },
  ],
  multiview: [],
  newsroom: [
    { id: 'edit', name: 'Éditer les conducteurs' },
    { id: 'valid', name: 'Valider' },
    { id: 'mos', name: 'Objets MOS' },
  ],
  recplay: [
    { id: 'play.access', name: 'Accès', rubric: 'Lecture', access: true },
    { id: 'play.load', name: 'Charger', rubric: 'Lecture' },
    { id: 'play.run', name: 'Lancer', rubric: 'Lecture' },
    { id: 'rec.access', name: 'Accès', rubric: 'Enregistrement', access: true },
    { id: 'rec.start', name: 'Démarrer', rubric: 'Enregistrement' },
    { id: 'rec.stop', name: 'Arrêter', rubric: 'Enregistrement' },
    { id: 'rec.delete', name: 'Supprimer', rubric: 'Enregistrement' },
  ],
  restream: [
    { id: 'run', name: 'Démarrer et arrêter' },
    { id: 'dest', name: 'Modifier les destinations' },
  ],
};
export interface User {
  id: string;
  name: string;
  login: string;
  admin?: boolean;
  sso?: boolean;
  off?: boolean;
}
export const USERS: User[] = [
  { id: 'u1', name: 'Claire Martin', login: 'cmartin', sso: true },
  { id: 'u2', name: 'Julien Morel', login: 'jmorel', sso: true },
  { id: 'u3', name: 'Sophie Bernard', login: 'sbernard' },
  { id: 'u4', name: 'Karim Haddad', login: 'khaddad', admin: true },
  { id: 'u5', name: 'Léa Fontaine', login: 'lfontaine', sso: true },
  { id: 'u6', name: 'Thomas Petit', login: 'tpetit', off: true },
  { id: 'u7', name: 'Nadia Roux', login: 'nroux' },
  { id: 'u8', name: 'Hugo Lambert', login: 'hlambert', sso: true },
];
export interface Group {
  id: string;
  name: string;
  directory: string[];
  members: string[];
  /** Par plugin : l'accès et les droits donnés. */
  access: Record<string, boolean>;
  rights: Record<string, string[]>;
}
const all = (app: string) => RIGHTS[app].map((r) => r.id);
export const useGroups = create<{ groups: Group[] }>(() => ({
  groups: [
    {
      id: 'g1',
      name: 'Réalisation',
      directory: ['/Realisateurs'],
      members: ['u1', 'u2', 'u5'],
      access: { call: true, graphics: true, livecut: true, multiview: true, newsroom: false, recplay: true, restream: false },
      rights: {
        call: ['take', 'air'],
        graphics: ['play', 'playlist'],
        livecut: ['clips.access', 'clips.create', 'clips.export', 'rec.access', 'rec.plan', 'rec.stop'],
        recplay: ['play.access', 'play.load', 'play.run', 'rec.access', 'rec.start', 'rec.stop'],
        newsroom: [],
        restream: [],
      },
    },
    {
      id: 'g2',
      name: 'Montage',
      directory: ['/Monteurs'],
      members: ['u8', 'u3'],
      access: { call: false, graphics: false, livecut: true, multiview: true, newsroom: false, recplay: true, restream: false },
      rights: { livecut: all('livecut'), recplay: ['play.access', 'play.load'], call: [], graphics: [], newsroom: [], restream: [] },
    },
    {
      id: 'g3',
      name: 'Technique',
      directory: ['/Ingenierie'],
      members: ['u4', 'u7'],
      access: { call: true, graphics: true, livecut: true, multiview: true, newsroom: true, recplay: true, restream: true },
      rights: Object.fromEntries(Object.keys(RIGHTS).map((k) => [k, all(k)])),
    },
    {
      id: 'g4',
      name: 'Rédaction',
      directory: ['/Journalistes'],
      members: ['u3', 'u6'],
      access: { call: false, graphics: false, livecut: true, multiview: false, newsroom: true, recplay: false, restream: false },
      rights: { newsroom: ['edit', 'mos'], livecut: ['clips.access', 'clips.create'], call: [], graphics: [], recplay: [], restream: [] },
    },
    { id: 'g5', name: 'Invités', directory: [], members: [], access: {}, rights: {} },
  ] as Group[],
}));
