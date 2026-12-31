// Le récapitulatif des changements en attente, ligne par ligne : où (page › objet › champ) et quoi
// (avant → après), lisible. Sans React : testé par `npm test`.
import type { Edit, Path } from '../edits';

/** La valeur au bout du chemin (comme `getAt` d'edits.ts : ce fichier n'importe que des types, pour
 * ses tests). */
function getAt(obj: unknown, path: Path): unknown {
  let cur = obj;
  for (const s of path) {
    if (cur == null || typeof cur !== 'object') return undefined;
    if (typeof s === 'object') cur = Array.isArray(cur) ? cur.find((x) => !!x && typeof x === 'object' && (x as { id?: unknown }).id === s.id) : undefined;
    else cur = (cur as Record<string | number, unknown>)[s];
  }
  return cur;
}

/** Les noms des champs (leur clé → leur libellé en anglais, traduit par `t`). */
export const FIELDS: Record<string, string> = {
  name: 'Name',
  label: 'Label',
  reads: 'Read',
  sends: 'Sending',
  logo: 'Logo',
  displayName: 'Display name',
  admin: 'Administrator',
  disabled: 'Disabled',
  groups: 'Groups',
  members: 'Members',
  directory: 'Directory groups',
  dnsName: 'DNS name',
  timezone: 'Time zone',
  mode: 'Mode',
  port: 'Port',
  enabled: 'Active',
  red: 'Network A',
  blue: 'Network B',
  format: 'Format',
  channels: 'Channels',
  codec: 'Codec',
  bpp: 'Bits per pixel',
  pacing: 'Pacing',
  payloadType: 'RTP payload type',
  source: 'Source',
  sourceBlue: 'Source B',
  unused: 'Unused',
  nmosAddresses: 'NMOS addresses',
  flows: 'Flows',
  cards: 'Cards',
  connectors: 'Connectors',
  function: 'Function',
  genlock: 'Genlock',
  genlockOffset: 'Genlock offset',
  network: 'Network',
  mediaMode: 'Media ports',
  mediaIo: 'ST 2110 engine',
  management: 'Management',
  media1: '2110 A',
  media2: '2110 B',
  ptp: 'PTP',
  clock: 'Synchro',
  ndi: 'NDI',
  ndiOutputs: 'NDI destinations',
  ndiInputs: 'NDI sources',
  nmos: 'NMOS',
  inputs: 'Sources',
  outputs: 'Destinations',
  generators: 'Test patterns',
  url: 'Address',
  opts: 'Options',
  youtube: 'YouTube',
  videoKbps: 'Video',
  audioKbps: 'Audio',
  encoder: 'Encoder',
  decode: 'Decoding',
  threads: 'Decoding threads',
  maxHeight: 'Picture height at most',
  maxFps: 'Frames per second at most',
  bandwidth: 'NDI bandwidth',
  reserve: 'Reserve',
  perCard: 'Per card',
  roles: 'Roles',
  daily: 'Check every day',
  auto: 'Automatic',
  hour: 'Hour',
  days: 'Days',
  settings: 'Settings',
  apps: 'Plugins',
  storage: 'Storage',
  target: 'File server',
  folder: 'Folder',
  keep: 'Keep',
  issuer: 'Issuer',
  clientId: 'Client ID',
  clientSecret: 'Client secret',
  provider: 'Provider',
  traps: 'Traps',
  community: 'Community',
  email: 'E-mail',
  webhook: 'Webhook',
  delaySecs: 'Delay before an alert (s)',
  language: 'Language of the messages',
  webhookEnabled: 'Webhook',
  emailEnabled: 'E-mail',
  snmpTraps: 'SNMP traps',
  emailTo: 'Recipients',
  smtpHost: 'Mail server',
  smtpPort: 'Port',
  smtpSecurity: 'Security',
  smtpUser: 'User',
  smtpPassword: 'Password',
  smtpFrom: 'Sender',
  system: 'Disks, memory, processors',
  hardware: 'DeckLink cards, REF, SDI inputs',
  restart: 'Restart after an unexpected stop',
  diskWarn: 'Warning (%)',
  diskCritical: 'Critical (%)',
  stopRecordings: 'Stop the recordings',
  diskStop: 'At (%)',
  diskStopGb: 'Or under (GB free)',
  allowed: 'Allowed machines',
  location: 'Location',
  contact: 'Contact',
  groupsClaim: 'Groups claim',
  adminGroups: 'Directory groups',
  domains: 'Allowed e-mail',
  mosId: 'MOS ID',
  ncsId: 'NCS ID',
  ncsHost: 'Address',
  ncsPort: 'Port',
  lowerPort: 'Port',
  upperPort: 'Port',
  queryPort: 'Port',
  quality: 'Quality',
  max: 'Max size',
  size: 'Resolution',
  // Un même champ se dit autrement dans un décor, dans une table.
  'decor.file': 'File',
  'decor.size': 'Size',
  'table.size': 'Size',
  fps: 'Frame rate',
  rate: 'Bitrate',
  container: 'Container',
  hz: 'Sample rate',
  audio: 'Audio',
  gop: 'GOP',
  access: 'Access',
  rights: 'Rights',
  given: 'Allowed',
  addresses: 'Addresses',
  address: 'Address',
  number: 'Number',
  station: 'Station',
  screen: 'Return screen',
  output: 'Output',
  studios: 'Studios',
  domain: 'Domain name',
  spare: 'gate|Backup',
  sources: 'External sources',
  gate: 'Goes through',
  hours: 'Closes',
  cameras: 'Cameras',
  controls: 'Control',
  mixer: 'Mixer',
  recorders: 'Recorders',
  store: 'Files',
  records: 'Recorded',
  dir: 'Folder',
  lights: 'Lights',
  scenes: 'Ambiances',
  kind: 'Type',
  fixtures: 'Fixtures',
  looks: 'Settings of the fixtures',
  universe: 'Universe',
  model: 'Model',
  protocol: 'Protocol',
  multicast: 'Multicast',
  priority: 'Priority',
  fade: 'Fade',
  sequence: 'Sequence',
  cue: 'Cue',
  power: 'Power',
  set: 'Set',
  decor: 'Decor',
  table: 'Table',
  screens: 'Set screens',
  places: 'Places',
  host: 'studios|Host',
  aim: 'Lights up',
  turn: 'Rotation',
  tall: 'Upright',
  stand: 'On a stand',
  back: 'At rest',
  x: 'Position',
  y: 'Height',
  z: 'Position',
  h: 'Height',
  minutes: 'Minutes',
  user: 'User',
  password: 'Password',
  extra: 'Pictures',
  mpgm: 'PGM',
  mclean: 'CLEAN',
  lines: 'Lines',
  first: 'First channel',
  last: 'Last channel',
  input: 'Input',
  channel: 'Channel',
  mics: 'Microphones',
  profile: 'Profile',
  players: 'Players',
  walls: 'Set screens',
  servers: 'Servers',
  server: 'Server',
  read: 'Reading',
  write: 'Recording',
  verify: 'Check each copy',
  rushes: 'The rushes',
  films: 'The PGM',
  dress: 'Allowed graphics',
  'dress.all': 'Allow all',
  'dress.templates': 'Templates',
  'dress.every': 'Allow all',
  'dress.layers': 'Layers',
  ai: 'AI',
  direct: 'Direct',
  speech: 'Write the question to take again',
  chapters: 'Titles and chapters',
  questions: 'Prepare the questions',
  mcp: 'MCP connections',
  'ai.open': 'Open this studio to an assistant',
  'ai.key': 'Key',
  net: 'Network control',
  brand: 'Brand',
  'net.key': 'Password',
  'back.key': 'Password',
  gateway: 'Gateway',
  dns: 'DNS servers',
  mtu: 'MTU',
};

