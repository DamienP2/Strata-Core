// Maquette : Réglages › Matériel › Synchro, simplifiée. Quatre onglets (ceux du Core, soulignés) :
// « État » : le verdict (Synchronisé / À vérifier / Problème) et sa cause, la chaîne Grandmaster → Horloge
// du serveur → Cartes (REF) → Sorties, et les obligations de ce que le Core utilise (ST 2110 : PTP ; SDI :
// REF ; NDI : l'heure du serveur), avec le correctif quand il y en a un ; « Réglages » : la source de
// l'heure (Auto / PTP / NTP) et ses seuls champs utiles, la cadence et le timecode maison, par les
// changements en suspens du Core ; « Surveillance » : l'écart au grandmaster, les REF des cartes, les
// images répétées ou sautées, les événements ; « Avancé » : le profil PTP, l'état de ptp4l, les fichiers
// écrits pour le système. La liste discrète en haut change le site montré.
// Faite avec les vrais composants et le vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-synchro.mjs en un seul fichier : docs/maquettes/synchro.html.
import { Fragment, StrictMode, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Activity, Archive, ArrowLeftRight, ArrowRight, BellRing, BrainCircuit, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort, FileCode2, FileCog, FlaskConical, Gauge, Globe,
  Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, ListChecks, MonitorPlay, MonitorUp, Moon, Network, Newspaper, Plus, RefreshCw, RotateCcw, Save, ScrollText,
  Server as ServersIcon, ServerCog, Settings as SettingsIcon, Sun, Timer, ToggleRight, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { ChangeTag, DialogHost, Dropdown, Field, Modal, NavItem, NavSection, NumberField, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t, toast, type FieldChange } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Bento, Tile } from '../src/settings/Bento';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { TagInput } from '../src/settings/TagInput';
import { Kv, State } from '../src/settings/hardware/bits';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type Tone = 'ok' | 'warn' | 'bad';
type Source = 'auto' | 'ptp' | 'ntp';
type Rate = '25' | '29.97' | '30' | '24' | '23.98';
type Profile = 'st2059' | 'aes67' | 'default';
type TcTime = 'local' | 'utc' | 'fixed';

/** Les réglages (ceux du Core : `clock`, `ptp`, et le rôle PTP d'une carte réseau). */
interface Cfg {
  source: Source;
  iface: string;
  domain: number;
  profile: Profile;
  ntp: string[];
  rate: Rate;
  tcTime: TcTime;
  fixedMinutes: number;
  dropFrame: boolean;
  dailyJam: string;
}

interface Nic {
  name: string;
  model: string;
  /** Une horloge matérielle : horodatage par la carte. */
  phc: boolean;
  /** Des annonces PTP y sont entendues. */
  hears: boolean;
}
interface Gm {
  id: string;
  domain: number;
  /** Son adresse, s'il sert aussi le NTP. */
  ntp: string;
}
interface SdiCard {
  id: string;
  name: string;
  model: string;
  /** Le format vu sur l'entrée REF (null : pas de signal). */
  ref: string | null;
  /** La famille de la REF : celle de la cadence maison qu'elle peut tenir. */
  fam: string;
}
interface Out {
  id: string;
  kind: 'sdi' | 'st2110' | 'ndi';
  name: string;
  card?: string;
  rep?: number;
  skip?: number;
}
interface Ev {
  at: string;
  tone?: Tone;
  text: string;
}
interface World {
  id: string;
  label: string;
  /** Une machine virtuelle (Proxmox). */
  vm?: boolean;
  nics: Nic[];
  gm: Gm;
  cards: SdiCard[];
  outs: Out[];
  /** Ce que le Core utilise. */
  uses: { st2110: boolean; sdi: boolean; ndi: boolean };
  cfg: Cfg;
  events: Ev[];
}

const GM: Gm = { id: 'ec4670.fffe.0a1b2c', domain: 127, ntp: '10.0.0.1' };
const CFG: Cfg = { source: 'auto', iface: 'ens2f0', domain: 127, profile: 'st2059', ntp: ['10.0.0.1'], rate: '25', tcTime: 'local', fixedMinutes: 60, dropFrame: true, dailyJam: '00:00' };
const NICS: Nic[] = [
  { name: 'ens2f0', model: 'Mellanox ConnectX-6', phc: true, hears: true },
  { name: 'ens2f1', model: 'Mellanox ConnectX-6', phc: true, hears: false },
  { name: 'eno1', model: 'Intel I210', phc: true, hears: false },
];
const CARDS: SdiCard[] = [
  { id: 'c1', name: 'Carte 1', model: 'DeckLink 8K Pro', ref: 'Black burst 625i50', fam: '50' },
  { id: 'c2', name: 'Carte 2', model: 'DeckLink Duo 2', ref: 'Black burst 625i50', fam: '50' },
];
const SDI_OUTS: Out[] = [
  { id: 's1', kind: 'sdi', card: 'c1', name: 'Carte 1 · Sortie 1' },
  { id: 's2', kind: 'sdi', card: 'c1', name: 'Carte 1 · Sortie 2' },
  { id: 's3', kind: 'sdi', card: 'c2', name: 'Carte 2 · Sortie 1' },
  { id: 's4', kind: 'sdi', card: 'c2', name: 'Carte 2 · Sortie 2' },
];
const TX_OUTS: Out[] = [
  { id: 't1', kind: 'st2110', name: 'STRATA-PGM' },
  { id: 't2', kind: 'st2110', name: 'STRATA-CLEAN' },
  { id: 't3', kind: 'st2110', name: 'STRATA-MV1' },
];
const NDI_OUTS: Out[] = [
  { id: 'n1', kind: 'ndi', name: 'STRATA (PGM)' },
  { id: 'n2', kind: 'ndi', name: 'STRATA (Multiview)' },
];
const ALL = { st2110: true, sdi: true, ndi: true };
const START: Ev[] = [
  { at: '08:02:11', tone: 'ok', text: 'PTP verrouillé · ec4670.fffe.0a1b2c' },
  { at: '08:02:04', tone: 'ok', text: 'REF verrouillée · Carte 1, Carte 2' },
];

