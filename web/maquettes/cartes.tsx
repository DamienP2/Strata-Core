// Maquette : les cartes des flux (Réglages › Flux) revues. Sur chaque carte, Modifier (la fenêtre de la
// source ou du flux) et Supprimer (confirmé, puis en attente comme tout changement : Enregistrer en
// haut) ; les entrées et sorties SDI, physiques, ne se suppriment pas. Les infos techniques (format,
// images/s, codec ; canaux, fréquence) passent à droite, en petites étiquettes : à gauche, le nom,
// l'état et qui l'utilise ont la place. « Avant / Après » en haut compare avec les bandeaux d'aujourd'hui.
// Faite avec les vrais composants et le vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-cartes.mjs en un seul fichier : docs/maquettes/cartes.html.
import { Fragment, StrictMode, createContext, useContext, useEffect, useRef, useState, type KeyboardEvent as RKey, type MouseEvent as RMouse } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, BellRing, BrainCircuit, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, FileCog, Gauge, Globe, Gpu as GpuIcon, HardDrive, ImagePlus, KeyRound,
  LayoutDashboard, LayoutGrid, Lock, MonitorPlay, Moon, Network, Newspaper, Pencil, Plus, RotateCcw, Save, ScrollText, Server as ServersIcon, ServerCog, Settings as SettingsIcon, ToggleRight, Trash2, Tv,
  Undo2, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { Badge, DialogHost, Dot, Dropdown, Field, FieldGrid, Modal, NavItem, NavSection, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, Vu, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Band, BandState, Bands, Lane, LaneAddr } from '../src/settings/FlowBand';
import { FlowLine } from '../src/settings/FlowCard';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { SourceLogo } from '../src/settings/SourceIdentity';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type PageId = 'st2110' | 'sdi' | 'ndi' | 'ip';
type Dir = 'in' | 'out';
type Tone = 'ok' | 'warn' | 'bad';
type Scene = 'cam' | 'ptz' | 'city' | 'pgm' | 'mv' | null;
type Params = Record<string, string>;

interface Use {
  name: string;
  /** L'icône du plugin. */
  icon?: string;
  /** Le plugin le tient (cadenas). */
  lock?: boolean;
  /** Une source qui l'alimente. */
  src?: boolean;
}
interface Ess {
  name: string;
  chips: string[];
  /** Les adresses des essences 2110 : lues dans `p` (`<i>_r`, `<i>_b`). */
  addr?: string;
}
interface Flow {
  id: string;
  page: PageId;
  dir: Dir;
  name: string;
  label: string;
  logo: string;
  /** Une ligne discrète sous le nom. */
  from?: string;
  scene: Scene;
  on: boolean;
  tone?: Tone;
  state: string;
  use: Use[];
  ess: Ess[];
  /** Le type d'un flux IP (onglets du bas). */
  proto?: string;
  info: [string, string][];
  p: Params;
}

const PLUG = {
  graphics: { name: 'Graphics', icon: 'layers' },
  livecut: { name: 'LiveCut', icon: 'scissors' },
  multiview: { name: 'Multiview', icon: 'layout-grid' },
  recplay: { name: 'RecPlay', icon: 'recplay' },
  sound: { name: 'Sound', icon: 'audio-lines' },
  probe: { name: 'Probe', icon: 'activity' },
  restream: { name: 'Restream', icon: 'radio' },
};
const plugs = (...k: (keyof typeof PLUG)[]): Use[] => k.map((x) => PLUG[x]);
const held = (k: keyof typeof PLUG, ch: string): Use[] => [{ name: `${PLUG[k].name} · ${ch}`, icon: PLUG[k].icon, lock: true }];
const fedBy = (name: string): Use[] => [{ name, src: true }];

const LOGO = (txt: string, bg: string) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#fff"/><circle cx="32" cy="32" r="22" fill="${bg}"/><text x="32" y="38" text-anchor="middle" font-family="Arial" font-weight="700" font-size="17" fill="#fff">${txt}</text></svg>`)}`;

/** Un flux 2110 : ses essences, et leurs adresses dans `p` (rouge et bleu, à partir de `base`). */
function f2110(id: string, dir: Dir, name: string, o: { label?: string; scene: Scene; on?: boolean; tone?: Tone; state: string; use: Use[]; from?: string; video?: string[]; audios: string[][]; anc?: boolean; base: number; nets: 'both' | 'r'; info?: [string, string][] }): Flow {
  const ess: Ess[] = [];
  if (o.video) ess.push({ name: 'Vidéo', chips: o.video });
  o.audios.forEach((a, i) => ess.push({ name: o.audios.length > 1 ? `Audio ${i + 1}` : 'Audio', chips: a }));
  if (o.anc) ess.push({ name: 'ANC', chips: ['2110-40'] });
  const net = dir === 'in' ? 10 : 30;
  const p: Params = { nets: o.nets, port: '5004' };
  ess.forEach((e, i) => {
    e.addr = String(i);
    p[`${i}_r`] = `239.${net}.${o.base}.${i + 1}`;
    p[`${i}_b`] = `239.${net + 10}.${o.base}.${i + 1}`;
  });
  // Un sender n'a que son nom.
  const out = dir === 'out';
  return { id, page: 'st2110', dir, name: out ? (o.label ?? name) : name, label: out ? '' : (o.label ?? ''), logo: '', from: o.from, scene: o.scene, on: o.on ?? true, tone: o.tone, state: o.state, use: o.use, ess, info: o.info ?? [], p };
}

const PTP: [string, string] = ['PTP', 'Verrouillé · domaine 127'];