/** Les valeurs d'un choix (leur code → leur libellé en anglais, traduit par `t`). */
export const VALUES: Record<string, string> = {
  h264: 'H.264',
  sacn: 'sACN',
  artnet: 'Art-Net',
  node: 'DMX node',
  ma3: 'grandMA3 onPC',
  cuecore: 'CueCore',
  round: 'Round',
  rect: 'Rectangular',
  black: 'Black',
  hevc: 'HEVC',
  hevc10: 'HEVC 10-bit',
  balance: 'Balanced',
  first: 'First card',
  shared: 'Shared',
  dedicated: 'Dedicated',
  web: 'Web address',
  input: 'Input',
  output: 'Output',
  unused: 'Unused',
  redundant: 'Redundant',
  separate: 'Separate',
  // Les adresses d'une interface (Système › Réseau).
  static: 'Fixed',
  system: 'Ubuntu',
};

/** L'antenne d'un poste sur un canal : ce que porte la liste se dit. */
const LEVELS: Record<string, string> = { air: 'Broadcast' };

const ESSENCE: Record<string, string> = { video: 'Video', audio: 'Audio', data: 'ANC' };

/** Le nom lisible d'un objet d'une liste (une essence d'un flux 2110 : avec son genre et son rang). */
function nameOf(v: unknown, fallback: string, tr: (s: string) => string = (s) => s): string {
  if (v && typeof v === 'object') {
    const o = v as Record<string, unknown>;
    for (const k of ['name', 'label', 'displayName', 'title']) {
      if (typeof o[k] !== 'string' || !o[k]) continue;
      const e = typeof o.essence === 'string' ? ESSENCE[o.essence] : undefined;
      if (!e) return o[k] as string;
      const n = typeof o.id === 'string' ? /(\d+)$/.exec(o.id)?.[1] : undefined;
      return `${o[k]} · ${tr(e)}${n && o.essence !== 'video' ? ` ${n}` : ''}`;
    }
  }
  return fallback;
}