const WORLDS: World[] = [
  {
    id: 'ok',
    label: 'Tout va bien',
    nics: NICS,
    gm: GM,
    cards: CARDS,
    outs: [...SDI_OUTS, ...TX_OUTS, ...NDI_OUTS],
    uses: ALL,
    cfg: CFG,
    events: [
      { at: '09:47:49', tone: 'warn', text: 'Saut de l’horloge · +1,2 ms' },
      { at: '09:47:48', tone: 'ok', text: 'PTP verrouillé · ec4670.fffe.0a1b2c' },
      { at: '09:47:46', tone: 'warn', text: 'Grandmaster changé · …0a1b1f → …0a1b2c' },
      { at: '09:47:40', tone: 'bad', text: 'PTP perdu' },
      ...START,
    ],
  },
  {
    id: 'ntp',
    label: 'NTP seul, 2110 utilisé',
    nics: NICS,
    gm: GM,
    cards: CARDS,
    outs: [...SDI_OUTS, { ...TX_OUTS[0], skip: 4 }, { ...TX_OUTS[1], skip: 3 }, { ...TX_OUTS[2], skip: 5 }, ...NDI_OUTS],
    uses: ALL,
    cfg: { ...CFG, source: 'ntp' },
    events: [
      { at: '09:14:52', tone: 'warn', text: 'Image sautée · STRATA-PGM' },
      { at: '09:14:40', tone: 'bad', text: 'ST 2110 utilisé sans PTP' },
      { at: '08:02:05', tone: 'ok', text: 'NTP · 10.0.0.1' },
      START[1],
    ],
  },
  {
    id: 'ref',
    label: 'REF perdue sur une carte',
    nics: NICS,
    gm: GM,
    cards: [CARDS[0], { ...CARDS[1], ref: null }],
    outs: [SDI_OUTS[0], SDI_OUTS[1], { ...SDI_OUTS[2], rep: 14 }, { ...SDI_OUTS[3], rep: 13 }, ...TX_OUTS, ...NDI_OUTS],
    uses: ALL,
    cfg: CFG,
    events: [
      { at: '10:31:09', tone: 'warn', text: 'Image répétée · Carte 2 · Sortie 1' },
      { at: '10:31:02', tone: 'bad', text: 'REF perdue · Carte 2' },
      ...START,
    ],
  },
  {
    id: 'vm',
    label: 'VM, carte réseau virtio',
    vm: true,
    nics: [
      { name: 'enp6s18', model: 'virtio (Proxmox)', phc: false, hears: true },
      { name: 'enp6s19', model: 'virtio (Proxmox)', phc: false, hears: false },
    ],
    gm: GM,
    cards: CARDS,
    outs: [...SDI_OUTS, ...TX_OUTS, ...NDI_OUTS],
    uses: ALL,
    cfg: { ...CFG, iface: 'enp6s18' },
    events: [
      { at: '09:40:12', tone: 'warn', text: 'Saut de l’horloge · −84 µs' },
      { at: '08:02:11', tone: 'warn', text: 'PTP verrouillé · horodatage par le système' },
      START[1],
    ],
  },
  {
    id: 'sdi',
    label: 'SDI et NDI seuls, NTP',
    nics: [{ name: 'eno1', model: 'Intel I210', phc: true, hears: false }],
    gm: GM,
    cards: CARDS,
    outs: [...SDI_OUTS, ...NDI_OUTS],
    uses: { st2110: false, sdi: true, ndi: true },
    cfg: { ...CFG, iface: 'eno1' },
    events: [{ at: '08:02:05', tone: 'ok', text: 'NTP · 10.0.0.1' }, START[1]],
  },
];

// ---------- Les mots ----------
const SRC: Record<Source, string> = { auto: 'Auto', ptp: 'PTP', ntp: 'NTP' };
const PROFILES: Record<Profile, { label: string; logs: [number, number, number] }> = {
  st2059: { label: 'SMPTE ST 2059-2', logs: [-2, -3, -3] },
  aes67: { label: 'AES67', logs: [1, -3, 0] },
  default: { label: 'IEEE 1588', logs: [1, 0, 0] },
};
const RATES: { value: Rate; label: string; fam: string; fps: number; nominal: number }[] = [
  { value: '25', label: '25 (50 Hz)', fam: '50', fps: 25, nominal: 25 },
  { value: '29.97', label: '29,97 (59,94 Hz)', fam: '59.94', fps: 30000 / 1001, nominal: 30 },
  { value: '30', label: '30 (60 Hz)', fam: '60', fps: 30, nominal: 30 },
  { value: '24', label: '24', fam: '24', fps: 24, nominal: 24 },
  { value: '23.98', label: '23,98', fam: '23.98', fps: 24000 / 1001, nominal: 24 },
];
const rateOf = (r: Rate) => RATES.find((x) => x.value === r)!;
const TCT: Record<TcTime, string> = { local: 'Heure locale', utc: 'UTC', fixed: 'Décalage fixe' };
const KEY: Record<keyof Cfg, string> = {
  source: 'Source de l’heure',
  iface: 'Interface PTP',
  domain: 'Domaine PTP',
  profile: 'Profil PTP',
  ntp: 'Serveurs NTP',
  rate: 'Cadence maison',
  tcTime: 'Timecode maison',
  fixedMinutes: 'Décalage sur UTC',
  dropFrame: 'Drop frame',
  dailyJam: 'Recalage quotidien',
};
/** Ce qui change l'heure du serveur : après l'enregistrement, elle se recale. */
const TIME_KEYS: (keyof Cfg)[] = ['source', 'iface', 'domain', 'profile', 'ntp'];
/** Les réglages de l'onglet « Avancé » ; les autres sont dans « Réglages ». */
const ADVANCED: (keyof Cfg)[] = ['profile'];

function show<K extends keyof Cfg>(k: K, v: Cfg[K]): string {
  switch (k) {
    case 'source':
      return SRC[v as Source];
    case 'profile':
      return PROFILES[v as Profile].label;
    case 'ntp':
      return (v as string[]).join(', ') || '—';
    case 'rate':
      return rateOf(v as Rate).label;
    case 'tcTime':
      return TCT[v as TcTime];
    case 'fixedMinutes':
      return `${v} min`;
    case 'dropFrame':
      return v ? 'Oui' : 'Non';
    default:
      return String(v);
  }
}
const same = (a: unknown, b: unknown) => (Array.isArray(a) && Array.isArray(b) ? a.join('\n') === b.join('\n') : a === b);

