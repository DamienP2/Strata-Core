// Maquette : Exploitation › Routage, en liens (remplace Flux › Gestion des flux). À gauche les Sources
// (ce qui peut alimenter : entrées du serveur, sorties des plugins), à droite les Destinations (ce qui
// peut être alimenté : sorties du serveur, entrées des plugins). Deux variantes à comparer :
// A, deux colonnes (un plugin est « déplié » : ses sorties dans Sources, ses entrées dans Destinations,
// tous les liens vont de gauche à droite, un lien direct est un lien comme un autre) ;
// B, trois colonnes (un plugin est une carte au milieu, entrées à gauche, sorties à droite ; un lien
// direct passe en ligne droite derrière la colonne du milieu).
// Le routage touche l'antenne : chaque action s'applique tout de suite (pas d'« Enregistrer ») ; la
// confirmation de remplacement reste, et « Annuler » est offert 5 s après chaque action. Une source
// en veille qu'on relie démarre (préchauffe) : son lien est en pointillé un court instant.
// Relier (toucher un port, puis la cible ou le menu ; glisser sur ordinateur), couper (cliquer un
// lien), focus (cliquer un nom), recherche, filtres, liens hors écran, « Garder actif », grille Sources × Destinations,
// téléphone (une colonne à la fois). Vrais composants et vrai CSS du Core ; données fausses, sans
// serveur. Construite par docs/maquettes/build-liens.mjs : docs/maquettes/liens.html.
import { StrictMode, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowDown, ArrowLeft, ArrowLeftRight, ArrowRight, ArrowUp, BellRing, BrainCircuit, Check, ChevronDown, ChevronRight, ChevronsLeftRight, ChevronsRightLeft, CircleHelp, Clapperboard,
  Clock, CloudDownload, Ellipsis, EthernetPort, FileCog, FlaskConical, Gauge, Globe, Gpu as GpuIcon, Grid3x3, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, LoaderCircle, Moon, Network,
  Newspaper, Pin, PinOff, Plus, ScrollText, Search, Server as ServersIcon, ServerCog, Settings as SettingsIcon, Sun, ToggleRight, Undo2, Unlink, Users, Workflow, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { ContextMenuHost, DialogHost, Dropdown, NavItem, NavSection, Segmented, ServerClock, SidePage, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, openContextMenu, setLang, setTheme, t, type MenuEntry } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { PluginIcon } from '../src/settings/hardware/Dest';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { SourceLogo } from '../src/settings/SourceIdentity';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type Kind = '2110' | 'sdi' | 'ndi' | 'ip' | 'mire';
type OutKind = Exclude<Kind, 'mire'>;
const KIND_LABEL: Record<Kind, string> = { '2110': '2110', sdi: 'SDI', ndi: 'NDI', ip: 'IP', mire: 'Mires' };
const KINDS: Kind[] = ['2110', 'sdi', 'ndi', 'ip', 'mire'];
const OUT_KINDS: OutKind[] = ['2110', 'sdi', 'ndi', 'ip'];
const KIND_ICON: Record<Kind, (typeof FLOW_ICON)['sdi']> = { '2110': FLOW_ICON.st2110, sdi: FLOW_ICON.sdi, ndi: FLOW_ICON.ndi, ip: FLOW_ICON.ip, mire: FLOW_ICON.mire };

/** Une entrée du serveur (`always` : toujours active, entrée SDI ou SRT en écoute). */
interface In { id: string; label: string; kind: Kind; detail?: string; fault?: boolean; always?: boolean; pic: string; logo?: string }
/** Une sortie du serveur. */
interface Out { id: string; label: string; kind: OutKind; detail?: string; fault?: boolean }
/** Un plugin : ses entrées (ports où l'on branche une source), ses sorties (ports A, B…). */
interface Plug { id: string; name: string; icon: string; ins: string[]; outs: string[]; fault?: boolean }
/** Les liens : port d'arrivée (`d:` sortie, `i:` entrée d'un plugin) → port de départ (`s:` entrée, `o:` sortie d'un plugin). */
type Routes = Record<string, string>;
interface World { ins: In[]; outs: Out[]; plugs: Plug[]; routes: Routes; pins: string[]; closed: string[]; gclosed: string[] }

const scene = (h: number) => `radial-gradient(70% 90% at 30% 35%, hsl(${h} 38% 62%), transparent 70%), linear-gradient(160deg, hsl(${(h + 30) % 360} 28% 26%), #0b0d10)`;
const BARS = 'linear-gradient(90deg,#c0c0c0 0 14%,#c0c000 0 28%,#00c0c0 0 42%,#00c000 0 57%,#c000c0 0 71%,#c00000 0 85%,#0000c0 0)';
const svgLogo = (bg: string, text: string) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="${bg}"/><text x="32" y="41" font-family="Arial,sans-serif" font-size="24" font-weight="700" fill="#fff" text-anchor="middle">${text}</text></svg>`)}`;
const hash = (s: string) => [...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 7);

function small(): World {
  return {
    ins: [
      { id: 'cam1', label: 'CAM 1', kind: '2110', detail: 'Sony HDC-5500', pic: scene(30) },
      { id: 'cam2', label: 'CAM 2', kind: '2110', detail: 'Sony HDC-5500', pic: scene(210) },
      { id: 'cam3', label: 'CAM 3', kind: '2110', detail: 'Sony HDC-5500', pic: scene(120) },
      { id: 'sdi1', label: 'Plateau large', kind: 'sdi', always: true, pic: scene(40) },
      { id: 'sdi2', label: 'Duplex', kind: 'sdi', always: true, pic: scene(200) },
      { id: 'ptz', label: 'PTZ Plateau', kind: 'ndi', pic: scene(100) },
      { id: 'invite', label: 'Ordinateur invité', kind: 'ndi', pic: scene(260) },
      { id: 'srt', label: 'Correspondant Lyon', kind: 'ip', always: true, pic: scene(0), logo: svgLogo('#e63946', 'LY') },
      { id: 'rtmp', label: 'RTMP Régions', kind: 'ip', fault: true, pic: scene(320) },
      { id: 'bars', label: 'Barres', kind: 'mire', pic: BARS },
      { id: 'black', label: 'Noir', kind: 'mire', pic: '#000' },
    ],
    plugs: [
      { id: 'graphics', name: 'Graphics', icon: 'layers', ins: ['Caméra 1', 'Caméra 2'], outs: ['PGM', 'Fill'] },
      { id: 'livecut', name: 'LiveCut', icon: 'scissors', ins: ['Cam 1', 'Cam 2', 'Cam 3', 'Cam 4'], outs: ['PGM'] },
      { id: 'air', name: 'Air', icon: 'recplay', ins: ['Rec 1'], outs: ['Player 1', 'Player 2'] },
    ],
    outs: [
      { id: 'pgm', label: 'PGM 2110', kind: '2110', detail: '239.10.1.1' },
      { id: 'ret', label: 'Retour plateau', kind: '2110', detail: '239.10.1.2' },
      { id: 'o1', label: 'SDI Out 1', kind: 'sdi' },
      { id: 'o2', label: 'SDI Out 2', kind: 'sdi' },
      { id: 'o3', label: 'SDI Out 3', kind: 'sdi' },
      { id: 'o4', label: 'SDI Out 4', kind: 'sdi' },
      { id: 'hab', label: 'Habillage', kind: 'ndi', fault: true },
      { id: 'yt', label: 'YouTube', kind: 'ip' },
      { id: 'fb', label: 'Facebook', kind: 'ip' },
    ],
    routes: {
      'd:pgm': 's:cam2',
      'i:graphics/0': 's:cam1',
      'd:yt': 'o:graphics/0',
      'i:livecut/0': 's:cam1',
      'i:livecut/1': 's:cam2',
      'i:livecut/2': 's:ptz',
      'd:ret': 'o:livecut/0',
      'd:hab': 'o:graphics/1',
      'i:air/0': 's:sdi1',
      'd:o1': 'o:air/0',
      'd:o2': 's:sdi2',
      'd:o4': 's:bars',
    },
    pins: ['s:cam3'],
    closed: [],
    gclosed: [],
  };
}

function big(): World {
  const ins: In[] = [];
  for (let i = 1; i <= 16; i++) ins.push({ id: `cam${i}`, label: `CAM ${i}`, kind: '2110', detail: 'Sony HDC-5500', pic: scene(i * 37), fault: i === 11 });
  ins.push({ id: 'stb', label: 'Studio B', kind: '2110', pic: scene(215), logo: svgLogo('#1d3557', 'SB') }, { id: 'stc', label: 'Studio C', kind: '2110', pic: scene(160) });
  for (let i = 1; i <= 6; i++) ins.push({ id: `ext${i}`, label: `Ext ${i}`, kind: '2110', pic: scene(i * 53) });
  for (let i = 1; i <= 8; i++) ins.push({ id: `dka${i}`, label: `DeckLink A · ${i}`, kind: 'sdi', detail: 'DeckLink 8K Pro', always: true, pic: scene(i * 41 + 9) });
  const hosts = ['PTZ-01', 'PTZ-02', 'PTZ-03', 'PTZ-04', 'VMIX-01', 'VMIX-02', 'TRICASTER', 'LAPTOP-07', 'LAPTOP-12', 'STUDIO-B', 'REGIE-2', 'MEDIA-03', 'OBS-PC', 'IPAD-JRN', 'CASPAR-1', 'PROMPT-01'];
  const chans = ['Output 1', 'PGM', 'PVW', 'Cam', 'Output 2', 'Écran', 'Aux'];
  for (let i = 0; i < 62; i++) {
    const label = `${hosts[i % hosts.length]} (${chans[Math.floor(i / hosts.length) % chans.length]})`;
    ins.push({ id: `ndi${i}`, label, kind: 'ndi', pic: scene(i * 23), fault: i === 17 || i === 44 });
  }
  const ip: [string, boolean?][] = [['SRT Lyon', true], ['SRT Marseille'], ['SRT Bordeaux'], ['RTMP Régions'], ['HLS Météo'], ['YouTube Ext'], ['SRT Car régie', true], ['RTMP Invité']];
  ip.forEach(([label, always], i) => ins.push({ id: `ip${i}`, label, kind: 'ip', always, pic: scene(i * 61 + 5), fault: i === 3 }));
  [['bars', 'Barres', BARS], ['black', 'Noir', '#000'], ['check', 'Damier', 'repeating-conic-gradient(#ddd 0 25%, #222 0 50%) 0 0/8px 8px'], ['ramp', 'Rampe', 'linear-gradient(90deg,#000,#fff)'], ['tone', 'Mire 1 kHz', scene(90)], ['sweep', 'Balayage', scene(300)]].forEach(([id, label, pic]) =>
    ins.push({ id, label, kind: 'mire', pic }),
  );

  const outs: Out[] = [];
  ['PGM 2110', 'PVW', 'Clean'].forEach((label, i) => outs.push({ id: `t${i}`, label, kind: '2110', detail: `239.10.1.${i + 1}` }));
  for (let i = 1; i <= 12; i++) outs.push({ id: `aux${i}`, label: `Aux ${i}`, kind: '2110', detail: `239.10.2.${i}` });
  for (let i = 1; i <= 5; i++) outs.push({ id: `ret${i}`, label: `Retour ${i}`, kind: '2110', detail: `239.10.3.${i}` });
  for (let i = 1; i <= 8; i++) outs.push({ id: `dkb${i}`, label: `DeckLink B · ${i}`, kind: 'sdi' });
  ['Habillage', 'Retour', 'Multiview', 'Prompteur', 'Studio', 'Écran'].forEach((label, i) => outs.push({ id: `nd${i}`, label, kind: 'ndi', fault: i === 3 }));
  ['YouTube', 'Facebook', 'Twitch', 'Diffusion SRT', 'CDN 1', 'CDN 2', 'Archive SRT', 'LinkedIn'].forEach((label, i) => outs.push({ id: `io${i}`, label, kind: 'ip' }));

  const plugs: Plug[] = [
    { id: 'graphics', name: 'Graphics', icon: 'layers', ins: ['Caméra 1', 'Caméra 2', 'Caméra 3', 'Caméra 4'], outs: ['PGM', 'Fill', 'Key'] },
    { id: 'livecut', name: 'LiveCut', icon: 'scissors', ins: Array.from({ length: 8 }, (_, i) => `Cam ${i + 1}`), outs: ['PGM', 'PVW'] },
    { id: 'air', name: 'Air', icon: 'recplay', ins: ['Rec 1', 'Rec 2', 'Rec 3', 'Rec 4'], outs: ['Player 1', 'Player 2', 'Player 3', 'Player 4'] },
    { id: 'call', name: 'Call', icon: 'phone', ins: ['Retour 1', 'Retour 2', 'Retour 3', 'Retour 4'], outs: ['Call 1', 'Call 2', 'Call 3', 'Call 4'], fault: true },
    { id: 'multiview', name: 'Multiview', icon: 'layout-grid', ins: Array.from({ length: 16 }, (_, i) => `Entrée ${i + 1}`), outs: ['Mosaïque 1', 'Mosaïque 2'] },
  ];
  const r: Routes = {
    'd:t0': 's:cam2',
    'i:graphics/0': 's:cam1',
    'i:graphics/1': 'o:livecut/0',
    'd:io0': 'o:graphics/0',
    'd:io1': 'o:graphics/0',
    'd:t1': 'o:livecut/1',
    'd:t2': 'o:livecut/0',
    'd:io3': 'o:livecut/0',
    'd:aux12': 's:bars',
    'd:dkb1': 'o:air/0',
    'd:dkb2': 'o:air/1',
    'd:dkb3': 'o:multiview/0',
    'd:dkb4': 's:dka2',
    'd:nd0': 'o:graphics/1',
    'd:nd2': 'o:multiview/1',
    'i:air/0': 's:cam1',
    'i:air/1': 's:cam2',
    'i:air/2': 's:dka1',
    'i:air/3': 's:ndi4',
  };
  for (let i = 1; i <= 8; i++) r[`i:livecut/${i - 1}`] = `s:cam${i}`;
  for (let i = 1; i <= 12; i++) r[`i:multiview/${i - 1}`] = `s:cam${i}`;
  for (let i = 0; i < 4; i++) r[`i:multiview/${12 + i}`] = `s:ndi${i}`;
  for (let i = 1; i <= 4; i++) r[`d:aux${i}`] = `s:cam${i + 2}`;
  for (let i = 0; i < 3; i++) r[`d:ret${i + 1}`] = `o:call/${i}`;
  for (let i = 0; i < 4; i++) r[`i:call/${i}`] = 'o:livecut/0';
  return { ins, outs, plugs, routes: r, pins: ['s:cam16', 's:ip1'], closed: ['S:ndi', 'P:multiview', 'I:multiview'], gclosed: ['c:S:ndi', 'r:I:multiview'] };
}

// ---------- Les ports ----------
/** Un port : `emits` (il envoie : entrée du serveur, sortie d'un plugin), sa colonne (0, 1, 2), son groupe. */
interface Port { id: string; emits: boolean; col: 0 | 1 | 2; name: string; full: string; group: string; node: string; plugin?: string; kind?: Kind }
type Ix = Map<string, Port>;

function indexOf(w: World): Ix {
  const ix: Ix = new Map();
  for (const s of w.ins) ix.set(`s:${s.id}`, { id: `s:${s.id}`, emits: true, col: 0, name: s.label, full: s.label, group: `S:${s.kind}`, node: `s:${s.id}`, kind: s.kind });
  for (const d of w.outs) ix.set(`d:${d.id}`, { id: `d:${d.id}`, emits: false, col: 2, name: d.label, full: d.label, group: `D:${d.kind}`, node: `d:${d.id}`, kind: d.kind });
  for (const p of w.plugs) {
    p.ins.forEach((n, i) => ix.set(`i:${p.id}/${i}`, { id: `i:${p.id}/${i}`, emits: false, col: 1, name: n, full: `${p.name} · ${n}`, group: `P:${p.id}`, node: `p:${p.id}`, plugin: p.id }));
    p.outs.forEach((n, i) => ix.set(`o:${p.id}/${i}`, { id: `o:${p.id}/${i}`, emits: true, col: 1, name: n, full: `${p.name} · ${n}`, group: `P:${p.id}`, node: `p:${p.id}`, plugin: p.id }));
  }
  return ix;
}

const fits = (ix: Ix, a: string, b: string) => {
  const A = ix.get(a);
  const B = ix.get(b);
  return !!A && !!B && A.emits !== B.emits && !(A.plugin && A.plugin === B.plugin);
};

type St = 'on' | 'idle' | 'warm' | 'fault' | 'off' | 'black';
const DOT: Record<St, string> = { on: 'st-dot ok', idle: 'st-dot mq-idle', warm: 'st-dot mq-warm', fault: 'st-dot bad', off: 'st-dot', black: 'st-dot' };
const TIP: Record<St, string> = { on: 'Active', idle: 'En veille', warm: 'Démarre', fault: 'En défaut', off: 'Arrêtée', black: 'Noir' };
const Dot = ({ st }: { st: St }) => <span className={DOT[st]} data-tip={TIP[st]} />;

const cls = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');

// ---------- L'état de la page ----------
type Filter = 'all' | 'linked' | 'idle' | 'fault';
interface Undo { id: number; icon: ReactNode; text: string; run: () => void }
interface Menu { port: string; rect: DOMRect; full: boolean }

function useModel(w0: World) {
  const w = w0;
  const ix = useMemo(() => indexOf(w), [w]);
  const [routes, setRoutes] = useState<Routes>(w.routes);
  const [pins, setPins] = useState<Set<string>>(() => new Set(w.pins));
  const [warm, setWarm] = useState<Set<string>>(new Set());
  const [undo, setUndo] = useState<Undo | null>(null);
  const seq = useRef(0);
  const used = useMemo(() => {
    const m = new Map<string, string[]>();
    for (const [to, from] of Object.entries(routes)) if (from) m.set(from, [...(m.get(from) ?? []), to]);
    return m;
  }, [routes]);
  const usersOf = (p: string) => used.get(p) ?? [];
  const inSt = (s: In): St => (warm.has(`s:${s.id}`) ? 'warm' : s.fault ? 'fault' : s.always || pins.has(`s:${s.id}`) || used.has(`s:${s.id}`) ? 'on' : 'idle');
  const plugById = useMemo(() => new Map(w.plugs.map((p) => [p.id, p])), [w]);
  const inById = useMemo(() => new Map(w.ins.map((s) => [s.id, s])), [w]);
  const portSt = (p: string): St => (p.startsWith('s:') ? inSt(inById.get(p.slice(2))!) : plugById.get(ix.get(p)?.plugin ?? '')?.fault ? 'fault' : 'on');
  const outSt = (d: Out): St => {
    if (d.fault) return 'fault';
    const f = routes[`d:${d.id}`];
    if (f) return portSt(f) === 'warm' ? 'warm' : 'on';
    return pins.has(`d:${d.id}`) || d.kind === 'sdi' ? 'black' : 'off';
  };
  const linked = (p: string) => !!routes[p] || used.has(p);
  const full = (p: string) => (p ? (ix.get(p)?.full ?? p) : '—');

  const done = (icon: ReactNode, text: string, run: () => void) => setUndo({ id: ++seq.current, icon, text, run });
  useEffect(() => {
    if (!undo) return;
    const id = setTimeout(() => setUndo(null), 5000);
    return () => clearTimeout(id);
  }, [undo]);

  /** Change des liens tout de suite (le routage est en direct), Annuler pendant 5 s. */
  const apply = (changes: Routes, icon: ReactNode, text: string) => {
    const prev = Object.fromEntries(Object.keys(changes).map((k) => [k, routes[k] ?? '']));
    // Une source en veille qu'on relie démarre : son lien en pointillé un court instant.
    const starting = Object.values(changes).filter((f) => f.startsWith('s:') && portSt(f) === 'idle');
    setRoutes((r) => ({ ...r, ...changes }));
    if (starting.length) {
      setWarm((s) => new Set([...s, ...starting]));
      setTimeout(() => setWarm((s) => new Set([...s].filter((x) => !starting.includes(x)))), 1600);
    }
    done(icon, text, () => setRoutes((r) => ({ ...r, ...prev })));
  };
  /** Relie `to` à `from` ; une sortie déjà alimentée : demandé d'abord. */
  const link = async (to: string, from: string) => {
    const was = routes[to];
    if (was === from) return;
    if (was) {
      const ok = await confirmDialog({ title: `${full(to)} reçoit déjà ${full(was)}`, message: `Remplacer par ${full(from)} ?`, confirm: 'Remplacer', cancel: 'Annuler' });
      if (!ok) return;
    }
    apply({ [to]: from }, <ArrowRight size={13} />, `${full(from)} → ${full(to)}`);
  };
  const connect = (a: string, b: string) => {
    const A = ix.get(a)!;
    void (A.emits ? link(b, a) : link(a, b));
  };
  const cut = (to: string) => routes[to] && apply({ [to]: '' }, <Unlink size={13} />, `${full(routes[to])} → ${full(to)}`);
  const cutAll = (ports: string[]) => {
    const ch: Routes = {};
    for (const p of ports) {
      if (routes[p]) ch[p] = '';
      for (const u of usersOf(p)) ch[u] = '';
    }
    if (Object.keys(ch).length) apply(ch, <Unlink size={13} />, ports.length === 1 ? full(ports[0]) : (ix.get(ports[0])?.full.split(' · ')[0] ?? ''));
  };
  const pin = (node: string) => {
    const on = pins.has(node);
    const set = (v: boolean) => setPins((s) => (v ? new Set([...s, node]) : new Set([...s].filter((x) => x !== node))));
    set(!on);
    done(on ? <PinOff size={13} /> : <Pin size={13} />, full(node), () => set(on));
  };
  return { w, ix, routes, pins, warm, undo, setUndo, usersOf, inSt, outSt, portSt, linked, full, link, connect, cut, cutAll, pin };
}
type Model = ReturnType<typeof useModel>;

/** La chaîne d'un nœud (amont et aval, un plugin est un nœud) : ses nœuds, ses liens. */
function chainOf(m: Model, focus: string | null) {
  if (!focus) return null;
  const node = (p: string) => m.ix.get(p)?.node ?? p;
  const edges = Object.entries(m.routes).filter(([, f]) => f).map(([to, from]) => ({ to, a: node(from), b: node(to) }));
  const walk = (dir: 1 | -1) => {
    const seen = new Set([focus]);
    const todo = [focus];
    while (todo.length) {
      const n = todo.pop()!;
      for (const e of edges) {
        const [x, y] = dir === 1 ? [e.a, e.b] : [e.b, e.a];
        if (x === n && !seen.has(y)) (seen.add(y), todo.push(y));
      }
    }
    return seen;
  };
  const down = walk(1);
  const up = walk(-1);
  const links = new Set(edges.filter((e) => (down.has(e.a) && down.has(e.b)) || (up.has(e.a) && up.has(e.b))).map((e) => e.to));
  const nodes = new Set([...down, ...up]);
  const ports = new Set<string>();
  for (const to of links) (ports.add(to), ports.add(m.routes[to]));
  return { nodes, links, ports };
}

// ---------- Ce que montre la page (filtres, recherche, focus, port armé) ----------
/** A : deux colonnes (un plugin est déplié : ses sorties dans Sources, ses entrées dans Destinations) ; B : trois colonnes. */
type Variant = 'a' | 'b';

interface View {
  m: Model;
  variant: Variant;
  q: string;
  type: 'all' | Kind;
  state: Filter;
  focus: string | null;
  setFocus: (n: string | null) => void;
  chain: ReturnType<typeof chainOf>;
  armed: string | null;
  closed: Set<string>;
  toggle: (g: string) => void;
  hov: string | null;
  setHov: (p: string | null) => void;
  phone: boolean;
  peek: Record<string, 'wait' | 'on'>;
  doPeek: (id: string) => void;
  onPort: (id: string, el: HTMLElement) => void;
  onPortDown: (id: string, e: React.PointerEvent) => void;
  reg: (id: string) => (el: HTMLElement | null) => void;
}

const matches = (q: string, ...texts: string[]) => texts.some((x) => x.toLowerCase().includes(q));

function showIn(v: View, s: In) {
  if (v.type !== 'all' && s.kind !== v.type) return false;
  const st = v.m.inSt(s);
  return v.state === 'all' || (v.state === 'linked' ? v.m.linked(`s:${s.id}`) : v.state === 'idle' ? st === 'idle' : st === 'fault');
}
function showOut(v: View, d: Out) {
  if (v.type !== 'all' && d.kind !== v.type) return false;
  const st = v.m.outSt(d);
  return v.state === 'all' || (v.state === 'linked' ? !!v.m.routes[`d:${d.id}`] : v.state === 'idle' ? st === 'off' || st === 'black' : st === 'fault');
}
function showPort(v: View, p: Plug, port: string) {
  if (v.type !== 'all') return false;
  return v.state === 'all' || (v.state === 'linked' ? v.m.linked(port) : v.state === 'idle' ? !v.m.linked(port) : !!p.fault);
}
/** Le groupe d'un port (A : les deux moitiés d'un plugin se replient séparément). */
const groupOf = (v: View, p: string) => {
  const P = v.m.ix.get(p)!;
  return P.plugin && v.variant === 'a' ? `${P.emits ? 'O' : 'I'}:${P.plugin}` : P.group;
};
/** Estompé : hors recherche, hors focus, ou incompatible avec le port armé. */
function dimmed(v: View, port: string | null, node: string, ...texts: string[]) {
  const q = v.q.trim().toLowerCase();
  if (q && !matches(q, ...texts)) return true;
  if (v.chain && !(v.chain.nodes.has(node) && (!port || port.startsWith('s:') || port.startsWith('d:') || v.chain.ports.has(port) || v.focus === node))) return true;
  if (v.armed && port && v.armed !== port && !fits(v.m.ix, v.armed, port)) return true;
  return false;
}
const hit = (v: View, ...texts: string[]) => !!v.q.trim() && matches(v.q.trim().toLowerCase(), ...texts);

// ---------- Les morceaux d'une colonne ----------
function PortBtn({ v, id }: { v: View; id: string }) {
  const on = v.m.linked(id);
  const ok = !!v.armed && v.armed !== id && fits(v.m.ix, v.armed, id);
  return (
    <button
      type="button"
      ref={v.reg(id)}
      data-port={id}
      aria-label="Relier"
      className={cls('mq-port', on && 'on', v.armed === id && 'arm', ok && 'ok')}
      onPointerDown={(e) => v.onPortDown(id, e)}
      onClick={(e) => v.onPort(id, e.currentTarget)}
    />
  );
}

/** La vignette : l'image d'une source active ; en veille, un aperçu à la demande. */
function Thumb({ v, pic, id, live }: { v: View; pic?: string; id?: string; live: boolean }) {
  const p = id ? v.peek[id] : undefined;
  if (live || p === 'on') return <div className="core-input-pic" style={{ background: pic }} />;
  if (p === 'wait')
    return (
      <div className="core-input-pic">
        <LoaderCircle className="mq-spin" />
      </div>
    );
  return <div className="core-input-pic" data-tip={id ? 'Aperçu' : undefined} onClick={() => id && v.doPeek(id)} />;
}

function More({ onClick }: { onClick: (e: React.MouseEvent) => void }) {
  return (
    <button type="button" className="st-icon-btn ghost mq-more" aria-label="Plus" onClick={onClick}>
      <Ellipsis size={14} />
    </button>
  );
}

/** Ce qui alimente une destination, en clair : « ← CAM 1 ». */
function From({ v, port }: { v: View; port: string }) {
  const f = v.m.routes[port];
  if (!f) return null;
  return (
    <span className="mq-to">
      <ArrowLeft size={11} />
      <span>{v.m.full(f)}</span>
    </span>
  );
}
/** Où va une source : le nombre de destinations (téléphone : leurs noms). */
function Count({ v, port }: { v: View; port: string }) {
  const list = v.m.usersOf(port);
  if (!list.length) return null;
  if (v.phone)
    return (
      <span className="mq-to">
        <ArrowRight size={11} />
        <span>{list.map((x) => v.m.full(x)).join(', ')}</span>
      </span>
    );
  return (
    <span className="mq-n" data-tip={list.map((x) => v.m.full(x)).join(', ')}>
      <ArrowRight size={11} />
      {list.length}
    </span>
  );
}

function nodeMenu(v: View, e: React.MouseEvent, node: string, ports: string[]) {
  const items: MenuEntry[] = [];
  if (!node.startsWith('p:')) {
    const on = v.m.pins.has(node);
    items.push({ label: on ? 'Ne plus garder actif' : 'Garder actif', icon: on ? <PinOff size={14} /> : <Pin size={14} />, onClick: () => v.m.pin(node) });
  }
  if (ports.some((p) => v.m.linked(p))) items.push({ label: 'Couper', icon: <Unlink size={14} />, onClick: () => v.m.cutAll(ports) });
  if (items.length) openContextMenu(e, items);
}

/** Un groupe repliable ; replié, ses liens arrivent sur son en-tête. `plug` : le groupe d'un plugin (A). */
function Group({ v, gkey, label, n, side, plug, children }: { v: View; gkey: string; label: string; n: number; side: 'src' | 'dst'; plug?: Plug; children: ReactNode }) {
  const closed = v.closed.has(gkey);
  const node = plug ? `p:${plug.id}` : '';
  const agg = closed && !v.phone && <span className="mq-port agg" ref={v.reg(`g:${gkey}`)} />;
  const lit = plug && (v.focus === node || v.hov === plug.id);
  return (
    <>
      <div
        className={cls('mq-group', plug && 'plug', lit && 'lit', plug && dimmed(v, null, node, plug.name, ...plug.ins, ...plug.outs) && 'mq-dim')}
        onMouseEnter={plug ? () => v.setHov(plug.id) : undefined}
        onMouseLeave={plug ? () => v.setHov(null) : undefined}
      >
        {side === 'dst' && agg}
        <button type="button" className="mq-chev" onClick={() => v.toggle(gkey)} aria-expanded={!closed}>
          {closed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
        </button>
        {plug ? (
          <>
            <PluginIcon icon={plug.icon} size={16} />
            <button type="button" className={cls('mq-gname', v.focus === node && 'on')} onClick={() => v.setFocus(v.focus === node ? null : node)}>
              {plug.name}
            </button>
          </>
        ) : (
          <button type="button" className="mq-glabel" onClick={() => v.toggle(gkey)}>
            {label}
          </button>
        )}
        <span className="st-count">{n}</span>
        <span className="st-spacer" />
        {plug && side === 'src' && <Dot st={plug.fault ? 'fault' : 'on'} />}
        {plug && <More onClick={(e) => nodeMenu(v, e, node, [...plug.ins.map((_, i) => `i:${plug.id}/${i}`), ...plug.outs.map((_, i) => `o:${plug.id}/${i}`)])} />}
        {side === 'src' && agg}
      </div>
      {!closed && children}
    </>
  );
}

/** Une source : une entrée du serveur, ou (A) une sortie d'un plugin. */
function SrcRow({ v, port }: { v: View; port: string }) {
  const P = v.m.ix.get(port)!;
  const s = port.startsWith('s:') ? v.m.w.ins.find((x) => `s:${x.id}` === port) : undefined;
  const st = v.m.portSt(port);
  const texts = P.plugin ? [P.full] : [P.name];
  return (
    <div className={cls('mq-row', dimmed(v, port, P.node, ...texts) && 'mq-dim', hit(v, ...texts) && 'mq-hit')}>
      <Thumb v={v} pic={s ? s.pic : scene(hash(port))} id={s?.id} live={st === 'on'} />
      <div className="mq-txt">
        {s ? (
          <button type="button" className={cls('mq-name', v.focus === port && 'on')} data-tip={s.detail} onClick={() => v.setFocus(v.focus === port ? null : port)}>
            {P.name}
          </button>
        ) : (
          <span className="mq-name plain">{P.name}</span>
        )}
        {v.phone && <Count v={v} port={port} />}
      </div>
      {v.m.pins.has(port) && <Pin size={12} className="mq-pin" />}
      {!v.phone && <Count v={v} port={port} />}
      {s && <Dot st={st} />}
      {s && <More onClick={(e) => nodeMenu(v, e, port, [port])} />}
      <PortBtn v={v} id={port} />
    </div>
  );
}

/** Une destination : une sortie du serveur, ou (A) une entrée d'un plugin. */
function DstRow({ v, port }: { v: View; port: string }) {
  const P = v.m.ix.get(port)!;
  const d = port.startsWith('d:') ? v.m.w.outs.find((x) => `d:${x.id}` === port) : undefined;
  const f = v.m.routes[port];
  const st = d ? v.m.outSt(d) : f ? 'on' : 'off';
  const pic = f ? (f.startsWith('s:') ? v.m.w.ins.find((s) => `s:${s.id}` === f)?.pic : scene(hash(f))) : undefined;
  const texts = P.plugin ? [P.full] : [P.name];
  return (
    <div className={cls('mq-row', dimmed(v, port, P.node, ...texts) && 'mq-dim', hit(v, ...texts) && 'mq-hit')}>
      <PortBtn v={v} id={port} />
      {d && <Thumb v={v} pic={pic} live={!!f && v.m.portSt(f) === 'on'} />}
      <div className={cls('mq-txt', !v.phone && 'inline')}>
        {d ? (
          <button type="button" className={cls('mq-name', v.focus === port && 'on')} data-tip={d.detail} onClick={() => v.setFocus(v.focus === port ? null : port)}>
            {P.name}
          </button>
        ) : (
          <span className="mq-name plain">{P.name}</span>
        )}
        <From v={v} port={port} />
      </div>
      {v.m.pins.has(port) && <Pin size={12} className="mq-pin" />}
      {st === 'black' && <span className="mq-st">Noir</span>}
      {d && <Dot st={st} />}
      {d && <More onClick={(e) => nodeMenu(v, e, port, [port])} />}
    </div>
  );
}

/** Sources : les entrées du serveur par type ; en A, puis les sorties de chaque plugin. */
function SrcList({ v }: { v: View }) {
  return (
    <>
      {KINDS.map((k) => {
        const rows = v.m.w.ins.filter((s) => s.kind === k && showIn(v, s));
        if (!rows.length) return null;
        return (
          <Group key={k} v={v} gkey={`S:${k}`} label={KIND_LABEL[k]} n={rows.length} side="src">
            {rows.map((s) => (
              <SrcRow key={s.id} v={v} port={`s:${s.id}`} />
            ))}
          </Group>
        );
      })}
      {v.variant === 'a' &&
        v.m.w.plugs.map((p) => {
          const rows = p.outs.map((_, i) => `o:${p.id}/${i}`).filter((x) => showPort(v, p, x));
          if (!rows.length) return null;
          return (
            <Group key={p.id} v={v} gkey={`O:${p.id}`} label={p.name} n={rows.length} side="src" plug={p}>
              {rows.map((x) => (
                <SrcRow key={x} v={v} port={x} />
              ))}
            </Group>
          );
        })}
    </>
  );
}

/** Destinations : les sorties du serveur par type ; en A, puis les entrées de chaque plugin. */
function DstList({ v }: { v: View }) {
  return (
    <>
      {OUT_KINDS.map((k) => {
        const rows = v.m.w.outs.filter((d) => d.kind === k && showOut(v, d));
        if (!rows.length) return null;
        return (
          <Group key={k} v={v} gkey={`D:${k}`} label={KIND_LABEL[k]} n={rows.length} side="dst">
            {rows.map((d) => (
              <DstRow key={d.id} v={v} port={`d:${d.id}`} />
            ))}
          </Group>
        );
      })}
      {v.variant === 'a' &&
        v.m.w.plugs.map((p) => {
          const rows = p.ins.map((_, i) => `i:${p.id}/${i}`).filter((x) => showPort(v, p, x));
          if (!rows.length) return null;
          return (
            <Group key={p.id} v={v} gkey={`I:${p.id}`} label={p.name} n={rows.length} side="dst" plug={p}>
              {rows.map((x) => (
                <DstRow key={x} v={v} port={x} />
              ))}
            </Group>
          );
        })}
    </>
  );
}

/** B : un plugin est une carte, ses entrées sur son bord gauche, ses sorties sur son bord droit. */
function PlugCards({ v }: { v: View }) {
  return (
    <>
      {v.m.w.plugs.map((p) => {
        const node = `p:${p.id}`;
        const ins = p.ins.map((_, i) => `i:${p.id}/${i}`).filter((x) => showPort(v, p, x));
        const outs = p.outs.map((_, i) => `o:${p.id}/${i}`).filter((x) => showPort(v, p, x));
        if (!ins.length && !outs.length) return null;
        const closed = v.closed.has(`P:${p.id}`);
        const all = [...p.ins.map((_, i) => `i:${p.id}/${i}`), ...p.outs.map((_, i) => `o:${p.id}/${i}`)];
        return (
          <div key={p.id} className="mq-pcard">
            <div className={cls('mq-plug-h', dimmed(v, null, node, p.name, ...p.ins, ...p.outs) && 'mq-dim', hit(v, p.name) && 'mq-hit')} ref={closed && !v.phone ? v.reg(`h:${p.id}`) : undefined}>
              <button type="button" className="mq-chev" onClick={() => v.toggle(`P:${p.id}`)} aria-expanded={!closed}>
                {closed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
              </button>
              <PluginIcon icon={p.icon} size={16} />
              <div className="mq-txt">
                <button type="button" className={cls('mq-name', v.focus === node && 'on')} onClick={() => v.setFocus(v.focus === node ? null : node)}>
                  {p.name}
                </button>
              </div>
              <Dot st={p.fault ? 'fault' : 'on'} />
              <More onClick={(e) => nodeMenu(v, e, node, all)} />
            </div>
            {!closed && (
              <div className="mq-plug-b">
                <div>
                  {ins.map((port) => {
                    const P = v.m.ix.get(port)!;
                    return (
                      <div key={port} className={cls('mq-row pi', dimmed(v, port, node, p.name, P.name) && 'mq-dim', hit(v, P.name) && 'mq-hit')}>
                        <PortBtn v={v} id={port} />
                        <div className="mq-txt">
                          <span className="mq-pname">{P.name}</span>
                          <From v={v} port={port} />
                        </div>
                      </div>
                    );
                  })}
                </div>
                <div>
                  {outs.map((port) => {
                    const P = v.m.ix.get(port)!;
                    return (
                      <div key={port} className={cls('mq-row po', dimmed(v, port, node, p.name, P.name) && 'mq-dim', hit(v, P.name) && 'mq-hit')}>
                        <div className="mq-txt">
                          <span className="mq-pname">{P.name}</span>
                          {v.phone && <Count v={v} port={port} />}
                        </div>
                        {!v.phone && <Count v={v} port={port} />}
                        <PortBtn v={v} id={port} />
                      </div>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}

// ---------- Les liens ----------
interface Geo {
  w: number;
  h: number;
  links: { to: string; segs: { d: string; behind?: boolean }[]; hit: string; c: string; ends: [number, number][] }[];
  cnt: { col: number; dir: 'up' | 'down'; n: number; first: string }[];
  temp?: string;
}
const NO_GEO: Geo = { w: 0, h: 0, links: [], cnt: [] };
const curve = (x1: number, y1: number, x2: number, y2: number) => {
  const c = Math.max(24, (x2 - x1) * 0.5);
  return `M${x1},${y1} C${x1 + c},${y1} ${x2 - c},${y2} ${x2},${y2}`;
};

function Board({ v, band, setBand, drag }: { v: View; band: boolean; setBand: (b: boolean) => void; drag: { id: string; x: number; y: number } | null }) {
  const board = useRef<HTMLDivElement>(null);
  const lists = [useRef<HTMLDivElement>(null), useRef<HTMLDivElement>(null), useRef<HTMLDivElement>(null)];
  const mid = useRef<HTMLElement>(null);
  const [geo, setGeo] = useState<Geo>(NO_GEO);
  const anchors = useRef(new Map<string, HTMLElement>());
  const key = useRef('');
  const frame = useRef(0);
  const { m } = v;
  const a = v.variant === 'a';

  const vis = (p: string) => {
    if (p.startsWith('s:')) return showIn(v, m.w.ins.find((x) => `s:${x.id}` === p)!);
    if (p.startsWith('d:')) return showOut(v, m.w.outs.find((x) => `d:${x.id}` === p)!);
    return showPort(v, m.w.plugs.find((x) => x.id === m.ix.get(p)!.plugin)!, p);
  };
  const links = Object.entries(m.routes).filter(([to, f]) => f && vis(to) && vis(f));
  /** La colonne d'un port : en A, une source à gauche, une destination à droite. */
  const colOf = (p: string) => (a ? (m.ix.get(p)!.emits ? 0 : 2) : m.ix.get(p)!.col);
  const anchorOf = (p: string): [string, 'L' | 'R' | 'C'] => {
    const P = m.ix.get(p)!;
    if (!a && P.col === 1) {
      if (band) return [`b:${P.plugin}`, P.emits ? 'R' : 'L'];
      if (v.closed.has(P.group)) return [`h:${P.plugin}`, P.emits ? 'R' : 'L'];
      return [p, 'C'];
    }
    const g = groupOf(v, p);
    if (v.closed.has(g)) return [`g:${g}`, 'C'];
    return [p, 'C'];
  };

  const draw = () => {
    const B = board.current;
    if (!B) return;
    const b = B.getBoundingClientRect();
    const lr = lists.map((l) => l.current?.getBoundingClientRect());
    const els = anchors.current;
    const pt = (p: string) => {
      const [an, edge] = anchorOf(p);
      const el = els.get(an);
      const col = colOf(p);
      const L = lr[col];
      if (!el || !L) return null;
      const r = el.getBoundingClientRect();
      let y = r.top + r.height / 2;
      let cut = 0;
      if (y < L.top + 2) (y = L.top, (cut = -1));
      else if (y > L.bottom - 2) (y = L.bottom, (cut = 1));
      const x = edge === 'L' ? r.left : edge === 'R' ? r.right : r.left + r.width / 2;
      return { x: x - b.left, y: y - b.top, col, cut, a: an };
    };
    const cnt = new Map<string, { col: number; dir: 'up' | 'down'; n: number; first: string }>();
    const count = (P: { col: number; cut: number; a: string }) => {
      const dir = P.cut < 0 ? 'up' : 'down';
      const k = `${P.col}${dir}`;
      const c = cnt.get(k) ?? { col: P.col, dir, n: 0, first: P.a };
      c.n++;
      cnt.set(k, c);
    };
    const M = mid.current?.getBoundingClientRect();
    const xl = M ? M.left - b.left : 0;
    const xr = M ? M.right - b.left : 0;
    const out: Geo['links'] = [];
    for (const [to, from] of links) {
      const A = pt(from);
      const Z = pt(to);
      if (!A || !Z || (A.cut && Z.cut)) continue;
      if (A.cut) count(A);
      if (Z.cut) count(Z);
      const ends: [number, number][] = [];
      if (A.cut) ends.push([A.x, A.y]);
      if (Z.cut) ends.push([Z.x, Z.y]);
      let segs: { d: string; behind?: boolean }[];
      let full: string;
      if (!a && M && A.col === 0 && Z.col === 2) {
        // B, lien direct : droit, à la hauteur de la source, derrière la colonne du milieu.
        const c = curve(xr, A.y, Z.x, Z.y);
        segs = [{ d: `M${A.x},${A.y} L${xl},${A.y}` }, { d: `M${xl},${A.y} L${xr},${A.y}`, behind: true }, { d: c }];
        full = `M${A.x},${A.y} L${xr},${A.y} ${c.replace(/^M[^C]*/, '')}`;
      } else if (!a && M && A.col === 1 && Z.col === 1) {
        // B, d'un plugin à un autre : sort à droite, revient derrière la colonne jusqu'à l'entrée.
        const loop = `M${A.x},${A.y} C${xr + 34},${A.y} ${xr + 34},${Z.y} ${xr},${Z.y}`;
        segs = [{ d: loop }, { d: `M${xr},${Z.y} L${Z.x},${Z.y}`, behind: true }];
        full = `${loop} L${Z.x},${Z.y}`;
      } else {
        full = curve(A.x, A.y, Z.x, Z.y);
        segs = [{ d: full }];
      }
      const hi = v.chain ? v.chain.links.has(to) : v.armed ? to === v.armed || from === v.armed : false;
      const dim = (v.chain && !v.chain.links.has(to)) || (v.armed && !hi);
      out.push({ to, segs, hit: full, ends, c: cls(m.warm.has(from) && 'warm', hi && 'hi', dim && 'dim') });
    }
    // Le premier lien caché de chaque bord : le plus proche (pour y aller).
    for (const c of cnt.values()) {
      const L = lr[c.col]!;
      let best = Infinity;
      for (const [to, from] of links)
        for (const p of [to, from]) {
          if (colOf(p) !== c.col) continue;
          const an = anchorOf(p)[0];
          const el = els.get(an);
          if (!el) continue;
          const y = el.getBoundingClientRect().top;
          const dist = c.dir === 'up' ? L.top - y : y - L.bottom;
          if (dist > 0 && dist < best) (best = dist, (c.first = an));
        }
    }
    let temp: string | undefined;
    if (drag) {
      const A = pt(drag.id);
      if (A) {
        const x = drag.x - b.left;
        const y = drag.y - b.top;
        temp = m.ix.get(drag.id)!.emits ? curve(A.x, A.y, x, y) : curve(x, y, A.x, A.y);
      }
    }
    const g: Geo = { w: b.width, h: b.height, links: out, cnt: [...cnt.values()], temp };
    const k = JSON.stringify(g);
    if (k !== key.current) {
      key.current = k;
      setGeo(g);
    }
  };
  const drawRef = useRef(draw);
  drawRef.current = draw;
  const schedule = useRef(() => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => drawRef.current());
  }).current;
  v.reg = useReg(anchors, schedule);
  useLayoutEffect(() => {
    draw();
  });
  useEffect(() => {
    const ro = new ResizeObserver(schedule);
    if (board.current) ro.observe(board.current);
    const ls = lists.map((l) => l.current).filter(Boolean) as HTMLElement[];
    ls.forEach((l) => l.addEventListener('scroll', schedule, { passive: true }));
    addEventListener('resize', schedule);
    return () => {
      ro.disconnect();
      ls.forEach((l) => l.removeEventListener('scroll', schedule));
      removeEventListener('resize', schedule);
    };
  }, [band, v.variant]);

  const goTo = (col: number, an: string) => {
    const el = anchors.current.get(an);
    const L = lists[col].current;
    if (!el || !L) return;
    const r = el.getBoundingClientRect();
    const lr = L.getBoundingClientRect();
    L.scrollBy({ top: r.top - lr.top - lr.height / 2, behavior: 'smooth' });
  };
  const linkMenu = (e: React.MouseEvent, to: string) =>
    openContextMenu(e, [{ note: `${m.full(m.routes[to])} → ${m.full(to)}` }, { label: 'Couper', icon: <Unlink size={14} />, onClick: () => m.cut(to) }]);
  const counters = (col: number) =>
    geo.cnt
      .filter((c) => c.col === col)
      .map((c) => (
        <button key={c.dir} type="button" className={`mq-cnt ${c.dir}`} onClick={() => goTo(col, c.first)}>
          {c.dir === 'up' ? <ArrowUp size={12} /> : <ArrowDown size={12} />}
          {c.n}
        </button>
      ));

  const nSrc = m.w.ins.filter((s) => showIn(v, s)).length + (a ? m.w.plugs.reduce((n, p) => n + p.outs.filter((_, i) => showPort(v, p, `o:${p.id}/${i}`)).length, 0) : 0);
  const nDst = m.w.outs.filter((d) => showOut(v, d)).length + (a ? m.w.plugs.reduce((n, p) => n + p.ins.filter((_, i) => showPort(v, p, `i:${p.id}/${i}`)).length, 0) : 0);
  const nPlugs = m.w.plugs.filter((p) => [...p.ins.map((_, i) => `i:${p.id}/${i}`), ...p.outs.map((_, i) => `o:${p.id}/${i}`)].some(vis)).length;
  const col = (i: 0 | 2, title: string, n: number, body: ReactNode) => (
    <section className={cls('st-card mq-col', i === 0 ? 'mq-src' : 'mq-dst')} style={{ gridColumn: a ? i + 1 : i * 2 + 1 }}>
      <header>
        <h2>{title}</h2>
        <span className="st-count">{n}</span>
      </header>
      <div className="mq-wrap">
        <div ref={lists[i]} className="mq-list">
          {body}
        </div>
        {counters(i)}
      </div>
    </section>
  );
  return (
    <div ref={board} className={cls('mq-board mq-fill', a ? 'a' : 'b', band && 'band')}>
      {col(0, 'Sources', nSrc, <SrcList v={v} />)}
      {!a &&
        (band ? (
          <section ref={mid} className="st-card mq-col mq-plg band" style={{ gridColumn: 3 }}>
            <header>
              <button type="button" className="mq-chev" data-tip="Plugins" aria-label="Plugins" onClick={() => setBand(false)}>
                <ChevronsLeftRight size={15} />
              </button>
            </header>
            <div className="mq-wrap">
              <div ref={lists[1]} className="mq-list">
                {m.w.plugs.map((p) => (
                  <button key={p.id} type="button" ref={v.reg(`b:${p.id}`)} className={cls('mq-bandico', dimmed(v, null, `p:${p.id}`, p.name) && 'mq-dim')} data-tip={p.name} onClick={() => setBand(false)}>
                    <PluginIcon icon={p.icon} size={22} />
                  </button>
                ))}
              </div>
              {counters(1)}
            </div>
          </section>
        ) : (
          <section ref={mid} className="st-card mq-col mq-plg" style={{ gridColumn: 3 }}>
            <header>
              <h2>Plugins</h2>
              <span className="st-count">{nPlugs}</span>
              <span className="st-spacer" />
              <button type="button" className="mq-chev" data-tip="Replier" aria-label="Replier" onClick={() => setBand(true)}>
                <ChevronsRightLeft size={15} />
              </button>
            </header>
            <div className="mq-wrap">
              <div ref={lists[1]} className="mq-list">
                <PlugCards v={v} />
              </div>
              {counters(1)}
            </div>
          </section>
        ))}
      {col(2, 'Destinations', nDst, <DstList v={v} />)}
      <svg className="mq-links" viewBox={`0 0 ${geo.w || 1} ${geo.h || 1}`} preserveAspectRatio="none">
        {geo.links.map((l) => (
          <g key={l.to} className={cls('mq-lk', l.c)}>
            {l.segs.map((s, i) => (
              <path key={i} className={cls('vis', s.behind && 'behind')} d={s.d} />
            ))}
            <path className="hit" d={l.hit} onClick={(e) => linkMenu(e, l.to)} />
            {l.ends.map(([x, y], i) => (
              <circle key={i} className="mq-end" cx={x} cy={y} r={2.5} />
            ))}
          </g>
        ))}
        {geo.temp && <path className="mq-temp" d={geo.temp} />}
      </svg>
    </div>
  );
}

/** Les éléments repérés (ports, groupes repliés) : une fonction stable par nom. */
function useReg(map: React.MutableRefObject<Map<string, HTMLElement>>, changed: () => void) {
  const fns = useRef(new Map<string, (el: HTMLElement | null) => void>());
  return (id: string) => {
    let f = fns.current.get(id);
    if (!f) {
      f = (el) => {
        if (el) map.current.set(id, el);
        else map.current.delete(id);
        changed();
      };
      fns.current.set(id, f);
    }
    return f;
  };
}

// ---------- Le menu d'un port (celui de la source, pré-filtré) ----------
interface Opt { key: string; label: string; group: string; icon?: ReactNode; st?: St; note?: string; on?: boolean }

function PortMenu({ m, menu, onClose }: { m: Model; menu: Menu; onClose: () => void }) {
  const [q, setQ] = useState('');
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const P = m.ix.get(menu.port)!;
  const opts: Opt[] = [];
  if (!P.emits) {
    // Une destination : sa source.
    opts.push({ key: '', label: '—', group: '', on: !m.routes[menu.port] });
    for (const k of KINDS)
      for (const s of m.w.ins.filter((x) => x.kind === k)) {
        const id = `s:${s.id}`;
        const n = m.usersOf(id).filter((u) => u !== menu.port).length;
        opts.push({ key: id, label: s.label, group: KIND_LABEL[k], icon: <SourceLogo s={s} size={16} />, st: m.inSt(s), note: n ? String(n) : undefined, on: m.routes[menu.port] === id });
      }
    for (const p of m.w.plugs) {
      if (p.id === P.plugin) continue;
      p.outs.forEach((n, i) => {
        const id = `o:${p.id}/${i}`;
        const u = m.usersOf(id).filter((x) => x !== menu.port).length;
        opts.push({ key: id, label: `${p.name} · ${n}`, group: p.name, icon: <PluginIcon icon={p.icon} size={14} />, st: m.portSt(id), note: u ? String(u) : undefined, on: m.routes[menu.port] === id });
      });
    }
  } else {
    // Une source : les destinations (leur source actuelle en note).
    for (const k of OUT_KINDS) {
      const Icon = KIND_ICON[k];
      for (const d of m.w.outs.filter((x) => x.kind === k)) {
        const id = `d:${d.id}`;
        const f = m.routes[id];
        opts.push({ key: id, label: d.label, group: KIND_LABEL[k], icon: <Icon size={14} />, note: f && f !== menu.port ? m.full(f) : undefined, on: f === menu.port });
      }
    }
    for (const p of m.w.plugs) {
      if (p.id === P.plugin) continue;
      p.ins.forEach((n, i) => {
        const id = `i:${p.id}/${i}`;
        const f = m.routes[id];
        opts.push({ key: id, label: `${p.name} · ${n}`, group: p.name, icon: <PluginIcon icon={p.icon} size={14} />, note: f && f !== menu.port ? m.full(f) : undefined, on: f === menu.port });
      });
    }
  }
  const words = q.trim().toLowerCase();
  const shown = opts.filter((o) => !words || `${o.label} ${o.group} ${o.note ?? ''}`.toLowerCase().includes(words));
  const pick = (o: Opt) => {
    onClose();
    if (!P.emits) {
      if (!o.key) m.cut(menu.port);
      else if (!o.on) void m.link(menu.port, o.key);
    } else if (o.on) m.cut(o.key);
    else void m.link(o.key, menu.port);
  };
  // Au-dessus de sa propre colonne : les cibles restent visibles.
  useLayoutEffect(() => {
    if (menu.full || !ref.current) return;
    const w = ref.current.offsetWidth;
    const h = ref.current.offsetHeight;
    const r = menu.rect;
    const left = P.emits ? r.left - w - 12 : r.right + 12;
    setPos({ left: Math.max(8, Math.min(left, innerWidth - 8 - w)), top: Math.max(8, Math.min(r.top - 40, innerHeight - 8 - h)) });
  }, [menu]);
  let last = '';
  return createPortal(
    <div ref={ref} className={cls('st-dd-list core-so-list mq-menu', menu.full && 'full')} role="listbox" style={menu.full ? undefined : { left: pos?.left ?? -9999, top: pos?.top ?? 0 }}>
      <label className="core-so-q">
        <Search size={14} />
        <input
          autoFocus={!menu.full}
          placeholder={P.emits ? 'Destination' : t('Source')}
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && shown[0]) pick(shown[0]);
          }}
        />
        <button type="button" className="st-icon-btn ghost mq-x" aria-label="Fermer" onClick={onClose}>
          <X size={16} />
        </button>
      </label>
      <div className="core-so-opts">
        {shown.length ? (
          shown.map((o) => {
            const head = o.group !== last;
            last = o.group;
            return [
              head && o.group && (
                <div key={`g-${o.group}`} className="st-dd-group">
                  {o.group}
                </div>
              ),
              <div key={o.key || '-'} role="option" aria-selected={!!o.on} className={cls('st-dd-opt', o.on && 'on')} onClick={() => pick(o)}>
                <span className="st-dd-check">{o.on && <Check size={13} />}</span>
                {o.icon && <span className="st-dd-icon">{o.icon}</span>}
                <span className="st-dd-text">{o.label}</span>
                {o.st && <span className={DOT[o.st]} />}
                {o.note && <span className="st-dd-note">{o.note}</span>}
              </div>,
            ];
          })
        ) : (
          <div className="core-so-none">—</div>
        )}
      </div>
    </div>,
    document.body,
  );
}

// ---------- La grille X-Y : Sources en colonnes, Destinations en lignes ----------
function GridView({ v, gclosed, gtoggle }: { v: View; gclosed: Set<string>; gtoggle: (k: string) => void }) {
  const { m } = v;
  const [hc, setHc] = useState(-1);
  type G = { key: string; label: string; plug?: Plug; ports: string[] };
  const colGroups: G[] = [
    ...KINDS.map((k) => ({ key: `S:${k}`, label: KIND_LABEL[k], ports: m.w.ins.filter((s) => s.kind === k && showIn(v, s)).map((s) => `s:${s.id}`) })),
    ...m.w.plugs.map((p) => ({ key: `O:${p.id}`, label: p.name, plug: p, ports: p.outs.map((_, i) => `o:${p.id}/${i}`).filter((x) => showPort(v, p, x)) })),
  ].filter((g) => g.ports.length);
  const rowGroups: G[] = [
    ...OUT_KINDS.map((k) => ({ key: `D:${k}`, label: KIND_LABEL[k], ports: m.w.outs.filter((d) => d.kind === k && showOut(v, d)).map((d) => `d:${d.id}`) })),
    ...m.w.plugs.map((p) => ({ key: `I:${p.id}`, label: p.name, plug: p, ports: p.ins.map((_, i) => `i:${p.id}/${i}`).filter((x) => showPort(v, p, x)) })),
  ].filter((g) => g.ports.length);
  type C = { port?: string; group: G; first: boolean };
  const cols: C[] = colGroups.flatMap((g): C[] => (gclosed.has(`c:${g.key}`) ? [{ group: g, first: true }] : g.ports.map((p, i) => ({ port: p, group: g, first: i === 0 }))));
  const q = v.q.trim().toLowerCase();
  const stOf = (p: string): St => (p.startsWith('d:') ? m.outSt(m.w.outs.find((d) => `d:${d.id}` === p)!) : m.routes[p] ? 'on' : 'off');
  const gLabel = (g: G) => (
    <>
      {g.plug && <PluginIcon icon={g.plug.icon} size={14} />}
      {g.label}
    </>
  );
  const click = (e: React.MouseEvent) => {
    const td = (e.target as HTMLElement).closest('td');
    if (!td || td.classList.contains('x') || !td.dataset.r) return;
    const r = td.dataset.r;
    const col = cols[Number(td.dataset.c)];
    if (!col) return;
    if (!col.port) return gtoggle(`c:${col.group.key}`);
    if (m.routes[r] === col.port) m.cut(r);
    else void m.link(r, col.port);
  };
  // Le corps ne se refait pas au survol (la colonne surlignée passe par une feuille de style).
  const body = useMemo(
    () =>
      rowGroups.map((g) => {
        const closed = gclosed.has(`r:${g.key}`);
        return [
          <tr key={g.key} className="g">
            <th>
              <button type="button" onClick={() => gtoggle(`r:${g.key}`)}>
                {closed ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
                {gLabel(g)}
                <span className="st-count">{g.ports.length}</span>
              </button>
            </th>
            <td colSpan={cols.length} />
          </tr>,
          ...(closed
            ? []
            : g.ports.map((r) => {
                const R = m.ix.get(r)!;
                const f = m.routes[r];
                return (
                  <tr key={r} className={cls(q && !matches(q, R.full) && 'mq-dim')}>
                    <th data-tip={R.full}>
                      <span>{R.name}</span>
                      <Dot st={stOf(r)} />
                    </th>
                    {cols.map((c, i) => {
                      const x = !!c.port && !!R.plugin && m.ix.get(c.port)!.plugin === R.plugin;
                      const on = c.port ? f === c.port : !!f && c.group.ports.includes(f);
                      const tip = x ? undefined : c.port ? `${m.full(c.port)} → ${R.full}` : on ? `${m.full(f)} → ${R.full}` : c.group.label;
                      return (
                        <td key={i} data-r={r} data-c={i} className={cls(c.first && 'first', x && 'x')} data-tip={tip}>
                          {on && <i className={cls(!c.port && 'agg', m.warm.has(f) && 'warm')} />}
                        </td>
                      );
                    })}
                  </tr>
                );
              })),
        ];
      }),
    [m.routes, m.warm, gclosed, v.q, v.type, v.state, m.pins],
  );
  return (
    <div className="st-card mq-gridwrap mq-fill" onMouseLeave={() => setHc(-1)}>
      {hc >= 0 && <style>{`.mq-grid td[data-c="${hc}"], .mq-grid th[data-c="${hc}"] { background-color: var(--panel-2); }`}</style>}
      <table className="mq-grid" onClick={click} onMouseOver={(e) => setHc(Number((e.target as HTMLElement).closest('td')?.dataset.c ?? -1))}>
        <thead>
          <tr>
            <th className="corner" rowSpan={3}>
              <span className="mq-ax-s">
                Sources <ArrowRight size={12} />
              </span>
              <span className="mq-ax-d">
                Destinations <ArrowDown size={12} />
              </span>
            </th>
            <th className="axis" colSpan={cols.length}>
              <span>Sources</span>
            </th>
          </tr>
          <tr>
            {colGroups.map((g) => {
              const closed = gclosed.has(`c:${g.key}`);
              return (
                <th key={g.key} className="g" colSpan={closed ? 1 : g.ports.length} data-tip={g.label}>
                  {/* Le titre tient dans la largeur de ses colonnes (24 px chacune) : il ne les élargit pas. */}
                  <div className="gw" style={{ width: (closed ? 1 : g.ports.length) * 24 - 5 }}>
                    {closed || g.ports.length < 3 ? (
                      // Étroit : le logo du plugin, ou le nom seul.
                      <button type="button" onClick={() => gtoggle(`c:${g.key}`)}>
                        {g.plug ? <PluginIcon icon={g.plug.icon} size={14} /> : <span className="gl">{closed ? g.label.slice(0, 1) : g.label}</span>}
                      </button>
                    ) : (
                      <button type="button" onClick={() => gtoggle(`c:${g.key}`)}>
                        <ChevronDown size={12} />
                        {g.plug && <PluginIcon icon={g.plug.icon} size={14} />}
                        <span className="gl">{g.label}</span>
                        <span className="st-count">{g.ports.length}</span>
                      </button>
                    )}
                  </div>
                </th>
              );
            })}
          </tr>
          <tr>
            {cols.map((c, i) => (
              <th key={c.port ?? c.group.key} data-c={i} className={cls('v', c.first && 'first', q && c.port && !matches(q, m.full(c.port)) && 'mq-dim')} data-tip={c.port ? m.full(c.port) : undefined}>
                <span>{c.port ? m.full(c.port) : c.group.label}</span>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>{body}</tbody>
      </table>
    </div>
  );
}

// ---------- Téléphone : une colonne à la fois ----------
function PhoneView({ v }: { v: View }) {
  const [col, setCol] = useState(0);
  const m = v.m;
  const a = v.variant === 'a';
  const nPlugOut = m.w.plugs.reduce((n, p) => n + p.outs.length, 0);
  const nPlugIn = m.w.plugs.reduce((n, p) => n + p.ins.length, 0);
  const tabs = a
    ? [
        { t: 'Sources', n: m.w.ins.filter((s) => showIn(v, s)).length + nPlugOut, body: <SrcList v={v} /> },
        { t: 'Destinations', n: m.w.outs.filter((d) => showOut(v, d)).length + nPlugIn, body: <DstList v={v} /> },
      ]
    : [
        { t: 'Sources', n: m.w.ins.filter((s) => showIn(v, s)).length, body: <SrcList v={v} /> },
        { t: 'Plugins', n: m.w.plugs.length, body: <PlugCards v={v} /> },
        { t: 'Destinations', n: m.w.outs.filter((d) => showOut(v, d)).length, body: <DstList v={v} /> },
      ];
  const cur = tabs[Math.min(col, tabs.length - 1)];
  return (
    <>
      <div className="mq-phone mq-fill">
        <section className={cls('st-card mq-col', cur.t === 'Sources' ? 'mq-src' : cur.t === 'Plugins' ? 'mq-plg' : 'mq-dst')}>
          <div className="mq-wrap">
            <div className="mq-list">{cur.body}</div>
          </div>
        </section>
      </div>
      <nav className="core-bottom-tabs">
        {tabs.map((x, i) => (
          <button key={x.t} type="button" className={cur === x ? 'on' : undefined} aria-pressed={cur === x} onClick={() => setCol(i)}>
            {x.t}
            <small>{x.n}</small>
          </button>
        ))}
      </nav>
    </>
  );
}

// ---------- La page ----------
function useNarrow(px: number) {
  const q = `(max-width: ${px}px)`;
  const [on, setOn] = useState(() => matchMedia(q).matches);
  useEffect(() => {
    const mq = matchMedia(q);
    const f = () => setOn(mq.matches);
    mq.addEventListener('change', f);
    return () => mq.removeEventListener('change', f);
  }, [q]);
  return on;
}

function RoutingPage({ m, variant, grid, setGrid, initBand }: { m: Model; variant: Variant; grid: boolean; setGrid: (g: boolean) => void; initBand: boolean }) {
  const phone = useNarrow(600);
  const [q, setQ] = useState('');
  const [type, setType] = useState<'all' | Kind>('all');
  const [state, setState] = useState<Filter>('all');
  const [focus, setFocus] = useState<string | null>(null);
  const [armed, setArmed] = useState<string | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [closed, setClosed] = useState<Set<string>>(() => new Set(m.w.closed));
  const [gclosed, setGclosed] = useState<Set<string>>(() => new Set(m.w.gclosed));
  const [band, setBand] = useState(initBand);
  const [peek, setPeek] = useState<Record<string, 'wait' | 'on'>>({});
  const [drag, setDrag] = useState<{ id: string; x: number; y: number } | null>(null);
  const [hov, setHov] = useState<string | null>(null);
  const dragged = useRef(0);
  const chain = useMemo(() => chainOf(m, focus), [m.routes, focus]);

  const disarm = () => {
    setArmed(null);
    setMenu(null);
  };
  const toggle = (g: string) => setClosed((s) => (s.has(g) ? new Set([...s].filter((x) => x !== g)) : new Set([...s, g])));
  const gtoggle = (g: string) => setGclosed((s) => (s.has(g) ? new Set([...s].filter((x) => x !== g)) : new Set([...s, g])));

  // Hors d'un port et du menu : on désarme. Échap aussi (et le focus s'en va).
  useEffect(() => {
    const away = (e: PointerEvent) => {
      const el = e.target as HTMLElement;
      if (el.closest('.mq-menu, [data-port], .st-ctx-menu, .st-modal, .st-dialog')) return;
      if (armed) disarm();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (armed) disarm();
      else setFocus(null);
    };
    document.addEventListener('pointerdown', away, true);
    addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      removeEventListener('keydown', key);
    };
  }, [armed]);

  // La recherche : les groupes qui ont un résultat s'ouvrent, chaque colonne va au premier.
  useEffect(() => {
    const w = q.trim().toLowerCase();
    if (!w) return;
    const open = new Set<string>();
    for (const s of m.w.ins) if (matches(w, s.label)) open.add(`S:${s.kind}`);
    for (const d of m.w.outs) if (matches(w, d.label)) open.add(`D:${d.kind}`);
    for (const p of m.w.plugs) {
      if (matches(w, p.name, ...p.ins, ...p.outs)) open.add(`P:${p.id}`);
      if (matches(w, p.name, ...p.ins)) open.add(`I:${p.id}`);
      if (matches(w, p.name, ...p.outs)) open.add(`O:${p.id}`);
    }
    setClosed((s) => new Set([...s].filter((x) => !open.has(x))));
    requestAnimationFrame(() =>
      document.querySelectorAll<HTMLElement>('.mq-list').forEach((l) => {
        const h = l.querySelector<HTMLElement>('.mq-hit');
        if (!h) return;
        const r = h.getBoundingClientRect();
        const lr = l.getBoundingClientRect();
        if (r.top < lr.top || r.bottom > lr.bottom) l.scrollBy({ top: r.top - lr.top - 40 });
      }),
    );
  }, [q]);
  const firstHit = () => {
    const w = q.trim().toLowerCase();
    if (!w) return null;
    const s = m.w.ins.find((x) => matches(w, x.label));
    if (s) return `s:${s.id}`;
    const p = m.w.plugs.find((x) => matches(w, x.name, ...x.ins, ...x.outs));
    if (p) return `p:${p.id}`;
    const d = m.w.outs.find((x) => matches(w, x.label));
    return d ? `d:${d.id}` : null;
  };

  const v: View = {
    m,
    variant,
    hov,
    setHov,
    q,
    type,
    state,
    focus,
    setFocus,
    chain,
    armed,
    closed,
    toggle,
    phone,
    peek,
    doPeek: (id) => {
      setPeek((p) => ({ ...p, [id]: 'wait' }));
      setTimeout(() => setPeek((p) => ({ ...p, [id]: 'on' })), 900);
      setTimeout(() => setPeek((p) => Object.fromEntries(Object.entries(p).filter(([k]) => k !== id))), 20000);
    },
    onPort: (id, el) => {
      if (Date.now() - dragged.current < 300) return;
      if (phone) {
        setArmed(id);
        setMenu({ port: id, rect: el.getBoundingClientRect(), full: true });
        return;
      }
      if (armed && armed !== id && fits(m.ix, armed, id)) {
        disarm();
        m.connect(armed, id);
        return;
      }
      if (armed === id) return disarm();
      setArmed(id);
      setMenu({ port: id, rect: el.getBoundingClientRect(), full: false });
    },
    onPortDown: (id, e) => {
      if (phone || e.pointerType !== 'mouse' || e.button !== 0) return;
      const x0 = e.clientX;
      const y0 = e.clientY;
      let on = false;
      const move = (ev: PointerEvent) => {
        if (!on && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 5) return;
        if (!on) {
          on = true;
          setMenu(null);
          setArmed(id);
        }
        setDrag({ id, x: ev.clientX, y: ev.clientY });
      };
      const up = (ev: PointerEvent) => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        if (!on) return;
        dragged.current = Date.now();
        setDrag(null);
        setArmed(null);
        const t = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest<HTMLElement>('[data-port]')?.dataset.port;
        if (t && fits(m.ix, id, t)) m.connect(id, t);
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    },
    reg: () => () => undefined,
  };

  const focusName = focus ? (focus.startsWith('p:') ? m.w.plugs.find((p) => `p:${p.id}` === focus)?.name : m.full(focus)) : null;
  return (
    <>
      <PageHero
        icon={<ArrowLeftRight size={26} />}
        title="Routage"
        actions={
          <>
            {!phone && (
              <Segmented
                value={grid ? 'grid' : 'links'}
                options={[
                  { value: 'links', label: (<><Workflow size={14} /> Liens</>) },
                  { value: 'grid', label: (<><Grid3x3 size={14} /> Grille</>) },
                ]}
                onChange={(x) => setGrid(x === 'grid')}
              />
            )}
            <button type="button" className="st-btn primary">
              <Plus size={14} /> <span className="mq-wide">{t('New flow')}</span>
            </button>
          </>
        }
      />
      <div className="mq-bar">
        <label className="st-search">
          <Search size={14} />
          <input
            value={q}
            placeholder={t('Search')}
            aria-label={t('Search')}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') setFocus(firstHit());
              if (e.key === 'Escape') setQ('');
            }}
          />
          {q && (
            <button type="button" className="st-icon-btn ghost" style={{ width: 20, height: 20 }} aria-label="Effacer" onClick={() => setQ('')}>
              <X size={12} />
            </button>
          )}
        </label>
        <Dropdown value={type} options={[{ value: 'all', label: 'Tous types' }, ...KINDS.map((k) => ({ value: k, label: KIND_LABEL[k] }))]} onChange={(x) => setType(x as 'all' | Kind)} />
        <Dropdown
          value={state}
          options={[
            { value: 'all', label: 'Tous états' },
            { value: 'linked', label: 'Reliés' },
            { value: 'idle', label: 'En veille' },
            { value: 'fault', label: 'En défaut' },
          ]}
          onChange={(x) => setState(x as Filter)}
        />
        {focusName && !grid && (
          <button type="button" className="st-btn small mq-focus" onClick={() => setFocus(null)}>
            {focusName} <X size={12} />
          </button>
        )}
      </div>
      {phone ? <PhoneView v={v} /> : grid ? <GridView v={v} gclosed={gclosed} gtoggle={gtoggle} /> : <Board v={v} band={band} setBand={setBand} drag={drag} />}
      {menu && <PortMenu m={m} menu={menu} onClose={disarm} />}
    </>
  );
}

// ---------- Le menu des réglages ----------
function Nav({ plugs }: { plugs: Plug[] }) {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title="Exploitation" />
        <NavItem icon={ArrowLeftRight} label="Routage" on onClick={go} />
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
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {plugs.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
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
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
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

function UndoBar({ m }: { m: Model }) {
  const u = m.undo;
  if (!u) return null;
  return (
    <div key={u.id} className="mq-undo" role="status">
      <span>
        {u.icon}
        {u.text}
      </span>
      <button
        type="button"
        className="st-btn small"
        onClick={() => {
          u.run();
          m.setUndo(null);
        }}
      >
        <Undo2 size={13} /> Annuler
      </button>
    </div>
  );
}

// ---------- L'appli ----------
const HASH = new Set(location.hash.slice(1).split(','));
const VARIANTS = [
  { value: 'a', label: 'A · 2 colonnes' },
  { value: 'b', label: 'B · 3 colonnes' },
];
const DATASETS = [
  { value: '20', label: '20 flux' },
  { value: '150', label: '150 flux' },
];

function Main({ ds, setDs }: { ds: string; setDs: (d: string) => void }) {
  const world = useMemo(() => (ds === '150' ? big() : small()), [ds]);
  const m = useModel(world);
  const [grid, setGrid] = useState(HASH.has('grille'));
  const [variant, setVariant] = useState<Variant>(HASH.has('b') ? 'b' : 'a');
  const [dark, setDark] = useState(true);
  useEffect(() => {
    history.replaceState(null, '', `#${[ds === '150' && '150', variant === 'b' && 'b', grid && 'grille'].filter(Boolean).join(',')}`);
  }, [ds, grid, variant]);
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette">
              <FlaskConical size={13} />
              <Dropdown value={variant} options={VARIANTS} onChange={(x) => setVariant(x as Variant)} />
              <Dropdown value={ds} options={DATASETS} onChange={setDs} />
            </span>
            <span className="mq-wide">
              <ServerClock name="strata-01" tz="Europe/Paris" />
            </span>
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
            <button type="button" className="st-help mq-wide" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav plugs={world.plugs} />}>
          <RoutingPage key={variant} m={m} variant={variant} grid={grid} setGrid={setGrid} initBand={HASH.has('bande')} />
        </SidePage>
      </div>
      <UndoBar m={m} />
      <ContextMenuHost />
      <DialogHost />
    </div>
  );
}

function App() {
  const [ds, setDs] = useState(HASH.has('150') ? '150' : '20');
  return <Main key={ds} ds={ds} setDs={setDs} />;
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