const START: Flow[] = [
  // 2110 · Receivers
  f2110('rx1', 'in', 'CAM-PLATEAU-1', { label: 'Plateau large', scene: 'cam', tone: 'ok', state: 'Reçu · 2022-7 complet', from: 'Sony HDCU-5500', use: plugs('graphics', 'livecut', 'multiview', 'recplay'), video: ['1080p50', '2110-20'], audios: [['8 can.', '48 kHz']], anc: true, base: 4, nets: 'both', info: [['Émetteur', 'Sony HDCU-5500'], ['Connexion', 'NMOS'], PTP] }),
  f2110('rx2', 'in', 'CAM-PLATEAU-2', { label: 'Plateau serré', scene: 'ptz', tone: 'ok', state: 'Reçu · 2022-7 complet', from: 'Sony HDCU-5500', use: plugs('livecut', 'multiview'), video: ['1080p50', '2110-20'], audios: [['8 can.', '48 kHz']], base: 5, nets: 'both', info: [['Émetteur', 'Sony HDCU-5500'], ['Connexion', 'NMOS'], PTP] }),
  f2110('rx3', 'in', 'CAM-PTZ-3', { scene: 'ptz', tone: 'warn', state: 'Un réseau manque', from: 'Panasonic AW-UE160', use: plugs('multiview'), video: ['1080p50', '2110-20'], audios: [['2 can.', '48 kHz']], base: 6, nets: 'both', info: [['Émetteur', 'Panasonic AW-UE160'], ['Connexion', 'Ici'], PTP] }),
  f2110('rx4', 'in', 'MICROS-PLATEAU', { label: 'Micros plateau', scene: null, tone: 'ok', state: 'Reçu', from: 'Lawo A__stage', use: plugs('sound', 'livecut'), audios: [['16 can.', '48 kHz'], ['16 can.', '48 kHz', '125 µs']], base: 7, nets: 'r', info: [['Émetteur', 'Lawo A__stage'], ['Connexion', 'NMOS'], PTP] }),
  f2110('rx5', 'in', 'DUPLEX-PARIS', { label: 'Duplex Paris', scene: null, tone: 'warn', state: 'Non connecté', use: [], video: ['2160p50', 'JPEG XS 4 bpp'], audios: [['2 can.', '48 kHz']], base: 8, nets: 'both', info: [['Émetteur', '—'], ['Connexion', 'à connecter'], PTP] }),
  // 2110 · Senders
  f2110('tx1', 'out', 'STRATA-PGM', { label: 'PGM', scene: 'pgm', tone: 'ok', state: 'Envoyé', use: held('livecut', 'PGM'), video: ['1080p50', '2110-20'], audios: [['16 can.', '48 kHz']], anc: true, base: 1, nets: 'both', info: [['Port média', 'Réseaux A et B · 2022-7'], PTP] }),
  f2110('tx2', 'out', 'STRATA-CLEAN', { label: 'Clean', scene: 'cam', tone: 'ok', state: 'Envoyé', use: held('livecut', 'Clean'), video: ['1080p50', '2110-20'], audios: [['16 can.', '48 kHz']], base: 2, nets: 'both', info: [['Port média', 'Réseaux A et B · 2022-7'], PTP] }),
  f2110('tx3', 'out', 'STRATA-MV1', { label: 'Multiview 1', scene: 'mv', tone: 'ok', state: 'Envoyé', use: held('multiview', 'Mur 1'), video: ['1080p50', 'JPEG XS 6 bpp'], audios: [['2 can.', '48 kHz']], base: 3, nets: 'r', info: [['Port média', 'Réseau A'], PTP] }),
  f2110('tx4', 'out', 'STRATA-RETOUR', { label: 'Retour plateau', scene: 'ptz', tone: 'ok', state: 'Envoyé', use: fedBy('Plateau serré'), video: ['1080p50', '2110-20'], audios: [['2 can.', '48 kHz']], base: 4, nets: 'r', info: [['Port média', 'Réseau A'], PTP] }),
  f2110('tx5', 'out', 'STRATA-AUX', { label: 'AUX 1', scene: null, on: false, state: 'Coupé', use: [], video: ['1080i50', '2110-20'], audios: [['2 can.', '48 kHz']], base: 5, nets: 'both', info: [['Port média', 'Réseaux A et B · 2022-7'], PTP] }),
  // SDI · In / Out
  { id: 'si1', page: 'sdi', dir: 'in', name: 'Carte 1 · SDI 1', label: 'Caméra 1', logo: '', from: 'DeckLink 8K Pro', scene: 'cam', on: true, tone: 'ok', state: '1080i50', use: plugs('livecut', 'recplay'), ess: [{ name: 'Vidéo', chips: ['1080i50', 'YUV 10 bits'] }, { name: 'Audio', chips: ['16 can.', '48 kHz'] }], info: [['Connecteur', 'Carte 1 · SDI 1'], ['Synchro', 'Verrouillée']], p: {} },
  { id: 'si2', page: 'sdi', dir: 'in', name: 'Carte 1 · SDI 2', label: 'Caméra 2', logo: '', from: 'DeckLink 8K Pro', scene: 'ptz', on: true, tone: 'ok', state: '1080i50', use: plugs('livecut'), ess: [{ name: 'Vidéo', chips: ['1080i50', 'YUV 10 bits'] }, { name: 'Audio', chips: ['16 can.', '48 kHz'] }], info: [['Connecteur', 'Carte 1 · SDI 2'], ['Synchro', 'Verrouillée']], p: {} },
  { id: 'si3', page: 'sdi', dir: 'in', name: 'Carte 1 · SDI 3', label: '', logo: '', from: 'DeckLink 8K Pro', scene: null, on: true, tone: 'warn', state: 'Pas de signal', use: [], ess: [{ name: 'Vidéo', chips: ['—'] }], info: [['Connecteur', 'Carte 1 · SDI 3'], ['Synchro', '—']], p: {} },
  { id: 'si4', page: 'sdi', dir: 'in', name: 'Carte 1 · SDI 4', label: '', logo: '', from: 'DeckLink 8K Pro', scene: null, on: false, state: 'Coupée', use: [], ess: [{ name: 'Vidéo', chips: ['—'] }], info: [['Connecteur', 'Carte 1 · SDI 4'], ['Synchro', '—']], p: {} },
  { id: 'so1', page: 'sdi', dir: 'out', name: 'Carte 1 · Sortie 1', label: '', logo: '', from: 'DeckLink 8K Pro', scene: 'pgm', on: true, tone: 'ok', state: 'Envoyée', use: held('livecut', 'PGM'), ess: [{ name: 'Vidéo', chips: ['1080i50', 'YUV 10 bits'] }, { name: 'Audio', chips: ['16 can.', '48 kHz'] }], info: [['Connecteur', 'Carte 1 · Sortie 1'], ['Synchro', 'Verrouillée']], p: { src: '' } },
  { id: 'so2', page: 'sdi', dir: 'out', name: 'Carte 1 · Sortie 2', label: '', logo: '', from: 'DeckLink 8K Pro', scene: 'mv', on: true, tone: 'ok', state: 'Envoyée', use: held('multiview', 'Mur 2'), ess: [{ name: 'Vidéo', chips: ['1080p50', 'YUV 10 bits'] }, { name: 'Audio', chips: ['2 can.', '48 kHz'] }], info: [['Connecteur', 'Carte 1 · Sortie 2'], ['Synchro', 'Verrouillée']], p: { src: '' } },
  // NDI · Sources / Destinations
  { id: 'ni1', page: 'ndi', dir: 'in', name: 'STUDIO-A (Caméra PTZ)', label: 'PTZ studio', logo: '', from: 'STUDIO-A · 10.0.3.14', scene: 'ptz', on: true, tone: 'ok', state: 'Reçue', use: plugs('livecut', 'multiview', 'graphics'), ess: [{ name: 'Vidéo', chips: ['1080p25', 'SpeedHQ', '42 Mb/s'] }, { name: 'Audio', chips: ['2 can.', '48 kHz'] }], info: [['Machine', 'STUDIO-A · 10.0.3.14'], ['Version', 'NDI 6']], p: { bw: 'full' } },
  { id: 'ni2', page: 'ndi', dir: 'in', name: 'REGIE-2 (Prog)', label: 'Régie 2', logo: LOGO('R2', '#2563eb'), from: 'REGIE-2 · 10.0.3.40', scene: 'pgm', on: true, tone: 'ok', state: 'Reçue', use: plugs('multiview'), ess: [{ name: 'Vidéo', chips: ['1080i50', 'SpeedHQ', '125 Mb/s'] }, { name: 'Audio', chips: ['8 can.', '48 kHz'] }], info: [['Machine', 'REGIE-2 · 10.0.3.40'], ['Version', 'NDI 6']], p: { bw: 'full' } },
  { id: 'ni3', page: 'ndi', dir: 'in', name: 'LAPTOP-INVITE (Zoom)', label: '', logo: '', from: 'LAPTOP-INVITE', scene: null, on: true, tone: 'warn', state: 'Introuvable', use: [], ess: [{ name: 'Vidéo', chips: ['—'] }], info: [['Machine', 'LAPTOP-INVITE'], ['Version', '—']], p: { bw: 'low' } },
  { id: 'no1', page: 'ndi', dir: 'out', name: 'STRATA (PGM)', label: '', logo: '', scene: 'pgm', on: true, tone: 'ok', state: 'Envoyée · 2 clients', use: held('livecut', 'PGM'), ess: [{ name: 'Vidéo', chips: ['1080i50', 'SpeedHQ'] }, { name: 'Audio', chips: ['8 can.', '48 kHz'] }], info: [['Groupes', 'public'], ['Clients', '2']], p: { groups: 'public' } },
  { id: 'no2', page: 'ndi', dir: 'out', name: 'STRATA (Multiview)', label: '', logo: '', scene: 'mv', on: true, tone: 'ok', state: 'Envoyée · 1 client', use: held('multiview', 'Mur 1'), ess: [{ name: 'Vidéo', chips: ['1080p50', 'SpeedHQ'] }, { name: 'Audio', chips: ['2 can.', '48 kHz'] }], info: [['Groupes', 'public'], ['Clients', '1']], p: { groups: 'public' } },
  { id: 'no3', page: 'ndi', dir: 'out', name: 'STRATA (Retour)', label: '', logo: '', scene: null, on: false, state: 'Coupée', use: fedBy('Plateau large'), ess: [{ name: 'Vidéo', chips: ['1080p50', 'SpeedHQ'] }, { name: 'Audio', chips: ['2 can.', '48 kHz'] }], info: [['Groupes', 'régie'], ['Clients', '0']], p: { groups: 'régie' } },
  // IP · Sources / Destinations
  { id: 'ii1', page: 'ip', dir: 'in', proto: 'srt', name: 'Duplex Lyon', label: '', logo: '', from: 'SRT · 38 ms', scene: 'city', on: true, tone: 'ok', state: 'Reçu · 2 s d’avance', use: plugs('livecut', 'multiview', 'recplay'), ess: [{ name: 'Vidéo', chips: ['1080p25', 'H.264', '8 Mb/s'] }, { name: 'Audio', chips: ['AAC', '2 can.', '48 kHz'] }], info: [['Reçu', '1080p25 · H.264 · AAC'], ['RTT', '38 ms'], ['Pertes', '0,02 %']], p: { url: 'srt://lyon.duplex.example.net:9000' } },
  { id: 'ii2', page: 'ip', dir: 'in', proto: 'rtmp', name: 'Invité régie mobile', label: '', logo: '', from: 'RTMP', scene: null, on: true, state: 'En attente du flux', use: [], ess: [{ name: 'Vidéo', chips: ['—'] }], info: [['Reçu', '—']], p: { url: 'rtmp://strata.local/live/k7Q2' } },
  { id: 'ii3', page: 'ip', dir: 'in', proto: 'https', name: 'Chaîne partenaire', label: 'Partenaire', logo: LOGO('P', '#7c3aed'), from: 'HLS', scene: 'city', on: true, tone: 'ok', state: 'Reçu', use: plugs('multiview'), ess: [{ name: 'Vidéo', chips: ['720p50', 'H.264', '3 Mb/s'] }, { name: 'Audio', chips: ['AAC', '2 can.', '48 kHz'] }], info: [['Reçu', '720p50 · H.264 · AAC'], ['Segments', '6 s']], p: { url: 'https://partenaire.example.com/live/index.m3u8' } },
  { id: 'ii4', page: 'ip', dir: 'in', proto: 'rtsp', name: 'Caméra parking', label: '', logo: '', from: 'RTSP', scene: 'city', on: true, tone: 'ok', state: 'Reçu', use: plugs('probe'), ess: [{ name: 'Vidéo', chips: ['1080p30', 'H.265', '4 Mb/s'] }], info: [['Reçu', '1080p30 · H.265']], p: { url: 'rtsp://10.0.8.21:554/stream1' } },
  { id: 'ii5', page: 'ip', dir: 'in', proto: 'srt', name: 'Satellite TS', label: '', logo: '', from: 'SRT', scene: null, on: false, state: 'Coupée', use: [], ess: [{ name: 'Vidéo', chips: ['—'] }], info: [['Reçu', '—']], p: { url: 'srt://:9100?mode=listener' } },
  { id: 'io1', page: 'ip', dir: 'out', proto: 'rtmp', name: 'YouTube direct', label: '', logo: '', from: 'RTMPS', scene: 'pgm', on: true, tone: 'ok', state: 'À l’antenne · 6 012 kb/s', use: held('restream', 'YouTube'), ess: [{ name: 'Vidéo', chips: ['NVENC', '1080p50', '6 Mb/s'] }, { name: 'Audio', chips: ['AAC', '192 kb/s'] }], info: [['Répétées / perdues', '0 / 0']], p: { url: 'rtmps://a.rtmp.youtube.com/live2' } },
  { id: 'io2', page: 'ip', dir: 'out', proto: 'srt', name: 'Retour Lyon', label: '', logo: '', from: 'SRT', scene: 'ptz', on: true, tone: 'ok', state: 'À l’antenne · 4 980 kb/s', use: fedBy('Plateau serré'), ess: [{ name: 'Vidéo', chips: ['NVENC', '1080p25', '5 Mb/s'] }, { name: 'Audio', chips: ['AAC', '128 kb/s'] }], info: [['Répétées / perdues', '0 / 2']], p: { url: 'srt://lyon.duplex.example.net:9001' } },
  { id: 'io3', page: 'ip', dir: 'out', proto: 'hls', name: 'Web interne', label: '', logo: '', from: 'HLS', scene: null, on: false, state: 'Coupée', use: [], ess: [{ name: 'Vidéo', chips: ['x264', '720p25', '3 Mb/s'] }, { name: 'Audio', chips: ['AAC', '128 kb/s'] }], info: [], p: { url: 'http://strata.local/hls/web/index.m3u8' } },
];