const fr1 = (s: string) => s.replace('.', ',');
/** Un temps en ns, à la bonne unité. */
function fmtNs(ns: number | null | undefined, signed = false): string {
  if (ns == null || !Number.isFinite(ns)) return '—';
  const a = Math.abs(ns);
  if (a < 0.5) return '0 ns';
  const s = signed && ns > 0 ? '+' : ns < 0 ? '−' : '';
  if (a < 1000) return `${s}${Math.round(a)} ns`;
  if (a < 1e6) return `${s}${fr1((a / 1000).toFixed(a < 1e4 ? 2 : 1))} µs`;
  return `${s}${fr1((a / 1e6).toFixed(a < 1e7 ? 2 : 1))} ms`;
}
const fmtPpm = (v: number) => `${v > 0 ? '+' : v < 0 ? '−' : ''}${fr1(Math.abs(v).toFixed(2))} ppm`;
const TZ = 'Europe/Paris';
const nowText = () => new Date().toLocaleTimeString('fr-FR', { timeZone: TZ });
/** Les secondes de la journée, à l'heure du serveur. */
function localSeconds(d: Date): number {
  const [h, m, sec] = d.toLocaleTimeString('en-GB', { timeZone: TZ, hour12: false }).split(':').map(Number);
  return (h % 24) * 3600 + m * 60 + sec + d.getMilliseconds() / 1000;
}

// ---------- Ce que les réglages donnent sur ce site ----------
interface Base {
  /** La source suivie (Auto : le PTP dès qu'un grandmaster est entendu, sinon le NTP). */
  eff: 'ptp' | 'ntp';
  nic?: Nic;
  domain: number;
  locked: boolean;
  /** Horodaté par la carte réseau. */
  hw: boolean;
  server: string;
  /** Le serveur NTP est le grandmaster. */
  ntpGm: boolean;
}

function resolve(w: World, c: Cfg): Base {
  const best = w.nics.find((n) => n.hears && n.phc) ?? w.nics.find((n) => n.hears);
  const eff = c.source === 'auto' ? (best ? 'ptp' : 'ntp') : c.source;
  const nic = eff !== 'ptp' ? undefined : c.source === 'auto' ? best : w.nics.find((n) => n.name === c.iface);
  const domain = c.source === 'auto' ? w.gm.domain : c.domain;
  const server = c.ntp[0] ?? 'ntp.ubuntu.com';
  return { eff, nic, domain, locked: eff === 'ptp' && !!nic?.hears && domain === w.gm.domain, hw: !!nic?.phc, server, ntpGm: server === w.gm.ntp };
}

// ---------- Les mesures, en direct ----------
const WINDOW = 120;
const SETTLE = 6000;
const ACTIVE = 8;

interface Slip {
  rep: number;
  skip: number;
  /** Le tic du dernier compté. */
  last: number;
}
interface Sim {
  t: number;
  /** L'écart à la source de l'heure, en ns (null : pas de mesure). */
  samples: (number | null)[];
  ppm: Record<string, number>;
  slips: Record<string, Slip>;
}

const gauss = () => (Math.random() + Math.random() + Math.random() + Math.random() - 2) / 1.15;

/** Une mesure de l'écart ; `k` : où en est le recalage après un changement (1 : fini). */
function sample(b: Base, t: number, k: number): number | null {
  if (b.eff === 'ptp') {
    if (!b.locked) return null;
    const amp = b.hw ? 20 : 11000;
    return gauss() * amp + Math.sin(t / 9) * amp * 0.7 + (k < 1 ? Math.exp(-8 * k) * (b.hw ? 40000 : 120000) : 0);
  }
  return b.ntpGm ? 190000 + gauss() * 30000 + Math.sin(t / 14) * 45000 : 1700000 + gauss() * 350000 + Math.sin(t / 14) * 300000;
}

function cardPpm(c: SdiCard, b: Base): number {
  if (!c.ref) return 3.84 + gauss() * 0.02;
  return (b.eff === 'ptp' && b.locked ? 0.02 : b.ntpGm ? 0.06 : 0.42) + gauss() * 0.008;
}

/** Ce qui fait répéter ou sauter des images à une sortie, et à quel rythme (accéléré). */
function slipOf(o: Out, w: World, b: Base): { p: number; what: 'rep' | 'skip' } | null {
  if (o.kind === 'sdi' && !w.cards.find((c) => c.id === o.card)?.ref) return { p: 0.22, what: 'rep' };
  if (o.kind === 'st2110' && !(b.eff === 'ptp' && b.locked)) return { p: 0.09, what: 'skip' };
  return null;
}

function startSim(w: World): Sim {
  const b = resolve(w, w.cfg);
  return {
    t: WINDOW,
    samples: Array.from({ length: WINDOW }, (_, i) => sample(b, i, 1)),
    ppm: Object.fromEntries(w.cards.map((c) => [c.id, cardPpm(c, b)])),
    slips: Object.fromEntries(w.outs.map((o) => [o.id, { rep: o.rep ?? 0, skip: o.skip ?? 0, last: slipOf(o, w, b) ? WINDOW : -999 }])),
  };
}

function step(s: Sim, w: World, b: Base, settle: number): Sim {
  const t = s.t + 1;
  const left = settle - Date.now();
  const slips = { ...s.slips };
  for (const o of w.outs) {
    const x = slipOf(o, w, b);
    const cur = slips[o.id];
    if (x && cur && Math.random() < x.p) slips[o.id] = { ...cur, [x.what]: cur[x.what] + 1, last: t };
  }
  return {
    t,
    samples: [...s.samples.slice(1 - WINDOW), sample(b, t, left > 0 ? 1 - left / SETTLE : 1)],
    ppm: Object.fromEntries(w.cards.map((c) => [c.id, cardPpm(c, b)])),
    slips,
  };
}

// ---------- Le bilan : la chaîne, les obligations, le verdict ----------
interface Fix {
  label: string;
  set: Partial<Cfg>;
}
/** Ce qu'un usage du Core exige de la synchro. */
interface Ob {
  id: string;
  name: string;
  rule: string;
  tone: Tone;
  /** La cause, quand elle n'est pas tenue. */
  hint?: string;
  /** Ce qu'il reste à faire à la main. */
  todo?: string;
  fix?: Fix;
}
interface Link {
  value?: string;
  tone: Tone;
}
interface Status {
  base: Base;
  settling: boolean;
  offset: number | null;
  nodes: { title: string; main: string; mono?: boolean }[];
  links: Link[];
  obs: Ob[];
  verdict: Tone;
  /** L'obligation qui donne le verdict. */
  cause?: Ob;
  slipping: Set<string>;
}