/** `mediaMode` → `media mode`. */
const humanize = (k: string) => k.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase();

/**
 * Où est un champ, en morceaux lisibles : `['Flux', '« CAM 1 »', 'Réseau A']`. `docs` : le document
 * (serveur et changé) pour nommer les objets des listes ; `tr` : la traduction.
 */
export function where(path: Path, docs: unknown[], tr: (s: string) => string = (s) => s): string[] {
  const out: string[] = [];
  path.forEach((seg, i) => {
    if (typeof seg === 'object') {
      const at = path.slice(0, i + 1);
      const v = docs.map((d) => getAt(d, at)).find((x) => x !== undefined);
      out.push(`« ${nameOf(v, seg.id, tr)} »`);
    } else if (typeof seg === 'number') {
      const v = docs.map((d) => getAt(d, path.slice(0, i + 1))).find((x) => x !== undefined);
      const n = nameOf(v, '', tr);
      out.push(n ? `« ${n} »` : `#${seg + 1}`);
    } else if (seg === '$delete') {
      // Rien : la ligne dit « Supprimé ».
    } else if (typeof path[i + 1] === 'object') {
      // Une liste dont on nomme l'objet : son nom suffit, sauf un droit de poste.
      if (LEVELS[seg]) out.push(tr(LEVELS[seg]));
    } else {
      const label = FIELDS[`${path[i - 1]}.${seg}`] ?? FIELDS[seg];
      out.push(label ? tr(label) : humanize(seg));
    }
  });
  return out;
}

/** Une valeur, courte. */
export function show(v: unknown, tr: (s: string) => string = (s) => s): string {
  if (v === undefined || v === null || v === '') return '—';
  if (typeof v === 'boolean') return v ? tr('Yes') : tr('No');
  if (typeof v === 'number') return String(v);
  if (typeof v === 'string') return v.startsWith('data:') ? tr('Image') : VALUES[v] ? tr(VALUES[v]) : v.length > 60 ? `${v.slice(0, 57)}…` : v;
  if (Array.isArray(v)) {
    if (!v.length) return '—';
    const parts = v.map((x) => (x && typeof x === 'object' ? nameOf(x, '…', tr) : show(x, tr)));
    // Des éléments sans nom (le micro de chaque place) : combien sont réglés.
    if (parts.every((x) => x === '…')) return String(v.filter((x) => Object.values(x as object).some(Boolean)).length);
    const text = parts.join(', ');
    return text.length > 60 ? `${text.slice(0, 57)}…` : text;
  }
  const n = nameOf(v, '', tr);
  if (n) return n;
  const keys = Object.keys(v as object);
  return keys.length ? `{ ${keys.slice(0, 3).map(humanize).join(', ')}${keys.length > 3 ? ', …' : ''} }` : '—';
}

export interface Line {
  /** Le rang du champ dans le changement (pour le retirer). */
  index: number;
  where: string[];
  from: string;
  to: string;
  /** Ajouté, retiré, ou supprimé (tout l'objet). */
  what: 'set' | 'add' | 'remove' | 'delete';
}

/** Les lignes d'un changement : une par champ. */
export function linesOf(edits: Edit[], docs: unknown[], tr: (s: string) => string = (s) => s): Line[] {
  return edits.map((e, index) => {
    const del = e.path[e.path.length - 1] === '$delete';
    const what: Line['what'] = del ? 'delete' : e.base === undefined && e.value !== undefined ? 'add' : e.value === undefined ? 'remove' : 'set';
    return {
      index,
      where: where(e.path, docs, tr),
      // Un objet ajouté ou retiré : son nom est déjà dans « où ».
      from: what === 'add' || del || (what === 'remove' && e.base !== null && typeof e.base === 'object') ? '' : show(e.base, tr),
      to: what === 'remove' || del || (what === 'add' && e.value !== null && typeof e.value === 'object') ? '' : show(e.value, tr),
      what,
    };
  });
}