const PAGE_NAME: Record<PageId, string> = { st2110: '2110', sdi: 'SDI', ndi: 'NDI', ip: 'IP' };
const TABS: Record<PageId, [string, string]> = { st2110: ['Receivers', 'Senders'], sdi: ['In', 'Out'], ndi: ['Sources', 'Destinations'], ip: ['Sources', 'Destinations'] };
const SRC_PROTO: [string, string][] = [['srt', 'SRT'], ['rtmp', 'RTMP'], ['rtsp', 'RTSP'], ['https', 'HTTP(S)'], ['youtube', 'YouTube'], ['udp', 'UDP'], ['rtp', 'RTP'], ['rist', 'RIST']];
const DST_PROTO: [string, string][] = [['srt', 'SRT'], ['rtmp', 'RTMP'], ['udp', 'UDP'], ['rtp', 'RTP'], ['rist', 'RIST'], ['hls', 'HLS'], ['html5', 'HTML5']];

const shown = (f: Flow) => f.label || f.name;
const deletable = (f: Flow) => f.page !== 'sdi';
const isSource = (f: Flow) => f.dir === 'in';
const tagOf = (f: Flow) => (f.page === 'ip' ? `IP · ${f.from?.split(' ')[0]}` : PAGE_NAME[f.page]);
const offText = (f: Flow) => (f.page === 'st2110' ? 'Coupé' : 'Coupée');