const worst = (l: Tone[]): Tone => (l.includes('bad') ? 'bad' : l.includes('warn') ? 'warn' : 'ok');

function assess(w: World, c: Cfg, sim: Sim, settling: boolean): Status {
  const b = resolve(w, c);
  const ptp = b.eff === 'ptp';
  const last = sim.samples[sim.samples.length - 1] ?? null;
  const tail = sim.samples.slice(-3).filter((v): v is number => v != null);
  const recent = tail.length ? Math.max(...tail.map(Math.abs)) : null;
  const timeOk = ptp ? b.locked : true;
  const micro = recent != null && recent < 1000;
  const lost = w.cards.filter((k) => !k.ref);
  const drift = Math.max(0, ...w.cards.map((k) => Math.abs(sim.ppm[k.id] ?? 0)));
  const fam = rateOf(c.rate).fam;
  const offRate = w.cards.find((k) => k.ref && k.fam !== fam);
  const slipping = new Set(w.outs.filter((o) => sim.t - (sim.slips[o.id]?.last ?? -999) < ACTIVE).map((o) => o.id));
  const slipTotal = w.outs.reduce((n, o) => n + (sim.slips[o.id]?.rep ?? 0) + (sim.slips[o.id]?.skip ?? 0), 0);
  const other = w.nics.find((n) => n.hears && n.phc && n !== b.nic);
  const heard = w.nics.find((n) => n.hears && n.phc) ?? w.nics.find((n) => n.hears);
  const auto: Fix = { label: 'Revenir en Auto', set: { source: 'auto' } };
  const obs: Ob[] = [];

  // ST 2110 : le PTP, horodaté par la carte réseau, au domaine et au profil du grandmaster, à moins d'1 µs.
  if (w.uses.st2110) {
    const o: Ob = { id: 'st2110', name: 'ST 2110', rule: 'PTP obligatoire', tone: 'ok' };
    if (!ptp) {
      o.tone = 'bad';
      o.hint = heard ? 'L’heure suit le NTP' : 'L’heure suit le NTP, aucun grandmaster entendu';
      if (heard) o.fix = { label: 'Passer en PTP', set: { source: 'ptp', iface: heard.name, domain: w.gm.domain } };
    } else if (!b.nic?.hears) {
      o.tone = 'bad';
      o.hint = b.nic ? `Aucun grandmaster entendu sur ${b.nic.name}` : 'Aucune interface PTP';
      o.fix = b.nic && heard ? { label: `Utiliser ${heard.name}`, set: { iface: heard.name } } : auto;
    } else if (b.domain !== w.gm.domain) {
      o.tone = 'bad';
      o.hint = `Grandmaster entendu sur le domaine ${w.gm.domain}`;
      o.fix = { label: `Domaine ${w.gm.domain}`, set: { domain: w.gm.domain } };
    } else if (!b.hw) {
      o.tone = 'warn';
      o.hint = `${b.nic.name} : ${w.vm ? 'virtio, ' : ''}sans horodatage matériel`;
      if (other) o.fix = { label: `Utiliser ${other.name}`, set: { source: 'ptp', iface: other.name, domain: w.gm.domain } };
      else if (w.vm) o.todo = 'Passer une carte réseau physique à la VM (passthrough PCI)';
    } else if (c.profile !== 'st2059') {
      o.tone = 'warn';
      o.hint = `Profil ${PROFILES[c.profile].label}`;
      o.fix = { label: 'Appliquer ST 2059-2', set: { profile: 'st2059' } };
    } else if (settling) {
      o.tone = 'warn';
      o.hint = 'Recalage en cours';
    } else if (!micro) {
      o.tone = 'warn';
      o.hint = 'Écart de plus d’1 µs';
    }
    obs.push(o);
  }

  // SDI : la REF de chaque carte verrouillée, à la cadence maison, sans dériver de l'heure du serveur.
  if (w.uses.sdi) {
    const o: Ob = { id: 'sdi', name: 'SDI', rule: 'REF verrouillée', tone: 'ok' };
    if (lost.length) {
      o.tone = 'bad';
      o.hint = `${lost.map((k) => k.name).join(', ')} : pas de signal sur l’entrée REF`;
    } else if (offRate) {
      const r = RATES.find((x) => x.fam === offRate.fam);
      o.tone = 'bad';
      o.hint = `REF en ${fr1(offRate.fam)} Hz, cadence maison ${fr1(c.rate)}`;
      if (r) o.fix = { label: `Cadence ${fr1(r.value)}`, set: { rate: r.value } };
    } else if (drift >= 1) {
      o.tone = 'warn';
      o.hint = 'La REF dérive de l’heure du serveur';
    }
    obs.push(o);
  }

  // NDI : l'heure du serveur, PTP ou NTP.
  if (w.uses.ndi) {
    const o: Ob = { id: 'ndi', name: 'NDI', rule: 'Heure du serveur', tone: timeOk ? 'ok' : 'bad' };
    if (!timeOk && !w.uses.st2110) {
      o.hint = b.nic ? `Aucun grandmaster entendu sur ${b.nic.name}` : 'Aucune interface PTP';
      o.fix = auto;
    }
    obs.push(o);
  }

  const links: Link[] = [
    {
      value: ptp && !b.locked ? undefined : fmtNs(last, true),
      tone: settling ? 'warn' : ptp ? (!b.locked ? 'bad' : w.uses.st2110 && (!b.hw || !micro) ? 'warn' : 'ok') : w.uses.st2110 ? 'bad' : 'ok',
    },
    { value: fmtPpm(drift), tone: lost.length || offRate ? 'bad' : drift >= 1 ? 'warn' : 'ok' },
    { value: slipTotal ? `${slipTotal} saut${slipTotal > 1 ? 's' : ''}` : undefined, tone: slipping.size ? 'warn' : 'ok' },
  ];
  const kinds = (['sdi', 'st2110', 'ndi'] as const).filter((k) => w.outs.some((o) => o.kind === k)).map((k) => KIND[k]);
  const nodes: Status['nodes'] = [
    ptp && !b.locked ? { title: 'Grandmaster', main: '—' } : ptp || b.ntpGm ? { title: 'Grandmaster', main: ptp ? w.gm.id : b.server, mono: true } : { title: 'Serveur NTP', main: b.server, mono: true },
    { title: 'Horloge du serveur', main: ptp ? `PTP · ${b.nic?.name ?? '—'}` : 'NTP' },
    { title: 'Cartes · REF', main: `${w.cards.length - lost.length} / ${w.cards.length}` },
    { title: 'Sorties', main: kinds.join(' · ') },
  ];
  const cause = obs.find((o) => o.tone === 'bad') ?? obs.find((o) => o.tone === 'warn');
  return { base: b, settling, offset: last, nodes, links, obs, verdict: worst([...obs.map((o) => o.tone), ...links.map((l) => l.tone)]), cause, slipping };
}

