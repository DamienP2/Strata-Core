// Le matériel du serveur : ce que voit la machine (relu à la demande) et les réglages changés,
// partagés par les pages Cartes SDI, NDI, ST 2110, Réseau et Horloge. Les changements attendent
// l'enregistrement de toutes les pages (changes/store.ts, le réglage `hardware`).
import { create } from 'zustand';
import { toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { inOrder } from '../../order';
import type { Convention } from './multicast';
import { applyEdits, pruneEdits, recordEdits, same, touches, type Edit, type Path } from '../../edits';
import type { FieldChange } from '@strata/ui';
import { markOf, setEdits, usePendingStore } from '../../changes/store';

export type Port = 'in' | 'out' | 'both';
export type Fn = 'unused' | 'input' | 'output';

export type TcRate = '25' | '29.97' | '30' | '24' | '23.98';

export interface DetectedCard {
  id: string;
  modelName: string;
  legacyModel: string;
  connectors: number;
  /** L'appareil Desktop Video de chaque connecteur. */
  devices: number[];
  ports: Port[];
  hasReference: boolean;
  referenceLocked?: boolean | null;
  referenceKind?: 'blackBurst' | 'triLevel' | null;
  referenceFormat?: string | null;
  interface?: string | null;
  profile?: string | null;
  profiles: string[];
  internalKeyer: boolean;
  externalKeyer: boolean;
  /** Chaque connecteur qui est la sortie d'une paire en full duplex (jamais une entrée). */
  paired: boolean[];
  fullDuplex: boolean;
  /** Un signal sur l'entrée de chaque connecteur, lu sur l'état de la carte (même sans capture) ;
   * null : le pilote ne le dit pas. */
  signals?: (boolean | null)[];
  /** Son format (« 1080i50 »). */
  signalFormats?: (string | null)[];
}

export interface Model {
  name: string;
  legacy: string;
  jack: 'din' | 'bnc';
  connectors: number;
  order: number[];
  reference: boolean | null;
  ports: Port[];
}

export interface Card {
  id: string;
  name: string;
  modelName: string;
  /** `plugin` : le plugin à qui la sortie est réservée ; `off` : sortie coupée (noir). */
  connectors: { name: string; function: Fn; source?: string; plugin?: string; off?: boolean; autoSince?: number | null }[];
  genlock: boolean;
  genlockOffset: number;
}

export interface Nic {
  name: string;
  ipv4: string[];
  mac?: string | null;
  mtu?: number | null;
  speed?: number | null;
  up?: boolean | null;
  kind?: string | null;
  model?: string | null;
  /** La carte PCI (`0000:3b:00`) : les ports d'une même carte la partagent. */
  pci?: string | null;
  port?: number | null;
  onboard: boolean;
  connector?: 'sfp' | 'rj45' | null;
  /** Son horloge matérielle PTP (`ptp0`). */
  phc?: string | null;
  /** Passé en DPDK : le noyau ne le voit plus (pas de lien connu) ; son adresse est celle de MTL. */
  dpdk?: boolean;
  /** Une fonction virtuelle (SR-IOV) : pas de PTP sur ce port. */
  vf?: boolean;
}

/** Un port média tel que MTL le prend : son adresse, ou ce qui manque. */
export interface MediaPort {
  iface: string;
  address: string | null;
  error: string | null;
}

export interface Flow {
  id: string;
  name: string;
  direction: 'input' | 'output';
  essence: 'video' | 'audio' | 'data';
  red: string;
  blue?: string | null;
  /** Le port média (1 ou 2), avec deux ports indépendants. */
  port?: number;
  /** La vidéo (« 1080i50 ») ; vide : le format maison. */
  format?: string;
  payloadType?: number;
  /** Son (ST 2110-30) : canaux, bits par échantillon, durée d'un paquet (µs). */
  channels?: number;
  bits?: number;
  ptimeUs?: number;
  /** Reçu ou envoyé par le Core ; coupé : réglé seulement (aussi par NMOS). */
  enabled?: boolean;
  /** Le flux ST 2110 dont l'essence fait partie (vide : un flux à elle seule). */
  group?: string;
  /** Le nom de l'essence dans son flux (« programme », « ordres »). */
  label?: string;
  /** Reçu : la seule source acceptée (multicast SSM), rouge et bleue. */
  source?: string | null;
  sourceBlue?: string | null;
  /** Envoyé (vidéo) : cadencement ST 2110-21, N (défaut), NL ou W. */
  pacing?: '' | 'N' | 'NL' | 'W';
  /** Vidéo : vide, non compressée (ST 2110-20) ; « jpegxs » : JPEG XS (ST 2110-22). */
  codec?: '' | 'jpegxs';
  /** JPEG XS : bits par pixel (0 : 4). */
  bpp?: number;
  /** Envoyé : un contrôleur NMOS peut aussi en choisir les adresses. */
  nmosAddresses?: boolean;
  /** Reçu : qui l'a connecté en dernier (« nmos » ou un compte), et quand (ms). Tenu par le Core. */
  setBy?: string;
  /** Reçu : coupé par son interrupteur. */
  off?: boolean;
  setAt?: number;
  /** Reçu : le nom de l'émetteur branché (la ligne `s=` de son SDP). */
  sender?: string;
  /** Envoyé : la source envoyée (avec `plugin` : ce qu'il y envoie). */
  feed?: string;
  /** Envoyé : le plugin à qui le flux est réservé (le même pour toutes ses essences). */
  plugin?: string;
  /** Envoyé : l'ANC du flux coupée (un flux envoyé a toujours ses 4 essences). */
  unused?: boolean;
  /** Envoyé : son n° dans la convention multicast (F), le même sur ses essences. */
  num?: number;
}

export type Role = 'management' | 'ndi' | 'media1' | 'media2' | 'ptp';

/** Une destination NDI : un flux du serveur (ou celui qu'une appli écrit) envoyé en NDI. */
export interface NdiOutput {
  id: string;
  name: string;
  enabled: boolean;
  /** La source envoyée ; avec `plugin`, ce qu'il y envoie (il la lance et l'arrête). */
  source: string;
  /** Groupes NDI, séparés par des virgules ; vide : le groupe public. */
  groups: string;
  /** Le plugin à qui elle est réservée. */
  plugin?: string;
}

export interface HwConfig {
  cards: Card[];
  network: Record<Role, string> & {
    mediaMode: 'redundant' | 'separate';
    /** Comment le Core tient les flux ST 2110 (MTL). */
    mediaIo?: 'off' | 'kernel' | 'afXdp' | 'dpdk';
    media1Address?: string;
    media2Address?: string;
  };
  ndi: { discovery: string; machine: string };
  /** Les destinations NDI : des flux du serveur envoyés en NDI. */
  ndiOutputs?: NdiOutput[];
  /** Les entrées NDI choisies, par leur nom NDI (« MACHINE (nom) »). */
  ndiInputs?: { id: string }[];
  flows: Flow[];
  ptp: PtpSettings;
  clock: ClockSettings;
  /** NMOS : IS-04 en pair-à-pair (mDNS) et IS-05. */
  nmos?: NmosSettings;
  /** SAP : nos flux de son envoyés annoncés (Dante, AES67). */
  sap?: { announce: boolean };
  /** La convention multicast (changée seulement par `/api/hardware/convention`). */
  convention?: Convention;
}

export interface NmosSettings {
  enabled: boolean;
  port: number;
  /** L'interface où le Core s'annonce ; vide : celle de gestion. */
  interface: string;
  /** Les contrôleurs autorisés (adresses, réseaux) ; vide : tous. */
  allowed?: string[];
  /** Les pages web autorisées à brancher (contrôleur dans un navigateur). */
  origins?: string[];
}

/** L'état de NMOS (`GET /api/hardware/nmos`). */
export interface NmosStatus {
  running: boolean;
  url?: string | null;
  interface?: string | null;
  nodeId?: string | null;
  error?: string | null;
  /** Par flux : l'émetteur (ou le récepteur) que NMOS y a branché. */
  links: Record<string, { peer?: string | null }>;
}


export interface ClockSettings {
  source: 'ptp' | 'ntp';
  ntpServers: string[];
  house: { rate: TcRate; offset: 'local' | 'utc' | 'fixed'; fixedMinutes: number; dropFrame: boolean; dailyJam: string };
}

/** Pourquoi des cartes ne se montrent pas : bus PCI, module du pilote, firmware. */
export interface Diagnosis {
  pci: number;
  nodes: number;
  loaded: boolean;
  firmware: { index: number; device: string; model: string; version: string; status: string }[];
}

/** Le rôle PTP donné à l'hôte (ptp_kvm, dans une VM). */
export const PTP_KVM = 'kvm';

export interface Snapshot {
  config: HwConfig;
  /** La révision de hardware.json lue : renvoyée en enregistrant (409 si un autre a écrit). */
  revision?: string;
  decklink: { built: boolean; driver: boolean; driverPath?: string | null; version?: string | null; fake: boolean; cards: DetectedCard[]; diagnosis?: Diagnosis };
  models: Model[];
  nics: Nic[];
  /** L'horloge de l'hôte (ptp_kvm, dans une VM) : `/dev/ptp_kvm`. */
  ptpKvm?: string | null;
  /** Les ports média (leur adresse, ou ce qui manque) et pourquoi MTL ne tourne pas. */
  /** `safe` : le mode sûr de MTL noté (DPDK) ; `safeOpen` : MTL ouvert dans ce mode. */
  media?: { ports: MediaPort[]; problem?: string | null; active: boolean; safe?: { reason: string; since: number } | null; safeOpen?: boolean };
  ndi: { path?: string; version?: string | null; error?: string };
}

/** Les réglages de PTP (ptp4l, esclave seulement). Intervalles en log2 de secondes. */
export interface PtpSettings {
  domain: number;
  taiOffset: number;
  transport: 'udpv4' | 'l2';
  delay: 'e2e' | 'p2p';
  logAnnounce: number;
  logSync: number;
  logDelayReq: number;
  announceTimeout: number;
  timestamping: 'auto' | 'hardware' | 'software';
  /** 0 : PTP 2.0 (IEEE 1588-2008) ; 1 : PTP 2.1 (IEEE 1588-2019). */
  minorVersion: number;
}

/** Une étape de la mise en place de l'heure (chrony, ptp4l). */
export interface ApplyStep {
  what: 'chrony' | 'ptp4l' | 'unit' | 'phc2sys' | 'restartChrony' | 'startPtp4l' | 'stopPtp4l';
  ok: boolean;
  message?: string | null;
}

interface HwState {
  /** Ce que dit le serveur (la dernière lecture). */
  snap: Snapshot | null;
  /** Les changements faits ici (champs seulement) ; le reste suit le serveur. */
  edits: Edit[];
  /** Le serveur avec les changements en attente : ce que montrent les pages. */
  draft: HwConfig | null;
  /** Les interrupteurs en cours d'envoi (`flow:<groupe>`, `ndi:<id>`, `sap`, `nmos`). */
  switching: Record<string, boolean>;
}

export const useHw = create<HwState>(() => ({ snap: null, edits: [], draft: null, switching: {} }));

const pendingHw = () => usePendingStore.getState().list.find((c) => c.kind === 'hardware' && c.key === '')?.edits ?? [];

/** Pose la lecture du serveur et les changements ; la copie affichée en suit, l'attente aussi. */
function put(snap: Snapshot, edits: Edit[]) {
  const kept = pruneEdits(snap.config, edits);
  useHw.setState({ snap, edits: kept, draft: kept.length ? applyEdits(snap.config, kept) : structuredClone(snap.config) });
  if (!same(pendingHw(), kept)) setEdits('hardware', '', kept);
}

// Les changements en attente changés ailleurs (récapitulatif, Annuler, un autre onglet) : suivis.
usePendingStore.subscribe(() => {
  const { snap, edits } = useHw.getState();
  const now = pendingHw();
  if (snap && !same(edits, now)) put(snap, now);
});

/** Une lecture dépassée par une autre, ou par un interrupteur, ne compte plus. */
const turn = inOrder();

/** Relit le matériel ; les changements en attente restent par-dessus. */
export async function loadHw(): Promise<Snapshot | null> {
  const mine = turn();
  try {
    const snap = await api<Snapshot>('GET', '/api/hardware');
    if (!mine()) return useHw.getState().snap;
    put(snap, pendingHw());
    return snap;
  } catch (e) {
    toast(friendly(e), 'error');
    return null;
  }
}

/** La révision `hardware` déjà lue : une autre fait relire (une seule fois, quelle que soit la page). */
let followed = '';
export function followHw(rev: string) {
  const before = followed;
  followed = rev;
  if (before && before !== rev && !/^[0,]*$/.test(before) && useHw.getState().snap) void loadHw();
}

/**
 * Un interrupteur (un état, pas un formulaire) : montré aussitôt, envoyé seul, sans attendre
 * l'enregistrement ; refusé, il revient à l'état d'avant et l'erreur est dite. `local` fait le même
 * changement sur la copie affichée.
 */
export async function switchHw(kind: 'flow' | 'ndi' | 'sdi' | 'nmos', id: string, on: boolean, local: (c: HwConfig) => void) {
  const key = id ? `${kind}:${id}` : kind;
  const { snap, edits, switching } = useHw.getState();
  if (!snap || switching[key]) return;
  const optimistic = structuredClone(snap.config);
  local(optimistic);
  const mark = (v: boolean) => useHw.setState((st) => ({ switching: { ...st.switching, [key]: v } }));
  turn()();
  put({ ...snap, config: optimistic }, edits);
  mark(true);
  try {
    await api('PUT', '/api/hardware/switch', { kind, id, on });
  } catch (e) {
    const now = useHw.getState();
    if (now.snap) put({ ...now.snap, config: snap.config }, now.edits);
    toast(friendly(e), 'error');
  } finally {
    mark(false);
  }
  await loadHw();
}

export const useSwitching = (key: string) => useHw((s) => !!s.switching[key]);

/** Change les réglages (en attente). */
export function editHw(fn: (d: HwConfig) => void) {
  const { draft, snap, edits } = useHw.getState();
  if (!draft || !snap) return;
  const next = structuredClone(draft);
  fn(next);
  put(snap, recordEdits(snap.config, edits, draft, next));
}

/** Un objet d'une liste du matériel (`flows`, `ndiOutputs`) a un changement en attente. */
export const changedIn = (edits: Edit[], list: string, id: string) => edits.some((e) => e.path[0] === list && typeof e.path[1] === 'object' && e.path[1].id === id);
/** Les propriétés d'un champ du matériel (`changed` d'un `Field`) : changé, sa valeur d'avant, ↺. */
export function useHwMark(): (path: Path, fmt?: (v: unknown) => string) => FieldChange | undefined {
  const snap = useHw((x) => x.snap);
  const edits = useHw((x) => x.edits);
  return (path, fmt) => markOf('hardware', '', snap?.config, edits, path, fmt).changed;
}
/** Un connecteur SDI (`card`, n° `n`) a des changements en attente. */
export const useConnDirty = (card: string, n: number) => useHw((x) => touches(x.edits, ['cards', { id: card }, 'connectors', n - 1]));
/** Créé ici, pas encore enregistré. */
export const freshIn = (edits: Edit[], list: string, id: string) => edits.some((e) => e.path.length === 2 && e.path[0] === list && typeof e.path[1] === 'object' && e.path[1].id === id && e.base === undefined && e.value !== undefined);

/** Ce qu'un connecteur fait par défaut : ce que seul il sait faire, sinon rien. */
export const defaultFn = (p: Port | undefined): Fn => (p === 'in' ? 'input' : p === 'out' ? 'output' : 'unused');

/** Les réglages d'une carte détectée (ceux par défaut si elle n'en a pas encore). */
export function cardOf(draft: HwConfig, d: DetectedCard): Card {
  const c = draft.cards.find((x) => x.id === d.id);
  const connectors = Array.from({ length: d.connectors }, (_, i) => c?.connectors[i] ?? { name: '', function: defaultFn(d.ports[i]) });
  return { id: d.id, name: c?.name ?? '', modelName: d.modelName, genlock: c?.genlock ?? false, genlockOffset: c?.genlockOffset ?? 0, connectors };
}

/** Change les réglages d'une carte détectée (créés au premier changement). */
export function editCard(d: DetectedCard, fn: (c: Card) => void) {
  editHw((draft) => {
    const c = cardOf(draft, d);
    fn(c);
    const i = draft.cards.findIndex((x) => x.id === d.id);
    if (i >= 0) draft.cards[i] = c;
    else draft.cards.push(c);
  });
}

/** L'évaluation des ports média (`GET /api/hardware/ports`), en Mb/s. */
export interface Both {
  rx: number;
  tx: number;
}

export interface PortLoad {
  n: number;
  iface: string;
  speed?: number | null;
  up?: boolean | null;
  measured?: Both | null;
  dropped?: number | null;
  planned: Both;
  used: Both;
  /** Ce que montrent les jauges (rien : en DPDK, MTL pas ouvert). */
  shown?: Both | null;
  free?: Both | null;
  percent?: number | null;
  /** Les files de la carte ouvertes par MTL (une par patte de flux). */
  queues?: PortQueues | null;
}

export interface Queues {
  tx: number;
  rx: number;
}

/** Les files d'un port média : ouvertes (rien : sans plafond), demandées, ce que la carte donne au
 *  plus, et les flux complets (4 files) qui tiennent encore. */
export interface PortQueues {
  open?: Queues | null;
  needed: Queues;
  card?: Queues | null;
  receiversLeft?: number | null;
  sendersLeft?: number | null;
  restart: boolean;
}

export interface Capacity {
  redundant: boolean;
  /** Le format maison (« 1080i50 »). */
  house?: string | null;
  headroom: number;
  ports: PortLoad[];
  /** Par format : flux qui tiennent encore (reçus, envoyés), et conseillés en tout par sens. */
  formats: { name: string; mbps: number; rx?: number | null; tx?: number | null; total?: number | null }[];
}