/** Les adresses d'une essence (2110 : rouge et bleu ; IP : l'URL, sur la première). */
function addrsOf(f: Flow, e: Ess, i: number): { net?: 'r' | 'b'; v: string }[] {
  if (f.page === 'st2110' && e.addr != null) {
    const nets: ('r' | 'b')[] = f.p.nets === 'both' ? ['r', 'b'] : [f.p.nets === 'b' ? 'b' : 'r'];
    return nets.map((n) => ({ net: n, v: `${f.p[`${e.addr}_${n}`]}:${f.p.port}` }));
  }
  if (f.page === 'ip' && i === 0) return [{ v: f.p.url }];
  return [];
}

// ---------- Les changements en suspens ----------
type FKey = 'label' | 'name' | 'nets' | 'bw' | 'groups' | 'url' | 'src' | `${number}_${'r' | 'b'}`;
const FIELD: Record<string, string> = { label: 'Libellé', name: 'Nom', nets: 'Réseaux', bw: 'Bande passante', groups: 'Groupes', url: 'URL', src: 'Source' };
const fieldName = (f: Flow, k: string) => {
  const m = /^(\d+)_([rb])$/.exec(k);
  return m ? `${f.ess[Number(m[1])]?.name} · ${m[2] === 'r' ? 'A' : 'B'}` : (FIELD[k] ?? k);
};
const NETS: Record<string, string> = { both: '2022-7', r: 'Rouge', b: 'Bleu' };
const BW: Record<string, string> = { full: 'Pleine', low: 'Réduite' };
const showVal = (k: string, v: string) => (k === 'nets' ? NETS[v] : k === 'bw' ? BW[v] : v === '' ? '—' : v);

interface Pend {
  del?: boolean;
  set: Partial<Record<FKey, string>>;
}

const Ctx = createContext<{ after: boolean }>({ after: true });

// ---------- L'aperçu, dessiné en direct ----------
function drawScene(g: CanvasRenderingContext2D, W: number, H: number, t: number, kind: Scene) {
  const k = W / 640;
  if (kind === 'mv') {
    const cols = ['#20232c', '#2b5fd9', '#3a3f4d', '#6b4a3a'];
    for (let i = 0; i < 4; i++) {
      g.fillStyle = cols[i];
      g.fillRect((i % 2) * (W / 2) + 2, Math.floor(i / 2) * (H / 2) + 2, W / 2 - 4, H / 2 - 4);
    }
    g.fillStyle = '#e6e8ee';
    g.font = `600 ${H / 16}px Inter, sans-serif`;
    g.textAlign = 'left';
    ['CAM 1', 'CAM 2', 'PGM', 'PVW'].forEach((s, i) => g.fillText(s, (i % 2) * (W / 2) + 10 * k, Math.floor(i / 2) * (H / 2) + H / 2 - 10 * k));
    return;
  }
  const sky = g.createLinearGradient(0, 0, 0, H);
  sky.addColorStop(0, kind === 'city' ? '#5b7fa8' : '#20232c');
  sky.addColorStop(1, kind === 'city' ? '#c9b38f' : '#3a3f4d');
  g.fillStyle = sky;
  g.fillRect(0, 0, W, H);
  const pan = (kind === 'ptz' ? Math.sin(t / 2600) * 60 : Math.sin(t / 5000) * 6) * k;
  if (kind === 'city') {
    for (let i = 0; i < 14; i++) {
      const h = (80 + ((i * 53) % 130)) * k;
      g.fillStyle = i % 2 ? '#3d4a5c' : '#4b5a6e';
      g.fillRect((i * 48 - 10) * k + pan, H - h, 44 * k, h);
    }
    g.fillStyle = '#2a2f38';
    g.fillRect(0, H - 40 * k, W, 40 * k);
    return;
  }
  g.fillStyle = '#14161c';
  g.fillRect(0, H * 0.72, W, H);
  g.fillStyle = '#2b5fd9';
  g.fillRect(W * 0.08 + pan, H * 0.18, W * 0.34, H * 0.42);
  g.fillStyle = '#e6e8ee';
  g.font = `700 ${H / 14}px Inter, sans-serif`;
  g.textAlign = 'left';
  g.fillText('JOURNAL', W * 0.11 + pan, H * 0.42);
  g.fillStyle = '#6b4a3a';
  g.beginPath();
  g.ellipse(W * 0.62 + pan * 0.6, H * 0.5, W * 0.07, H * 0.13, 0, 0, Math.PI * 2);
  g.fill();
  g.fillStyle = '#1d2b4a';
  g.fillRect(W * 0.52 + pan * 0.6, H * 0.62, W * 0.2, H * 0.3);
  if (kind === 'pgm') {
    g.fillStyle = 'rgba(10,20,40,.85)';
    g.fillRect(W * 0.06, H * 0.78, W * 0.6, H * 0.1);
    g.fillStyle = '#fff';
    g.font = `600 ${H / 20}px Inter, sans-serif`;
    g.fillText('Le journal · 13 h', W * 0.08, H * 0.845);
  }
}