const VERDICT: Record<Tone, string> = { ok: 'Synchronisé', warn: 'À vérifier', bad: 'Problème' };
const KIND: Record<Out['kind'], string> = { sdi: 'SDI', st2110: '2110', ndi: 'NDI' };

// ---------- Le timecode maison, en direct ----------
function tcOf(frame: number, nominal: number, df: boolean): string {
  const drop = df && nominal === 30;
  const day = drop ? 2589408 : 86400 * nominal;
  let f = ((frame % day) + day) % day;
  if (drop) {
    const d = Math.floor(f / 17982);
    const m = f % 17982;
    f += 18 * d + (m > 2 ? 2 * Math.floor((m - 2) / 1798) : 0);
  }
  const p = (n: number) => String(n).padStart(2, '0');
  return `${p(Math.floor(f / (3600 * nominal)))}:${p(Math.floor(f / (60 * nominal)) % 60)}:${p(Math.floor(f / nominal) % 60)}${drop ? ';' : ':'}${p(f % nominal)}`;
}

function LiveTc({ c }: { c: Cfg }) {
  const el = useRef<HTMLSpanElement>(null);
  const r = rateOf(c.rate);
  const ntsc = r.fps !== r.nominal;
  const { tcTime, fixedMinutes, dropFrame } = c;
  useEffect(() => {
    let id = 0;
    const tick = () => {
      const d = new Date();
      const sec = tcTime === 'local' ? localSeconds(d) : (((d.getTime() / 1000 + (tcTime === 'fixed' ? fixedMinutes * 60 : 0)) % 86400) + 86400) % 86400;
      if (el.current) el.current.textContent = tcOf(Math.floor(sec * r.fps), r.nominal, dropFrame && ntsc);
      id = requestAnimationFrame(tick);
    };
    tick();
    return () => cancelAnimationFrame(id);
  }, [r, ntsc, tcTime, fixedMinutes, dropFrame]);
  return <span ref={el} className="st-mono mq-tc" />;
}

type Mark = <K extends keyof Cfg>(k: K) => FieldChange | undefined;
type Put = (p: Partial<Cfg>) => void;

// ---------- État : le verdict, la chaîne, les obligations ----------
function StateTab({ s, draft, onFix }: { s: Status; draft: Cfg; onFix: (f: Fix) => void }) {
  return (
    <>
      <section className="st-card mq-top">
        <div className="mq-verdict">
          <span className={`mq-vdot ${s.verdict}`} />
          <h2 data-verdict={s.verdict}>{VERDICT[s.verdict]}</h2>
          {s.cause?.hint && <span className="mq-cause">{s.cause.hint}</span>}
        </div>
        <div className="mq-chain">
          {s.nodes.map((n, i) => (
            <Fragment key={n.title}>
              {i > 0 && (
                <div className="mq-link" data-tone={s.links[i - 1].tone}>
                  <span className="mq-wire">
                    <i className={`st-dot ${s.links[i - 1].tone}`} />
                  </span>
                  <b>{s.links[i - 1].value}</b>
                </div>
              )}
              <div className="mq-node">
                <span className="st-field-label">{n.title}</span>
                <b className={n.mono ? 'st-mono' : undefined}>{n.main}</b>
              </div>
            </Fragment>
          ))}
        </div>
      </section>
      <Tile icon={<ListChecks size={15} />} title="Obligations" flush>
        <div className="mq-obs">
          {s.obs.map((o) => {
            const applied = o.fix && (Object.keys(o.fix.set) as (keyof Cfg)[]).every((k) => same(draft[k], o.fix!.set[k]));
            return (
              <div key={o.id} className="mq-ob" data-ob={o.id} data-tone={o.tone}>
                <span className={`st-dot ${o.tone}`} />
                <b>{o.name}</b>
                <span className="mq-ob-rule">{o.rule}</span>
                <span className="mq-ob-do">
                  {/* La cause du verdict est déjà dite en haut. */}
                  {o.hint && o !== s.cause && <span>{o.hint}</span>}
                  {o.todo && <span>{o.todo}</span>}
                  {o.fix &&
                    (applied ? (
                      <ChangeTag kind="changed" />
                    ) : (
                      <button type="button" className="st-btn small" onClick={() => onFix(o.fix!)}>
                        {o.fix.label}
                      </button>
                    ))}
                </span>
              </div>
            );
          })}
        </div>
      </Tile>
    </>
  );
}