function Live({ scene }: { scene: Scene }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let raf = 0;
    const draw = (t: number) => {
      const c = ref.current;
      if (c) {
        const r = c.getBoundingClientRect();
        const W = Math.max(160, Math.round(r.width * devicePixelRatio));
        const H = Math.round((W * 9) / 16);
        if (c.width !== W) [c.width, c.height] = [W, H];
        drawScene(c.getContext('2d')!, W, H, t, scene);
      }
      raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [scene]);
  return <canvas ref={ref} className="mq-cv" />;
}

/** Des niveaux qui bougent (dBFS). */
function useLevels(n: number, on: boolean) {
  const [lv, setLv] = useState<number[]>(() => Array(n).fill(-60));
  useEffect(() => {
    const id = setInterval(() => {
      const t = performance.now();
      setLv(Array.from({ length: n }, (_, i) => (!on ? -120 : -22 + 12 * Math.sin(t / 230 + i * 1.7) + Math.random() * 4)));
    }, 100);
    return () => clearInterval(id);
  }, [n, on]);
  return lv;
}

const channels = (f: Flow) => Number(/(\d+) can/.exec(f.ess.find((e) => e.name.startsWith('Audio'))?.chips[0] ?? '')?.[1] ?? 2);

function Pic({ f, big }: { f: Flow; big?: boolean }) {
  const audioOnly = f.page === 'st2110' && !f.ess.some((e) => e.name === 'Vidéo');
  const levels = useLevels(Math.min(big ? 16 : 8, channels(f)), f.on && audioOnly);
  if (audioOnly)
    return (
      <div className={big ? 'core-band-sound big' : 'core-band-sound'}>
        <Vu levels={levels} size={big ? 'full' : 'compact'} names={big ? true : undefined} />
      </div>
    );
  const live = f.on && f.scene;
  return (
    <div className="core-input-pic">
      {live ? <Live scene={f.scene} /> : f.on ? (f.tone === 'warn' || f.state === 'En attente du flux' ? '' : 'Pas d’image') : 'Coupé'}
      {big && live && <span className="core-fm-fmt">{f.ess[0]?.chips.find((c) => /^\d+[ip]\d+$/.test(c))}</span>}
    </div>
  );
}

// ---------- Les cartes ----------
function UseList({ f }: { f: Flow }) {
  if (!f.use.length) return <span className="core-fc-none">—</span>;
  return (
    <span className="core-fc-plugins">
      {f.use.map((u) => {
        const Icon = u.icon ? appIcon(u.icon) : null;
        return (
          <span key={u.name} className="core-fc-plugin">
            {u.lock ? (
              <Lock size={12} />
            ) : u.src ? (
              <Tv size={12} />
            ) : (
              Icon && (
                <span className="core-room-logo">
                  <Icon size={14} />
                </span>
              )
            )}
            {u.name}
          </span>
        );
      })}
    </span>
  );
}

function NameOf({ f }: { f: Flow }) {
  return (
    <span className="core-band-name">
      {isSource(f) && <SourceLogo s={{ label: shown(f), logo: f.logo }} size={18} />}
      <span>{shown(f)}</span>
    </span>
  );
}

/** L'interrupteur : sources (sauf les récepteurs 2110) et destinations. */
function Sw({ f, onToggle }: { f: Flow; onToggle: (on: boolean) => void }) {
  if (f.page === 'st2110' && f.dir === 'in') return null;
  return <Switch checked={f.on} onChange={onToggle} />;
}

/** Le bandeau d'aujourd'hui (FlowBand.tsx). */
function OldCard({ f, dirty, onOpen, onToggle }: { f: Flow; dirty: boolean; onOpen: () => void; onToggle: (on: boolean) => void }) {
  return (
    <Band
      pic={<Pic f={f} />}
      name={<NameOf f={f} />}
      from={[f.label ? f.name : null, f.from].filter(Boolean).join(' · ') || undefined}
      tone={f.on ? f.tone : f.tone === 'warn' ? 'warn' : undefined}
      state={f.state}
      use={<UseList f={f} />}
      on={f.on}
      dirty={dirty}
      lanes={f.ess.map((e, i) => (
        <Lane key={e.name} title={e.name} what={e.chips.filter((c) => c !== '—').join(' · ') || undefined}>
          {addrsOf(f, e, i).map((a) => (
            <LaneAddr key={a.v} letter={a.net ? <em className={`core-net-${a.net}`}>{a.net === 'r' ? 'A' : 'B'}</em> : undefined} tone={f.on ? (a.net === 'b' && f.tone === 'warn' ? 'warn' : f.tone) : undefined}>
              {a.v}
            </LaneAddr>
          ))}
          {f.page === 'st2110' && <Spark on={f.on && f.tone !== undefined} />}
        </Lane>
      ))}
      sw={<Sw f={f} onToggle={onToggle} />}
      onOpen={onOpen}
    />
  );
}

function Spark({ on }: { on: boolean }) {
  return (
    <span className="core-spark" aria-hidden="true">
      {Array.from({ length: 30 }, (_, i) => (
        <i key={i} style={{ height: on ? `${70 + ((i * 37) % 23)}%` : '8%' }} />
      ))}
    </span>
  );
}

/** La carte revue : à gauche le nom, l'état et qui l'utilise ; à droite les infos techniques, puis
 * Modifier, Supprimer et l'interrupteur. */