// ---------- Réglages ----------
function SettingsTab({ w, c, mk, put }: { w: World; c: Cfg; mk: Mark; put: Put }) {
  const b = resolve(w, c);
  const ntsc = rateOf(c.rate).fps !== rateOf(c.rate).nominal;
  return (
    <Bento>
      <Tile icon={<Clock size={15} />} title="Heure du serveur" span={2}>
        <div className="core-clock-form">
          <Field label="Source" group changed={mk('source')} hint={c.source === 'auto' ? <span data-auto>{b.eff === 'ptp' ? `PTP · ${b.nic?.name} · domaine ${b.domain}` : `NTP · ${b.server}`}</span> : undefined}>
            <Segmented<Source>
              className="core-seg-full"
              value={c.source}
              options={[
                { value: 'auto', label: 'Auto' },
                { value: 'ptp', label: 'PTP' },
                { value: 'ntp', label: 'NTP' },
              ]}
              onChange={(v) => put({ source: v })}
            />
          </Field>
          {c.source === 'ptp' && (
            <div className="core-clock-grid">
              <Field label="Interface" changed={mk('iface')}>
                <Dropdown
                  value={c.iface}
                  options={w.nics.map((n) => ({ value: n.name, label: n.name, sub: `${n.model} · ${n.phc ? 'horodatage matériel' : 'sans horodatage matériel'}${n.hears ? ' · grandmaster entendu' : ''}` }))}
                  onChange={(v) => put({ iface: v })}
                />
              </Field>
              <Field label="Domaine" group changed={mk('domain')} hint={w.nics.some((n) => n.hears) && c.domain !== w.gm.domain ? `Grandmaster : ${w.gm.domain}` : undefined}>
                <NumberField value={c.domain} min={0} max={127} onChange={(v) => put({ domain: Math.round(v) })} />
              </Field>
            </div>
          )}
          {b.eff === 'ntp' && (
            <Field label="Serveurs NTP" group changed={mk('ntp')}>
              <div className="mq-ntp">
                <TagInput value={c.ntp} onChange={(v) => put({ ntp: v })} placeholder="10.0.0.1" />
                {!c.ntp.includes(w.gm.ntp) && (
                  <button type="button" className="core-chip add" onClick={() => put({ ntp: [w.gm.ntp, ...c.ntp] })}>
                    <Plus size={12} /> {w.gm.ntp} · grandmaster
                  </button>
                )}
              </div>
            </Field>
          )}
        </div>
      </Tile>
      <Tile icon={<Timer size={15} />} title="Maison" span={2} right={<LiveTc c={c} />}>
        <div className="core-clock-grid">
          <Field label="Cadence" changed={mk('rate')}>
            <Dropdown value={c.rate} options={RATES} onChange={(v) => put({ rate: v })} />
          </Field>
          <Field label="Timecode" changed={mk('tcTime')}>
            <Dropdown value={c.tcTime} options={(Object.keys(TCT) as TcTime[]).map((k) => ({ value: k, label: TCT[k] }))} onChange={(v) => put({ tcTime: v })} />
          </Field>
          {c.tcTime === 'fixed' && (
            <Field label="Décalage sur UTC" group changed={mk('fixedMinutes')}>
              <NumberField value={c.fixedMinutes} min={-1440} max={1440} suffix="min" onChange={(v) => put({ fixedMinutes: Math.round(v) })} />
            </Field>
          )}
          {ntsc && (
            <>
              <Field label="Drop frame" group changed={mk('dropFrame')}>
                <Switch checked={c.dropFrame} onChange={(v) => put({ dropFrame: v })} />
              </Field>
              <Field label="Recalage quotidien" changed={mk('dailyJam')}>
                <input className="st-mono" value={c.dailyJam} placeholder="00:00" onChange={(e) => put({ dailyJam: e.target.value })} />
              </Field>
            </>
          )}
        </div>
      </Tile>
    </Bento>
  );
}

// ---------- Surveillance ----------
const H = 190;
const PAD = { l: 58, r: 10, t: 10, b: 8 };

function useWidth<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(440);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(Math.max(240, Math.round(el.clientWidth))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

/** Le haut d'une échelle : 1, 2 ou 5 × 10ⁿ. */
function nice(v: number): number {
  const p = 10 ** Math.floor(Math.log10(v));
  return ([1, 2, 5, 10].find((m) => m * p >= v) ?? 10) * p;
}

/** L'écart, centré sur zéro ; `zone` : la bande où il doit rester (±1 µs pour le ST 2110). */
function OffsetChart({ samples, zone }: { samples: (number | null)[]; zone?: number }) {
  const [wrap, W] = useWidth<HTMLDivElement>();
  const n = samples.length;
  const vals = samples.filter((v): v is number => v != null);
  const top = nice(Math.max(60, ...vals.map(Math.abs)) * 1.2);
  const x = (i: number) => PAD.l + (i / (n - 1)) * (W - PAD.l - PAD.r);
  const y = (v: number) => PAD.t + (1 - (Math.max(-top, Math.min(top, v)) + top) / (2 * top)) * (H - PAD.t - PAD.b);
  let d = '';
  samples.forEach((v, i) => {
    if (v != null) d += `${i && samples[i - 1] != null ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
  });
  const z = zone ? Math.min(zone, top) : 0;
  return (
    <div className="core-chart mq-chart" ref={wrap}>
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Écart">
        {zone && <rect x={PAD.l} width={W - PAD.l - PAD.r} y={y(z)} height={Math.max(1, y(-z) - y(z))} className="core-ptp-zone" />}
        {[top, 0, -top].map((v) => (
          <g key={v}>
            <line x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} className={v === 0 ? 'core-ptp-zero' : 'core-chart-grid'} />
            <text x={PAD.l - 6} y={y(v) + 3} textAnchor="end" className="core-chart-tick">
              {v === 0 ? '0' : fmtNs(v, true)}
            </text>
          </g>
        ))}
        {zone && zone < top && (
          <text x={W - PAD.r - 4} y={y(zone) - 4} textAnchor="end" className="core-ptp-guide-label mq-guide">
            ±1 µs
          </text>
        )}
        <path d={d} fill="none" className="core-ptp-line" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
      </svg>
    </div>
  );
}

function WatchTab({ w, saved, sim, s, events }: { w: World; saved: Cfg; sim: Sim; s: Status; events: Ev[] }) {
  const b = s.base;
  const ptp = b.eff === 'ptp';
  const fam = rateOf(saved.rate).fam;
  // Les sorties qui ont répété ou sauté des images ; les autres n'ont rien à montrer.
  const slipped = w.outs.filter((o) => (sim.slips[o.id]?.rep ?? 0) + (sim.slips[o.id]?.skip ?? 0) > 0);
  const num = (v: number) => (v ? String(v) : '');
  return (
    <Bento>
      <Tile icon={<Activity size={15} />} title={ptp || b.ntpGm ? 'Écart au grandmaster' : 'Écart au serveur NTP'} span={2} right={<State tone={s.links[0].tone}>{ptp && !b.locked ? 'Non verrouillé' : fmtNs(s.offset, true)}</State>}>
        <OffsetChart samples={sim.samples} zone={w.uses.st2110 ? 1000 : undefined} />
      </Tile>
      <Tile icon={<ScrollText size={15} />} title="Événements" span={2} flush>
        <div className="mq-evs">
          {events.slice(0, 6).map((e, i) => (
            <div key={`${e.at}${e.text}${i}`} className="mq-ev">
              <span className="st-mono st-muted">{e.at}</span>
              <span className={`st-dot ${e.tone ?? ''}`} />
              <span>{e.text}</span>
            </div>
          ))}
        </div>
      </Tile>
      <Tile icon={<MonitorPlay size={15} />} title="Cartes · REF" span={2} flush>
        <table className="core-ctbl dense">
          <tbody>
            {w.cards.map((k) => (
              <tr key={k.id} data-card={k.id}>
                <td>
                  {k.name} <span className="st-muted core-ctbl-sub">{k.model}</span>
                </td>
                <td>
                  <State tone={k.ref && k.fam === fam ? 'ok' : 'bad'}>{k.ref ?? 'Pas de signal'}</State>
                </td>
                <td className="r st-mono">{fmtPpm(sim.ppm[k.id] ?? 0)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Tile>
      <Tile icon={<MonitorUp size={15} />} title="Sorties" span={2} flush right={!slipped.length ? <State tone="ok">{w.outs.length}</State> : undefined}>
        {slipped.length > 0 ? (
          <table className="core-ctbl dense mq-outs">
            <thead>
              <tr>
                <th />
                <th className="r">Répétées</th>
                <th className="r">Sautées</th>
              </tr>
            </thead>
            <tbody>
              {slipped.map((o) => (
                <tr key={o.id} data-out={o.id}>
                  <td>
                    <span className="mq-out">
                      <span className={`st-dot ${s.slipping.has(o.id) ? 'warn' : 'ok'}`} />
                      <span className="mq-kind">{KIND[o.kind]}</span>
                      {o.name}
                    </span>
                  </td>
                  <td className="r st-mono">{num(sim.slips[o.id].rep)}</td>
                  <td className="r st-mono">{num(sim.slips[o.id].skip)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : undefined}
      </Tile>
    </Bento>
  );
}

// ---------- Avancé ----------
function filesOf(c: Cfg, b: Base): [string, string][] {
  const ptp = b.eff === 'ptp' && b.nic;
  const servers = (c.ntp.length ? c.ntp.map((s) => `server ${s} iburst`) : ['pool ntp.ubuntu.com iburst maxsources 4']).map((l) => (ptp ? `${l} noselect` : l)).join('\n');
  const out: [string, string][] = [
    [
      '/etc/chrony/conf.d/strata.conf',
      ptp
        ? `# PTP : l'horloge de ${b.nic!.name}, tenue par ptp4l (domaine ${b.domain}).\nrefclock SHM 2 ${b.hw ? 'poll 0 dpoll -2 precision 1e-7' : 'poll 2 precision 1e-5'} trust prefer refid PTP\n\n# NTP mesuré seulement (noselect) : seul le PTP règle l'heure.\n${servers}`
        : `# NTP.\n${servers}`,
    ],
  ];
  if (ptp) {
    const p = PROFILES[c.profile].logs;
    out.push([
      '/etc/strata/ptp4l.conf',
      `[global]\ndomainNumber            ${b.domain}\nslaveOnly               1\ntime_stamping           ${b.hw ? 'hardware' : 'software'}\nnetwork_transport       UDPv4\ndelay_mechanism         E2E\nlogAnnounceInterval     ${p[0]}\nlogSyncInterval         ${p[1]}\nlogMinDelayReqInterval  ${p[2]}\nannounceReceiptTimeout  3\n\n[${b.nic!.name}]`,
    ]);
    if (b.hw) out.push(['/etc/strata/phc2sys.env', `PHC2SYS_ARGS=-s ${b.nic!.name} -c CLOCK_REALTIME -E ntpshm -M 2 -w -n ${b.domain} -O -37 -R 4`]);
  }
  return out;
}

function AdvancedTab({ w, c, saved, s, mk, put }: { w: World; c: Cfg; saved: Cfg; s: Status; mk: Mark; put: Put }) {
  const b = s.base;
  const [busy, setBusy] = useState(false);
  return (
    <Bento>
      <Tile icon={<Network size={15} />} title="PTP" span={2}>
        <Field label="Profil" group changed={mk('profile')}>
          <Segmented<Profile> className="core-seg-full" value={c.profile} options={(Object.keys(PROFILES) as Profile[]).map((k) => ({ value: k, label: PROFILES[k].label }))} onChange={(v) => put({ profile: v })} />
        </Field>
        {b.eff === 'ptp' && (
          <div className="core-lines">
            <Kv label="ptp4l">{b.locked ? (s.settling ? 'UNCALIBRATED' : 'SLAVE') : 'LISTENING'}</Kv>
            <Kv label="Grandmaster">{b.locked ? w.gm.id : null}</Kv>
            <Kv label="Délai du chemin">{b.locked ? (b.hw ? '412 ns' : '38,6 µs') : null}</Kv>
          </div>
        )}
      </Tile>
      <Tile
        icon={<FileCode2 size={15} />}
        title="Fichiers"
        span={2}
        right={
          <button
            type="button"
            className="st-btn small"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              setTimeout(() => {
                setBusy(false);
                toast('L’heure du serveur est réglée');
              }, 700);
            }}
          >
            <RefreshCw size={13} /> Appliquer à nouveau
          </button>
        }
      >
        <div className="mq-files">
          {filesOf(saved, resolve(w, saved)).map(([path, text]) => (
            <details key={path} className="core-files">
              <summary>{path}</summary>
              <pre>{text}</pre>
            </details>
          ))}
        </div>
      </Tile>
    </Bento>
  );
}

// ---------- Le récapitulatif ----------
interface Line {
  key: keyof Cfg;
  from: string;
  to: string;
}