function NewCard({ f, dirty, gone, onOpen, onDelete, onRestore, onToggle }: { f: Flow; dirty: boolean; gone: boolean; onOpen: () => void; onDelete: () => void; onRestore: () => void; onToggle: (on: boolean) => void }) {
  const stop = { onClick: (e: RMouse) => e.stopPropagation(), onKeyDown: (e: RKey) => e.stopPropagation() };
  return (
    <div
      className={`mq-card${f.on ? '' : ' off'}${dirty ? ' core-dirty' : ''}${gone ? ' gone' : ''}`}
      role="button"
      tabIndex={0}
      onClick={gone ? undefined : onOpen}
      onKeyDown={(e) => {
        if (!gone && e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
          e.preventDefault();
          onOpen();
        }
      }}
    >
      <div className="core-band-pic">
        <Pic f={f} />
      </div>
      <div className="mq-main">
        <div className="mq-title">
          <b>
            <NameOf f={f} />
          </b>
          {(f.label || f.from) && <span className="mq-from">{[f.label ? f.name : null, f.from].filter(Boolean).join(' · ')}</span>}
        </div>
        {gone ? (
          <BandState>Supprimé</BandState>
        ) : (
          <BandState tone={f.on ? f.tone : f.tone === 'warn' ? 'warn' : undefined}>{f.state}</BandState>
        )}
        <span className="core-band-use">
          <UseList f={f} />
        </span>
      </div>
      <div className="mq-tech">
        {f.ess.map((e, i) => ({ e, i, chips: e.chips.filter((c) => c !== '—'), addrs: addrsOf(f, e, i) })).filter((x) => x.chips.length || x.addrs.length).map(({ e, chips, addrs }) => (
          <Fragment key={e.name}>
            <span className="mq-tk">{e.name}</span>
            <span className="mq-chips">
              {chips.map((c) => (
                <span key={c} className="mq-chip">
                  {c}
                </span>
              ))}
            </span>
            <span className="mq-addrs">
              {addrs.map((a) => (
                <span key={a.v} className="core-lane-ip" title={a.v}>
                  {a.net && <em className={`core-net-${a.net}`}>{a.net === 'r' ? 'A' : 'B'}</em>}
                  <Dot tone={f.on ? (a.net === 'b' && f.tone === 'warn' ? 'warn' : f.tone) : undefined} />
                  <span className="core-lane-v">{a.v}</span>
                </span>
              ))}
            </span>
          </Fragment>
        ))}
      </div>
      <div className="mq-act" {...stop}>
        {gone ? (
          <button type="button" className="st-btn small" onClick={onRestore}>
            <Undo2 size={13} /> Rétablir
          </button>
        ) : (
          <>
            <button type="button" className="st-icon-btn ghost" data-tip="Modifier" aria-label="Modifier" onClick={onOpen}>
              <Pencil size={15} />
            </button>
            {deletable(f) ? (
              <button type="button" className="st-icon-btn ghost" data-tip="Supprimer" aria-label="Supprimer" onClick={onDelete}>
                <Trash2 size={15} />
              </button>
            ) : (
              <span className="mq-nodel" />
            )}
            <span className="mq-sw">
              <Sw f={f} onToggle={onToggle} />
            </span>
          </>
        )}
      </div>
    </div>
  );
}

// ---------- La fenêtre (Modifier) ----------
const askDelete = (f: Flow) => confirmDialog({ title: `Supprimer ${shown(f)} ?`, confirm: 'Supprimer', cancel: 'Garder', danger: true });