function Recap({ lines, busy, onDrop, onSave, onClose }: { lines: Line[]; busy: boolean; onDrop: (k: keyof Cfg) => void; onSave: () => void; onClose: () => void }) {
  const n = lines.length;
  return (
    <Modal
      wide
      title={
        <>
          {t('Changes')} <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && onSave()}
      footer={
        <button type="submit" className="st-btn primary" disabled={busy}>
          <Save size={14} /> Enregistrer {n} changement{n > 1 ? 's' : ''}
        </button>
      }
    >
      <div className="core-recap">
        {lines.map((l) => (
          <div key={l.key} className="core-recap-l">
            <span className="core-recap-path">
              <span>{t('Hardware')}</span>
              <ChevronRight size={12} />
              <span>Synchro</span>
              <ChevronRight size={12} />
              <b>{KEY[l.key]}</b>
            </span>
            <span className="core-recap-v">
              <span className="core-recap-old">{l.from}</span>
              <ArrowRight size={13} />
              <span className="core-recap-new">{l.to}</span>
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(l.key)}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

// ---------- Le menu ----------
const APPS = [
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid' },
  { id: 'recplay', name: 'RecPlay', icon: 'recplay' },
];

function Nav({ pending }: { pending: number }) {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} onClick={go} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} pending={pending} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} on onClick={go} pending={pending} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

// ---------- L'appli ----------
type Tab = 'etat' | 'reglages' | 'surveillance' | 'avance';

function App() {
  const [w, setW] = useState<World>(WORLDS[0]);
  const [saved, setSaved] = useState<Cfg>(WORLDS[0].cfg);
  const [draft, setDraft] = useState<Cfg>(WORLDS[0].cfg);
  const [sim, setSim] = useState<Sim>(() => startSim(WORLDS[0]));
  const [events, setEvents] = useState<Ev[]>(WORLDS[0].events);
  const [settle, setSettle] = useState(0);
  const [tab, setTab] = useState<Tab>('etat');
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [dark, setDark] = useState(true);
  /** Le scénario montré : ce qui était prévu pour un autre ne s'y écrit pas. */
  const gen = useRef(0);

  const base = resolve(w, saved);
  const live = useRef({ w, base, settle });
  live.current = { w, base, settle };
  useEffect(() => {
    const id = setInterval(() => setSim((x) => step(x, live.current.w, live.current.base, live.current.settle)), 1000);
    return () => clearInterval(id);
  }, []);

  const s = assess(w, saved, sim, Date.now() < settle);
  const keys = (Object.keys(saved) as (keyof Cfg)[]).filter((k) => !same(saved[k], draft[k]));
  const n = keys.length;
  const nAdv = keys.filter((k) => ADVANCED.includes(k)).length;
  const lines: Line[] = keys.map((k) => ({ key: k, from: show(k, saved[k]), to: show(k, draft[k]) }));
  const put: Put = (p) => setDraft((d) => ({ ...d, ...p }));
  const mk: Mark = (k) => (same(saved[k], draft[k]) ? undefined : { old: show(k, saved[k]), revert: () => put({ [k]: saved[k] }) });
  const log = (e: Omit<Ev, 'at'>) => setEvents((l) => [{ at: nowText(), ...e }, ...l]);
  const failing = s.obs.filter((o) => o.tone !== 'ok').length;

  useEffect(() => {
    if (!n) setRecap(false);
  }, [n]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setRecap(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [n]);

  const pick = (id: string) => {
    const x = WORLDS.find((y) => y.id === id)!;
    gen.current++;
    setW(x);
    setSaved(x.cfg);
    setDraft(x.cfg);
    setSim(startSim(x));
    setEvents(x.events);
    setSettle(0);
    setRecap(false);
  };
  const discard = () => void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((y) => y && setDraft(saved));
  const save = () => {
    setBusy(true);
    const at = gen.current;
    setTimeout(() => {
      setBusy(false);
      if (at !== gen.current) return;
      const next = draft;
      const b = resolve(w, next);
      setSaved(next);
      if (!keys.some((k) => TIME_KEYS.includes(k))) return;
      // L'heure se recale : quelques secondes avant le verdict.
      setSettle(Date.now() + SETTLE);
      log({ text: `Heure du serveur · ${b.eff === 'ptp' ? `PTP, ${b.nic?.name ?? '—'}, domaine ${b.domain}` : `NTP, ${b.server}`}` });
      setTimeout(() => {
        if (at !== gen.current) return;
        if (b.eff !== 'ptp') log({ tone: 'ok', text: `NTP · ${b.server}` });
        else if (b.locked) log({ tone: b.hw ? 'ok' : 'warn', text: b.hw ? `PTP verrouillé · ${w.gm.id}` : 'PTP verrouillé · horodatage par le système' });
        else log({ tone: 'bad', text: 'PTP non verrouillé' });
      }, SETTLE);
    }, 900);
  };

  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette : le site montré">
              <FlaskConical size={13} />
              <Dropdown value={w.id} options={WORLDS.map((x) => ({ value: x.id, label: x.label }))} onChange={pick} />
            </span>
            {n > 0 && (
              <span className="core-save">
                <button type="button" className="st-btn" onClick={discard}>
                  <RotateCcw size={14} /> {t('Cancel')}
                </button>
                <button type="button" className="st-btn core-save-go" onClick={() => setRecap(true)}>
                  <Save size={14} /> {t('Save')} ({n})
                </button>
              </span>
            )}
            <ServerClock name="strata-01" tz={TZ} />
            <button
              type="button"
              className="st-help"
              title={t('Theme')}
              onClick={() => {
                setTheme(dark ? 'light' : 'dark');
                setDark(!dark);
              }}
            >
              {dark ? <Moon size={17} /> : <Sun size={17} />}
            </button>
            <button type="button" className="st-help" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav pending={n} />}>
          <PageHero
            icon={<Clock size={26} />}
            title={t('Synchro')}
            tabs={[
              { id: 'etat', label: 'État', count: failing || undefined },
              { id: 'reglages', label: 'Réglages', pending: n - nAdv },
              { id: 'surveillance', label: 'Surveillance' },
              { id: 'avance', label: 'Avancé', pending: nAdv },
            ]}
            value={tab}
            onTab={(v) => setTab(v as Tab)}
            tabsLabel={t('Synchro')}
          />
          {tab === 'etat' && <StateTab s={s} draft={draft} onFix={(f) => put(f.set)} />}
          {tab === 'reglages' && <SettingsTab w={w} c={draft} mk={mk} put={put} />}
          {tab === 'surveillance' && <WatchTab key={w.id} w={w} saved={saved} sim={sim} s={s} events={events} />}
          {tab === 'avance' && <AdvancedTab w={w} c={draft} saved={saved} s={s} mk={mk} put={put} />}
        </SidePage>
      </div>
      {recap && n > 0 && <Recap lines={lines} busy={busy} onDrop={(k) => put({ [k]: saved[k] })} onSave={save} onClose={() => setRecap(false)} />}
      <DialogHost />
      <Toasts />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