function FlowWindow({ f, base, onClose, onOk, onDelete, onToggle }: { f: Flow; base: Flow; onClose: () => void; onOk: (v: Flow) => void; onDelete: () => void; onToggle: (on: boolean) => void }) {
  const [d, setD] = useState<Flow>(f);
  const set = (k: string, v: string) => setD((x) => ({ ...x, p: { ...x.p, [k]: v } }));
  const src = isSource(d);
  const input = (k: string, mono?: boolean) => <input className={mono ? 'st-mono' : undefined} value={d.p[k] ?? ''} onChange={(e) => set(k, e.target.value)} />;
  const dirty = (k: string) => ((k === 'label' || k === 'name' ? d[k] : d.p[k]) !== (k === 'label' || k === 'name' ? base[k] : base.p[k]) ? 'core-dirty' : undefined);
  const nets: ('r' | 'b')[] = d.p.nets === 'both' ? ['r', 'b'] : [d.p.nets === 'b' ? 'b' : 'r'];
  return (
    <Modal
      wide
      title={
        <span className="core-fm-head">
          {src && <SourceLogo s={{ label: shown(d), logo: d.logo }} size={30} />}
          <span className="core-fm-name">{shown(d)}</span>
          <span className="core-so-tag">{tagOf(d)}</span>
          <BandState tone={d.on ? d.tone : undefined}>{d.state}</BandState>
          <span className="core-grow" />
          <Sw f={d} onToggle={(on) => (setD({ ...d, on }), onToggle(on))} />
        </span>
      }
      onClose={onClose}
      onSubmit={() => onOk(d)}
      footer={
        <>
          {deletable(d) && (
            <button type="button" className="st-btn" onClick={() => void askDelete(d).then((ok) => ok && onDelete())}>
              Supprimer
            </button>
          )}
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary">
            OK
          </button>
        </>
      }
    >
      <div className="core-fm">
        <div className="core-fm-left">
          <div className="core-fm-media">
            <Pic f={d} big />
          </div>
          {d.ess.map((e) => (
            <FlowLine key={e.name} label={e.name}>
              {e.chips.join(' · ')}
            </FlowLine>
          ))}
          {d.info.map(([k, v]) => (
            <FlowLine key={k} label={k}>
              {v}
            </FlowLine>
          ))}
        </div>
        <div className="core-fm-right core-fm-set">
          <FieldGrid two>
            {src ? (
              <>
                <Field label="Libellé" className={dirty('label')}>
                  <input value={d.label} maxLength={80} placeholder={d.name} onChange={(e) => setD({ ...d, label: e.target.value })} />
                </Field>
                <Field group label="Logo">
                  <div className="st-row core-src-logo-pick">
                    <SourceLogo s={{ label: shown(d), logo: d.logo }} size={32} />
                    <label className="st-btn small">
                      <ImagePlus size={14} /> {d.logo ? 'Changer…' : 'Choisir…'}
                      <input type="file" accept="image/*" hidden />
                    </label>
                  </div>
                </Field>
              </>
            ) : (
              <Field label="Nom" className={dirty('name')}>
                <input value={d.name} onChange={(e) => setD({ ...d, name: e.target.value })} />
              </Field>
            )}
          </FieldGrid>
          {d.page !== 'sdi' && <div className="core-fm-sep" />}
          {d.page === 'st2110' && (
            <>
              <FieldGrid two>
                <Field group label="Réseaux" className={dirty('nets')}>
                  <Segmented
                    value={d.p.nets}
                    options={[
                      { value: 'r', label: 'Rouge' },
                      { value: 'b', label: 'Bleu' },
                      { value: 'both', label: '2022-7' },
                    ]}
                    onChange={(v) => set('nets', v)}
                  />
                </Field>
              </FieldGrid>
              <table className="core-fm-t mq-ess">
                <thead>
                  <tr>
                    <th>Essence</th>
                    {nets.map((n) => (
                      <th key={n}>{n === 'r' ? 'Rouge' : 'Bleu'}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {d.ess.map((e, i) => (
                    <tr key={e.name}>
                      <td>
                        <b>{e.name}</b>
                        <small>{e.chips.join(' · ')}</small>
                      </td>
                      {nets.map((n) => (
                        <td key={n} className={dirty(`${i}_${n}`)}>
                          {input(`${i}_${n}`, true)}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}
          {d.page === 'ndi' && (
            <FieldGrid two>
              {src ? (
                <Field group label="Bande passante" className={dirty('bw')}>
                  <Segmented
                    value={d.p.bw}
                    options={[
                      { value: 'full', label: 'Pleine' },
                      { value: 'low', label: 'Réduite' },
                    ]}
                    onChange={(v) => set('bw', v)}
                  />
                </Field>
              ) : (
                <Field label="Groupes" className={dirty('groups')}>
                  {input('groups')}
                </Field>
              )}
            </FieldGrid>
          )}
          {d.page === 'ip' && (
            <Field label="URL" className={dirty('url')}>
              {input('url', true)}
            </Field>
          )}
          {d.page === 'sdi' && !src && (
            <FieldGrid two>
              <Field group label="Source" className={dirty('src')}>
                <Dropdown value={d.p.src} options={[{ value: '', label: d.use[0]?.name ?? '—' }, { value: 'Plateau large', label: 'Plateau large' }, { value: 'Duplex Lyon', label: 'Duplex Lyon' }]} onChange={(v) => set('src', v)} />
              </Field>
            </FieldGrid>
          )}
        </div>
      </div>
    </Modal>
  );
}

// ---------- Le récapitulatif ----------
interface Line {
  id: string;
  key: string;
  path: string[];
  field: string;
  del?: boolean;
  from?: string;
  to?: string;
}

function Recap({ lines, busy, onDrop, onSave, onClose }: { lines: Line[]; busy: boolean; onDrop: (l: Line) => void; onSave: () => void; onClose: () => void }) {
  const n = lines.length;
  return (
    <Modal
      wide
      title={
        <>
          Changements <span className="core-recap-count">{n}</span>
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
          <div key={l.id} className="core-recap-l">
            <span className="core-recap-path">
              {l.path.map((p, i) => (
                <Fragment key={i}>
                  <span>{p}</span>
                  <ChevronRight size={12} />
                </Fragment>
              ))}
              <b>{l.field}</b>
            </span>
            <span className="core-recap-v">
              {l.del ? (
                <span className="core-recap-new">Supprimé</span>
              ) : (
                <>
                  <span className="core-recap-old">{l.from}</span>
                  <ChevronRight size={13} />
                  <span className="core-recap-new">{l.to}</span>
                </>
              )}
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(l)}>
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

function Nav({ page, setPage, marked }: { page: PageId; setPage: (p: PageId) => void; marked: Set<PageId> }) {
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
        {FLOW_ORDER.map((k) =>
          k === 'mire' ? (
            <NavItem key={k} icon={FLOW_ICON[k]} label={t('Test patterns')} onClick={go} />
          ) : (
            <NavItem key={k} icon={FLOW_ICON[k]} label={flowLabel(k)} on={page === k} status={(marked.has(k) ? 'mq' : undefined) as never} onClick={() => setPage(k)} />
          ),
        )}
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
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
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

// ---------- La page d'un type ----------
type Filter = 'all' | 'on' | 'off' | 'plugin' | 'source' | 'used';
const FILTERS_SRC: [Filter, string][] = [['all', 'Toutes'], ['on', 'Actives'], ['off', 'Coupées']];
const FILTERS_DST: [Filter, string][] = [['all', 'Toutes'], ['plugin', 'Plugin'], ['source', 'Source'], ['used', 'Utilisées'], ['off', 'Coupées']];
const passes = (x: Filter, f: Flow) =>
  x === 'all' ? true : x === 'on' ? f.on : x === 'off' ? !f.on : x === 'plugin' ? f.use.some((u) => !u.src) : x === 'source' ? f.use.some((u) => u.src) : f.use.some((u) => u.lock);

function FlowPage({ page, list, pend, dirtyTabs, onOpen, onDelete, onRestore, onToggle }: {
  page: PageId;
  list: Flow[];
  pend: Record<string, Pend>;
  dirtyTabs: Set<string>;
  onOpen: (id: string) => void;
  onDelete: (f: Flow) => void;
  onRestore: (id: string) => void;
  onToggle: (id: string, on: boolean) => void;
}) {
  const { after } = useContext(Ctx);
  const [dir, setDir] = useState<Dir>('in');
  const [filter, setFilter] = useState<Filter>('all');
  const [proto, setProto] = useState('all');
  const Icon = FLOW_ICON[page];
  const all = list.filter((f) => f.page === page);
  const side = all.filter((f) => f.dir === dir);
  const out = dir === 'out';
  const bottom: [string, string][] = page === 'ip' ? [['all', 'Tous'], ...(out ? DST_PROTO : SRC_PROTO)] : out ? FILTERS_DST : FILTERS_SRC;
  const pass = (k: string, f: Flow) => (page === 'ip' ? k === 'all' || f.proto === k : passes(k as Filter, f));
  const cur = page === 'ip' ? proto : filter;
  // Avant : supprimé en attente, il disparaît (comme aujourd'hui) ; après : il reste, barré, à rétablir.
  const rows = side.filter((f) => pass(cur, f) && (after || !pend[f.id]?.del));
  const [inTab, outTab] = TABS[page];
  const tabDot = (d: Dir) => (dirtyTabs.has(`${page}.${d}`) ? <span className="st-dot mq" /> : null);
  return (
    <>
      <PageHero
        icon={<Icon size={26} />}
        title={flowLabel(page)}
        actions={
          <>
            {page === 'st2110' && (
              <span className="core-2110-badges">
                <Badge>
                  <Dot tone="ok" /> PTP 127
                </Badge>
                <Badge>
                  <Dot tone="warn" /> 2022-7
                </Badge>
              </span>
            )}
            {page !== 'sdi' && (
              <button type="button" className="st-btn primary">
                <Plus size={14} /> {t('New flow')}
              </button>
            )}
          </>
        }
        tabs={[
          { id: 'in', label: <>{inTab} {tabDot('in')}</>, count: all.filter((f) => f.dir === 'in').length },
          { id: 'out', label: <>{outTab} {tabDot('out')}</>, count: all.filter((f) => f.dir === 'out').length },
        ]}
        value={dir}
        onTab={(v) => {
          setDir(v as Dir);
          setFilter('all');
          setProto('all');
        }}
      />
      {rows.length > 0 &&
        (after ? (
          <div className="core-bands">
            {rows.map((f) => (
              <NewCard
                key={f.id}
                f={f}
                dirty={!!pend[f.id] && !pend[f.id].del}
                gone={!!pend[f.id]?.del}
                onOpen={() => onOpen(f.id)}
                onDelete={() => onDelete(f)}
                onRestore={() => onRestore(f.id)}
                onToggle={(on) => onToggle(f.id, on)}
              />
            ))}
          </div>
        ) : (
          <Bands>
            {rows.map((f) => (
              <OldCard key={f.id} f={f} dirty={!!pend[f.id]} onOpen={() => onOpen(f.id)} onToggle={(on) => onToggle(f.id, on)} />
            ))}
          </Bands>
        ))}
      <nav className="core-bottom-tabs" aria-label="Filtre">
        {bottom.map(([k, label]) => (
          <button key={k} type="button" className={cur === k ? 'on' : undefined} aria-pressed={cur === k} onClick={() => (page === 'ip' ? setProto(k) : setFilter(k as Filter))}>
            {label}
            <small>{side.filter((f) => pass(k, f)).length}</small>
          </button>
        ))}
      </nav>
    </>
  );
}

// ---------- L'appli ----------
function App() {
  const [after, setAfter] = useState(true);
  const [page, setPage] = useState<PageId>('st2110');
  const [saved, setSaved] = useState<Flow[]>(START);
  const [pend, setPend] = useState<Record<string, Pend>>({});
  const [open, setOpen] = useState<string | null>(null);
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);

  // Ce que montrent les pages : l'enregistré, avec les changements en attente par-dessus.
  const view = saved.map((f) => {
    const s = pend[f.id]?.set;
    if (!s) return f;
    const { label, name, ...p } = s;
    return { ...f, label: label ?? f.label, name: name ?? f.name, p: { ...f.p, ...(p as Params) } };
  });

  const lines: Line[] = [];
  for (const f of saved) {
    const c = pend[f.id];
    if (!c) continue;
    const path = [PAGE_NAME[f.page], TABS[f.page][f.dir === 'in' ? 0 : 1]];
    if (c.del) lines.push({ id: `${f.id}#del`, key: f.id, path, field: shown(f), del: true });
    else
      for (const [k, v] of Object.entries(c.set))
        lines.push({ id: `${f.id}#${k}`, key: f.id, path: [...path, shown(f)], field: fieldName(f, k), from: showVal(k, k === 'label' || k === 'name' ? f[k] || f.name : f.p[k]), to: showVal(k, k === 'label' && !v ? f.name : (v as string)) });
  }
  const n = lines.length;
  const marked = new Set(saved.filter((f) => pend[f.id]).map((f) => f.page));
  const dirtyTabs = new Set(saved.filter((f) => pend[f.id]).map((f) => `${f.page}.${f.dir}`));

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

  const remove = (id: string) => setPend((x) => ({ ...x, [id]: { del: true, set: {} } }));
  const restore = (id: string) =>
    setPend((x) => {
      const { [id]: _, ...rest } = x;
      return rest;
    });
  const del = (f: Flow) => void askDelete(f).then((ok) => ok && remove(f.id));
  const toggle = (id: string, on: boolean) => setSaved((l) => l.map((f) => (f.id === id ? { ...f, on, tone: on ? (f.tone ?? 'ok') : f.tone, state: on ? (f.dir === 'in' ? 'Reçue' : 'Envoyée') : offText(f) } : f)));
  const ok = (v: Flow) => {
    const f = saved.find((x) => x.id === v.id)!;
    const set: Pend['set'] = {};
    if (v.label !== f.label) set.label = v.label;
    if (v.name !== f.name) set.name = v.name;
    for (const k of Object.keys(v.p)) if (v.p[k] !== f.p[k]) set[k as FKey] = v.p[k];
    setPend((x) => {
      const { [v.id]: _, ...rest } = x;
      return Object.keys(set).length ? { ...rest, [v.id]: { set } } : rest;
    });
    setOpen(null);
  };
  const drop = (l: Line) =>
    setPend((x) => {
      const c = x[l.key];
      if (!c || c.del) return Object.fromEntries(Object.entries(x).filter(([k]) => k !== l.key));
      const k = l.id.split('#')[1] as FKey;
      const { [k]: _, ...set } = c.set;
      return Object.keys(set).length ? { ...x, [l.key]: { set } } : Object.fromEntries(Object.entries(x).filter(([y]) => y !== l.key));
    });
  const discard = () =>
    void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((y) => y && setPend({}));
  const save = () => {
    setBusy(true);
    setTimeout(() => {
      setSaved(view.filter((f) => !pend[f.id]?.del));
      setPend({});
      setBusy(false);
    }, 900);
  };
  const opened = view.find((f) => f.id === open);

  return (
    <Ctx.Provider value={{ after }}>
      <div className="st-app">
        <TopBar
          module="Core"
          end={
            <>
              <Segmented
                className="mq-ba"
                value={after ? 'after' : 'before'}
                options={[
                  { value: 'before', label: 'Avant' },
                  { value: 'after', label: 'Après' },
                ]}
                onChange={(v) => setAfter(v === 'after')}
              />
              {n > 0 && (
                <span className="core-save">
                  <button type="button" className="st-btn" onClick={discard}>
                    <RotateCcw size={14} /> Annuler
                  </button>
                  <button type="button" className="st-btn primary" onClick={() => setRecap(true)}>
                    <Save size={14} /> Enregistrer <span className="core-save-n">{n}</span>
                  </button>
                </span>
              )}
              <ServerClock name="strata-01" tz="Europe/Paris" />
              <button type="button" className="st-help" title={t('Theme')}>
                <Moon size={17} />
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
          <SidePage key={page} className="core-settings" nav={<Nav page={page} setPage={setPage} marked={marked} />}>
            <FlowPage page={page} list={view} pend={pend} dirtyTabs={dirtyTabs} onOpen={setOpen} onDelete={del} onRestore={restore} onToggle={toggle} />
          </SidePage>
        </div>
        {opened && (
          <FlowWindow
            key={opened.id}
            f={opened}
            base={saved.find((x) => x.id === opened.id)!}
            onClose={() => setOpen(null)}
            onOk={ok}
            onDelete={() => {
              remove(opened.id);
              setOpen(null);
            }}
            onToggle={(on) => toggle(opened.id, on)}
          />
        )}
        {recap && n > 0 && <Recap lines={lines} busy={busy} onDrop={drop} onSave={save} onClose={() => setRecap(false)} />}
        <DialogHost />
        <Toasts />
      </div>
    </Ctx.Provider>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
