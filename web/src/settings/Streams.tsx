// Flux › IP, en deux onglets : les sources (SRT, RTMP, RTSP, HLS, UDP…) que le Core reçoit et met en
// MXL pour les plugins, et les destinations qu'il encode et envoie (YouTube, un CDN SRT, du HLS ou un
// lecteur HTML5 servis par le Core…). En bas, un onglet par type de flux. Un bandeau par flux ; un
// clic ouvre sa fenêtre. « Nouveau flux <type> » déclare un flux du type ouvert (`NewStream`) : ce
// qui alimente une destination (un plugin, à qui elle est alors réservée, ou une source) se choisit
// dans sa fenêtre.
import { useEffect, useMemo, useState } from 'react';
import { ArrowUpFromLine, Cast, ExternalLink, Globe, MonitorPlay, Plus, Settings2 } from 'lucide-react';
import { Dropdown, Field, FieldGrid, Modal, NumberField, PageHead, Segmented, SubTabs, Switch, t, toast, type FieldChange } from '@strata/ui';
import { CopyValue, NewFlowModal, Num, Row, Sep } from './NewFlow';
import { useHardware } from './hardware/common';
import { api } from '../api';
import { friendly } from '../errors';
import { Preview } from './hardware/Inputs';
import { FlowLine, Plugins } from './FlowCard';
import { refreshSources, useSource } from './SourceIdentity';
import { Band, BandModal, Bands, EssenceTable, Lane, LaneAddr, SourceSw, withGone } from './FlowBand';
import { SourceName, SourceWindow } from './SourceWindow';
import { DestSwitch, DestUse, FeedBlock, useDestsPoll } from './hardware/Dest';
import { useResource } from '../resource';
import { freshIds, touchedIds, usePending } from '../changes/store';
import { Marked, differs, hidden, windowMarks } from '../changes/Marks';
import { editKind } from '../changes/apply';
import { cleanStreams } from '../changes/kinds';
import { FlowHead, NoFlow } from './FlowHead';
import { useAsked } from './flowAsk';
import { useRememberedTab } from '../remember';
import { FluidityLine } from './hardware/Fluidity';
import type { Fluidity } from './hardware/fluidity';

type State = 'starting' | 'running' | 'waiting' | 'error';

interface InputStatus {
  state: State;
  source: string[];
  format?: string | null;
  frames: number;
  fps: number;
  audio: boolean;
  restarts: number;
  error?: string | null;
  /** La réception n'est pas encore stable (elle part, ou vient d'être relancée). */
  settling?: boolean;
  /** Source en segments (HLS, YouTube) : l'avance gardée (ms), et les fois où elle s'est vidée. */
  reserveMs?: number | null;
  reserveDry?: number;
}

/** La source part, ou sa lecture vient d'être relancée : à montrer comme « réception en cours ». */
function settling(st: InputStatus | null | undefined) {
  return st?.state === 'starting' || (st?.state === 'running' && !!st.settling);
}

interface Input {
  id: string;
  name: string;
  url: string;
  enabled: boolean;
  format: string;
  relay: boolean;
  relayPort: number;
  opts?: ProtoOpts;
  mxlFlow?: string;
  relayUrl?: string | null;
  status?: InputStatus | null;
}

/** Les réglages propres au protocole (vide ou 0 : par défaut). */
interface ProtoOpts {
  hlsVariant?: string;
  srtMode?: string;
  srtLatencyMs?: number;
  srtPassphrase?: string;
  srtKeyLen?: number;
  srtStreamId?: string;
  rtspTransport?: string;
  rtmpListen?: boolean;
  localAddress?: string;
  sources?: string;
  ttl?: number;
  bufferKb?: number;
  ristProfile?: string;
  ristBufferMs?: number;
  ristSecret?: string;
  ristEncryption?: number;
  hlsSegmentS?: number;
  hlsListSize?: number;
  timeoutS?: number;
}

interface DestStatus {
  id: string;
  state: State;
  kbps: number;
  restarts: number;
  error?: string | null;
}

interface OutputStatus {
  state: State;
  encoder?: string | null;
  format?: string | null;
  live: boolean;
  fps: number;
  kbps: number;
  repeats?: number;
  drops?: number;
  fluidity?: Fluidity | null;
  error?: string | null;
  destinations: DestStatus[];
}

interface Output {
  id: string;
  name: string;
  enabled: boolean;
  source: string;
  format: string;
  videoKbps: number;
  audioKbps: number;
  encoder: 'auto' | 'nvenc' | 'vaapi' | 'x264';
  /** Où elle part : `rtmp://…`, `srt://…`, `hls`, `html5`… */
  url: string;
  key: string;
  opts?: ProtoOpts;
  /** HTML5 : l'adresse de la page (`/output/<path>`) et son fond (vide : transparent). */
  path?: string;
  background?: string;
  mxlFlow?: string;
  /** L'adresse d'un flux servi par le Core (HLS, HTML5). */
  servedUrl?: string | null;
  status?: OutputStatus | null;
}

/** Les réglages des directs YouTube (cookies, client, PO Token, proxy). */
interface YoutubeCfg {
  cookies: string;
  client: string;
  poToken: string;
  visitorData: string;
  proxy: string;
}
const NO_YOUTUBE: YoutubeCfg = { cookies: '', client: '', poToken: '', visitorData: '', proxy: '' };

interface StreamsView {
  ffmpeg?: string | null;
  /** yt-dlp (les directs YouTube), s'il est sur le serveur. */
  ytdlp?: string | null;
  youtube?: YoutubeCfg;
  problem?: string | null;
  inputs: Input[];
  outputs: Output[];
  /** `output` : le flux qu'une appli écrit pour cette destination (envoyé aussi ailleurs). */
  sources: { flow: string; label: string; kind: string; output?: string }[];
}

const MASK = '••••••••';

type Net = 'srt' | 'rtmp' | 'rtmps' | 'rtsp' | 'https' | 'udp' | 'rtp' | 'rist';
/** `hls` et `html5` : servis par le Core (pas d'adresse) ; `youtube` : une page de direct lue par yt-dlp. */
type Kind = Net | 'hls' | 'html5' | 'youtube';
const SERVED: Kind[] = ['hls', 'html5'];
const NET_LABEL: Record<Net, string> = { srt: 'SRT', rtmp: 'RTMP', rtmps: 'RTMPS', rtsp: 'RTSP', https: 'HLS', udp: 'UDP (TS)', rtp: 'RTP (TS)', rist: 'RIST' };
const kindLabel = (k: Kind) => (k === 'hls' ? t('HLS served by the Core') : k === 'html5' ? t('HTML5 (browser source)') : k === 'youtube' ? 'YouTube' : NET_LABEL[k]);
/** Une page YouTube (un direct), lue par yt-dlp. */
const isYoutube = (url: string) => /^https?:\/\/([^/?#]*\.)?(youtube\.com|youtu\.be)([/?#:]|$)/i.test(url.trim());
const PLACEHOLDER: Record<Net, [string, string]> = {
  srt: ['srt://10.0.0.12:9000  ·  srt://:9000', 'srt://cdn.example:9000'],
  rtmp: ['rtmp://server/live/stream  ·  rtmp://0.0.0.0:1935/live/cam', 'rtmp://a.rtmp.youtube.com/live2'],
  rtmps: ['rtmps://server/live/stream', 'rtmps://live-api-s.facebook.com:443/rtmp'],
  rtsp: ['rtsp://user:password@camera/stream', ''],
  https: ['https://example.com/live/index.m3u8', ''],
  udp: ['udp://@239.1.1.1:5000', 'udp://239.1.1.1:5000'],
  rtp: ['rtp://@239.1.1.1:5004', 'rtp://239.1.1.1:5004'],
  rist: ['rist://@:8193  ·  rist://10.0.0.12:8193', 'rist://10.0.0.12:8193'],
};

function kindOf(url: string): Kind | null {
  if (url === 'hls' || url === 'html5') return url;
  if (isYoutube(url)) return 'youtube';
  const s = url.split('://')[0]?.toLowerCase();
  if (s === 'http') return 'https';
  return (Object.keys(NET_LABEL) as Net[]).includes(s as Net) ? (s as Net) : null;
}

/** Change le protocole d'une adresse (garde le reste). */
function withKind(url: string, k: Kind): string {
  if (SERVED.includes(k)) return k;
  if (k === 'youtube') return isYoutube(url) ? url : 'https://www.youtube.com/';
  if (isYoutube(url)) return `${k}://`;
  const rest = url.includes('://') ? url.slice(url.indexOf('://') + 3) : '';
  return `${k}://${rest}`;
}

/** L'adresse complète d'un flux servi par le Core. */
const full = (path: string) => `${location.origin}${path}`;

const SRT_MODES = () => [
  { value: '', label: t('Auto (listener without a host)') },
  { value: 'caller', label: t('Caller') },
  { value: 'listener', label: t('Listener') },
  { value: 'rendezvous', label: t('Rendezvous') },
];
const KEY_LENS = () => [{ value: '0', label: t('Default') }, { value: '16', label: 'AES-128' }, { value: '24', label: 'AES-192' }, { value: '32', label: 'AES-256' }];

/** Le type de flux, puis l'adresse et les réglages de ce type. */
function ProtoFields({ url, opts, output, kinds, served, onUrl, onOpts, extra, base }: {
  url: string;
  opts: ProtoOpts;
  /** L'adresse et les réglages enregistrés (le serveur) : les champs changés le montrent. */
  base?: { url: string; opts: ProtoOpts };
  output: boolean;
  kinds: Kind[];
  /** L'adresse d'un flux servi par le Core (connue une fois la sortie enregistrée). */
  served?: string | null;
  onUrl: (u: string) => void;
  onOpts: (o: ProtoOpts) => void;
  extra?: React.ReactNode;
}) {
  const kind = kindOf(url);
  const set = <K extends keyof ProtoOpts>(k: K, x: ProtoOpts[K]) => onOpts({ ...opts, [k]: x });
  const ch = windowMarks<ProtoOpts>(opts, base?.opts ?? (base ? {} : undefined), set);
  const urlWas = base ? differs(url, base.url, onUrl) : undefined;
  const kindWas = base ? differs<string>(kind ?? '', kindOf(base.url) ?? '', (k) => onUrl(k === kindOf(base.url) ? base.url : withKind(url, k as Kind)), (k) => (k ? kindLabel(k as Kind) : '—')) : undefined;
  const opt = (k: keyof ProtoOpts, values: { value: string; label: string }[]) => ch(k, (v) => values.find((x) => x.value === String(v ?? ''))?.label ?? String(v ?? '—'));
  const num = (k: keyof ProtoOpts, label: string, suffix: string, max: number, placeholder: string) => (
    <Field label={suffix ? `${label} (${suffix})` : label} changed={ch(k, (v) => (v ? String(v) : placeholder || '—'))}>
      <input
        className="st-mono"
        inputMode="numeric"
        value={opts[k] ? String(opts[k]) : ''}
        placeholder={placeholder}
        onChange={(e) => set(k, Math.min(max, Number(e.target.value.replace(/[^0-9]/g, '')) || 0) as never)}
      />
    </Field>
  );
  const text = (k: keyof ProtoOpts, label: string, placeholder = '', secret = false) => (
    <Field label={label} changed={ch(k, secret ? hidden : undefined)}>
      <input
        className="st-mono"
        type={secret ? 'password' : 'text'}
        autoComplete="off"
        value={(opts[k] as string | undefined) ?? ''}
        placeholder={placeholder}
        onFocus={(e) => secret && opts[k] === MASK && e.target.select()}
        onChange={(e) => set(k, e.target.value as never)}
      />
    </Field>
  );
  return (
    <>
      <FieldGrid two>
        <Field label={t('Type')} group changed={kindWas}>
          <Dropdown
            value={kind ?? ''}
            options={kinds.map((k) => ({ value: k, label: kindLabel(k) }))}
            onChange={(k) => onUrl(withKind(url, k as Kind))}
          />
        </Field>
        {kind && SERVED.includes(kind) ? (
          <Field label={t('Address')}>
            {served ? (
              <a className="st-mono core-served" href={served} target="_blank" rel="noreferrer">
                {full(served)} <ExternalLink size={12} />
              </a>
            ) : (
              <input className="st-mono" value={t('given once saved')} readOnly disabled />
            )}
          </Field>
        ) : (
          <Field label={t('Address')} changed={kindWas ? undefined : urlWas}>
            <input
              className="st-mono"
              value={url}
              placeholder={kind === 'youtube' ? 'https://www.youtube.com/watch?v=…  ·  https://www.youtube.com/@chaine/live' : kind ? PLACEHOLDER[kind as Net][output ? 1 : 0] : 'srt://…'}
              onChange={(e) => onUrl(e.target.value)}
            />
          </Field>
        )}
      </FieldGrid>
      {kind === 'hls' && (
        <FieldGrid two>
          {num('hlsSegmentS', t('Segment length'), 's', 30, '2')}
          {num('hlsListSize', t('Segments in the playlist'), '', 60, '6')}
        </FieldGrid>
      )}
      {kind === 'srt' && (
        <>
          <FieldGrid two>
            <Field label={t('SRT mode')} group changed={opt('srtMode', SRT_MODES())}>
              <Dropdown
                value={opts.srtMode ?? ''}
                options={SRT_MODES()}
                onChange={(x) => set('srtMode', x)}
              />
            </Field>
            {num('srtLatencyMs', t('Latency'), 'ms', 10000, '120')}
          </FieldGrid>
          <FieldGrid two>
            {text('srtPassphrase', t('Passphrase (encryption)'), t('none'), true)}
            <Field label={t('Key length')} group changed={opt('srtKeyLen', KEY_LENS())}>
              <Dropdown
                value={String(opts.srtKeyLen ?? 0)}
                options={KEY_LENS()}
                onChange={(x) => set('srtKeyLen', Number(x))}
              />
            </Field>
          </FieldGrid>
          {text('srtStreamId', t('Stream ID'), output ? t('the stream key, if empty') : '')}
        </>
      )}
      {kind === 'rtsp' && (
        <FieldGrid two>
          <Field label={t('Transport')} group changed={ch('rtspTransport', (v) => String(v || 'tcp').toUpperCase())}>
            <Segmented value={opts.rtspTransport || 'tcp'} onChange={(x) => set('rtspTransport', x)} options={[{ value: 'tcp', label: 'TCP' }, { value: 'udp', label: 'UDP' }, { value: 'http', label: 'HTTP' }]} />
          </Field>
          {num('timeoutS', t('Give up after'), 's', 600, '10')}
        </FieldGrid>
      )}
      {(kind === 'rtmp' || kind === 'rtmps') && !output && (
        <FieldGrid two>
          <Field label={t('Connection')} group changed={ch('rtmpListen')}>
            <Switch checked={!!opts.rtmpListen} onChange={(x) => set('rtmpListen', x)} label={t('The stream is pushed to the server')} />
          </Field>
          {num('timeoutS', t('Give up after'), 's', 600, '10')}
        </FieldGrid>
      )}
      {kind === 'https' && !output && <FieldGrid two>{num('timeoutS', t('Give up after'), 's', 600, '10')}</FieldGrid>}
      {(kind === 'udp' || kind === 'rtp') && (
        <FieldGrid two>
          {text('localAddress', t('Local address (interface)'), t('automatic'))}
          {output ? num('ttl', 'TTL', '', 255, '1') : text('sources', t('Accepted sources (SSM)'), '10.0.0.12')}
          {!output && num('bufferKb', t('Receive buffer'), 'KB', 524288, '8192')}
        </FieldGrid>
      )}
      {kind === 'rist' && (
        <>
          <FieldGrid two>
            <Field label={t('RIST profile')} group changed={ch('ristProfile', (v) => String(v || 'main').replace(/^./, (c) => c.toUpperCase()))}>
              <Segmented value={opts.ristProfile || 'main'} onChange={(x) => set('ristProfile', x)} options={[{ value: 'simple', label: 'Simple' }, { value: 'main', label: 'Main' }, { value: 'advanced', label: 'Advanced' }]} />
            </Field>
            {num('ristBufferMs', t('Recovery buffer'), 'ms', 30000, '1000')}
          </FieldGrid>
          <FieldGrid two>
            {text('ristSecret', t('Secret (encryption)'), t('none'), true)}
            <Field label={t('Encryption')} group changed={ch('ristEncryption', (v) => `AES-${v || 128}`)}>
              <Dropdown value={String(opts.ristEncryption || 128)} options={[{ value: '128', label: 'AES-128' }, { value: '256', label: 'AES-256' }]} onChange={(x) => set('ristEncryption', Number(x))} />
            </Field>
          </FieldGrid>
          {text('localAddress', t('Local address (interface)'), t('automatic'))}
        </>
      )}
      {extra}
    </>
  );
}

const IN_KINDS: Kind[] = ['srt', 'rtmp', 'rtmps', 'rtsp', 'https', 'youtube', 'udp', 'rtp', 'rist'];
const enc = encodeURIComponent;

/** Ce qui est enregistré : les réglages seuls, sans l'état. */
function clean(v: StreamsView) {
  return {
    inputs: v.inputs.map(({ id, name, url, enabled, format, relay, relayPort, opts }) => ({ id, name, url, enabled, format, relay, relayPort, opts })),
    // Ce qui l'alimente n'est pas là : le serveur le garde (`/api/destinations/feed`).
    outputs: v.outputs.map(({ id, name, enabled, format, videoKbps, audioKbps, encoder, url, key, opts, path, background }) => ({ id, name, enabled, format, videoKbps, audioKbps, encoder, url, key, opts, path, background })),
    youtube: v.youtube ?? NO_YOUTUBE,
  };
}

const OUT_KINDS: Kind[] = ['srt', 'rtmp', 'rtmps', 'udp', 'rtp', 'rist', 'hls', 'html5'];
const OUT_FORMATS = ['1080p25', '1080p50', '1080p59.94', '720p50', '720p59.94', '2160p25', '2160p50'];

/** L'identifiant que prendra une destination nommée ainsi (sans les autres) : l'adresse proposée. */
const slugOf = (name: string) => slug(name, []);

/** Un identifiant d'après le nom : « Caméra 2 » → « camera-2 ». */
function slug(name: string, taken: string[]): string {
  const base =
    name
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 40) || 'flux';
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** Un onglet du bas : « Tous », ou un type. */
type View = Tab | 'all';
/** Les onglets du bas : un par type de flux (RTMPS avec RTMP, HTTP avec HTTPS). */
type Tab = 'srt' | 'rtmp' | 'rtsp' | 'https' | 'youtube' | 'udp' | 'rtp' | 'rist' | 'hls' | 'html5';
const SRC_TABS: [Tab, string][] = [
  ['srt', 'SRT'],
  ['rtmp', 'RTMP'],
  ['rtsp', 'RTSP'],
  ['https', 'HTTP(S)'],
  ['youtube', 'YouTube'],
  ['udp', 'UDP'],
  ['rtp', 'RTP'],
  ['rist', 'RIST'],
];
const DST_TABS: [Tab, string][] = [
  ['srt', 'SRT'],
  ['rtmp', 'RTMP'],
  ['udp', 'UDP'],
  ['rtp', 'RTP'],
  ['rist', 'RIST'],
  ['hls', 'HLS'],
  ['html5', 'HTML5'],
];
const tabOf = (url: string): Tab | null => {
  const k = kindOf(url);
  return k === 'rtmps' ? 'rtmp' : k;
};

type Tone = 'ok' | 'warn' | 'bad';

function stateOf(s: State | undefined, running: string): { tone?: Tone; text: string } {
  switch (s) {
    case 'running':
      return { tone: 'ok', text: running };
    case 'waiting':
      return { tone: 'warn', text: t('Waiting for the source') };
    case 'error':
      return { tone: 'bad', text: t('Error') };
    default:
      return { text: t('Starting…') };
  }
}

/** « Video: h264 (High) ([27][0][0][0] / 0x001B), yuv420p(tv), 1920x1080, 25 fps » → « h264 (High), 1920x1080, 25 fps ». */
function codec(desc: string): string {
  const parts = desc
    .replace(/^(Video|Audio):\s*/, '')
    .replace(/\s*\(\[[^)]*\)/g, '')
    .replace(/\s*\[[^\]]*\]/g, '')
    .split(/,\s*(?![^(]*\))/);
  return parts.filter((p, i) => i === 0 || /\d+x\d+|fps|Hz|stereo|mono|5\.1/.test(p)).join(', ');
}

/** Le protocole d'une adresse, pour la montrer en clair. */
function proto(url: string): string {
  if (url === 'hls') return 'HLS';
  if (url === 'html5') return 'HTML5';
  if (isYoutube(url)) return 'YouTube';
  const s = url.split('://')[0]?.toUpperCase() ?? '';
  return s === 'HTTPS' || s === 'HTTP' ? 'HLS / HTTP' : s;
}

type Doc = { inputs: Input[]; outputs: Output[]; youtube: YoutubeCfg };

/** Un changement des flux, en attente (hors de leur page). */
const editStreams = (fn: (d: Doc) => void) => editKind<Doc>('streams', '', fn, { page: '/reglages/flux/ip' });

/** Une nouvelle destination IP, son type choisi dans la fenêtre (« Nouveau flux » de Flux › Routage). */
export function NewStreamOutput({ onClose }: { onClose: () => void }) {
  const res = useResource<StreamsView>('/api/streams', 'streams');
  const [type, setType] = useRememberedTab<Tab>('streams.destinations.type', 'srt', DST_TABS.map((x) => x[0]));
  const [busy, setBusy] = useState(false);
  if (!res.data) return null;
  const add = async (v: Output) => {
    setBusy(true);
    try {
      await editStreams((cur) => void cur.outputs.push({ ...v, id: slug(v.name, [...cur.inputs.map((x) => x.id), ...cur.outputs.map((x) => x.id)]) }));
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const label = DST_TABS.find((x) => x[0] === type)?.[1] ?? '';
  return <NewStream out type={type} onType={setType} label={label} data={res.data} busy={busy} onClose={onClose} onInput={() => undefined} onOutput={(v) => void add(v)} />;
}

/** Flux réseau : `only` montre les sources ou les destinations seules. */
export function StreamsPage({ only, bare }: { only?: 'sources' | 'destinations'; bare?: boolean } = {}) {
  // Relus chaque seconde (leur état), et aussitôt quand un flux change ailleurs.
  const res = useResource<StreamsView>('/api/streams', 'streams', { ms: 1000 });
  // Les réglages des flux attendent l'enregistrement (en haut) ; leur état suit le serveur.
  const server = useMemo(() => (res.data ? (cleanStreams(res.data as never) as unknown as Doc) : null), [res.data]);
  const d = usePending<Doc>('streams', '', server);
  const data = useMemo(() => {
    const v = res.data;
    if (!v || !d.view || d.view === server) return v;
    const st = <T extends { id: string }>(list: T[], x: T) => ({ ...list.find((y) => y.id === x.id), ...x });
    return { ...v, inputs: d.view.inputs.map((x) => st(v.inputs, x)), outputs: d.view.outputs.map((x) => st(v.outputs, x)), youtube: d.view.youtube };
  }, [res.data, d.view, server]);
  const changedIds = touchedIds(d.edits);
  const newIds = freshIds(d.edits);
  const [pending, setPending] = useState<Record<string, boolean>>({});
  // Les flux à éditer, par leur id (vide : un nouveau) : la liste est relue chaque seconde, ses
  // positions peuvent changer pendant qu'un dialogue est ouvert.
  const [editOut, setEditOut] = useState<Output | null>(null);
  const [yt, setYt] = useState(false);
  const saving = false;
  const [tab0, setTab] = useRememberedTab<'sources' | 'destinations'>('streams', 'sources', ['sources', 'destinations'] as const);
  const tab = only ?? tab0;
  const out = tab === 'destinations';
  // Le type ouvert en bas, gardé pour chaque sens.
  // « Tous » en premier : tous les flux, de tous les types.
  const [inType, setInType] = useRememberedTab<View>('streams.sources.type', 'all', ['all', ...SRC_TABS.map((x) => x[0])]);
  const [outType, setOutType] = useRememberedTab<View>('streams.destinations.type', 'all', ['all', ...DST_TABS.map((x) => x[0])]);
  const view = bare ? 'all' : out ? outType : inType;
  // Le type d'un nouveau flux : celui de l'onglet, ou choisi dans la fenêtre depuis « Tous ».
  const [newType, setNewType] = useState<Tab>('srt');
  const type: Tab = view === 'all' ? newType : view;
  const [adding, setAdding] = useState(false);
  const [opened, setOpened] = useState<string | null>(null);
  // Entrées / Sorties : une fenêtre demandée par la liste.
  useAsked('ip', out ? 'out' : 'in', (a) => {
    if (a.yt) setYt(true);
    else if (a.add) {
      if (out) setEditOut({ id: '', name: '', enabled: false, source: '', format: '', videoKbps: 6000, audioKbps: 192, encoder: 'auto', url: 'rtmp://', key: '' });
      else setAdding(true);
    } else if (a.id) setOpened(a.id);
  });
  useDestsPoll();
  if (!data) return null;
  const onOf = (o: Output) => pending[o.id] ?? o.enabled;
  // Les flux supprimés en attente restent, barrés (Rétablir les remet comme sur le serveur).
  const inputs = withGone(res.data?.inputs ?? [], data.inputs, (x) => x.id).filter((r) => inType === 'all' || tabOf(r.x.url) === inType);
  const outputs = withGone(res.data?.outputs ?? [], data.outputs, (x) => x.id).filter((r) => outType === 'all' || tabOf(r.x.url) === outType);
  const restore = (kind: 'inputs' | 'outputs', id: string) =>
    d.edit((x) => {
      const back = (server?.[kind] as { id: string }[] | undefined)?.find((y) => y.id === id);
      const list = x[kind] as { id: string }[];
      if (back && !list.some((y) => y.id === id)) list.push(structuredClone(back));
    });
  const typeLabel = (out ? DST_TABS : SRC_TABS).find((x) => x[0] === type)?.[1] ?? '';
  const openIn = tab === 'sources' ? data.inputs.find((x) => x.id === opened) : undefined;
  const openOut = tab === 'destinations' ? data.outputs.find((x) => x.id === opened) : undefined;

  /** Change les flux à partir de ce que dit le serveur maintenant (rien d'un autre n'est écrasé). */
  const change = async (fn: (cur: StreamsView) => StreamsView) => {
    const fresh = await res.reload();
    await api('PUT', '/api/streams', clean(fn(fresh)));
    await res.reload().catch(() => {});
    void refreshSources();
  };
  /** À l'antenne / coupée : montré aussitôt, remis comme avant si refusé. */
  const toggle = async (id: string, on: boolean) => {
    setPending((p) => ({ ...p, [id]: on }));
    try {
      await change((cur) => ({ ...cur, outputs: cur.outputs.map((y) => (y.id === id ? { ...y, enabled: on } : y)) }));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setPending(({ [id]: _, ...rest }) => rest);
    }
  };
  /** Un changement en attente (enregistré en haut). */
  const save = async (fn: (cur: StreamsView) => StreamsView) => {
    d.edit((x) => Object.assign(x, cleanStreams(fn(x as unknown as StreamsView) as never)));
    return true;
  };
  const idsOf = (d: StreamsView) => [...d.inputs.map((x) => x.id), ...d.outputs.map((x) => x.id)];
  const newOutput: Output = { id: '', name: '', enabled: false, source: '', format: '', videoKbps: 6000, audioKbps: 192, encoder: 'auto', url: 'rtmp://', key: '' };
  const addOut = (
    <button type="button" className="st-btn primary" onClick={() => setEditOut(newOutput)}>
      <Plus size={14} /> {t('New flow')}
    </button>
  );
  const addTyped = (
    <button type="button" className="st-btn primary" onClick={() => setAdding(true)}>
      <Plus size={14} /> {view === 'all' ? t('New flow') : t('New {type} flow', { type: typeLabel })}
    </button>
  );
  const putIn = (v: Input) =>
    save((cur) => ({ ...cur, inputs: [...cur.inputs, { ...v, id: v.id || slug(v.name, idsOf(cur)) }] }));
  const putOut = (v: Output) =>
    save((cur) => ({ ...cur, outputs: [...cur.outputs, { ...v, id: v.id || slug(v.name, idsOf(cur)) }] }));
  const remove = (kind: 'inputs' | 'outputs', id: string) => {
    setOpened(null);
    void save((cur) => ({ ...cur, [kind]: (cur[kind] as { id: string }[]).filter((y) => y.id !== id) }));
  };

  return (
    <>
      {bare ? null : only ? (
        <FlowHead kind="ip" tab={only} counts={{ sources: data.inputs.length, destinations: data.outputs.length }}>
          <div className="core-actions">
            {only === 'sources' && inType === 'youtube' && (
              <button type="button" className="st-btn" onClick={() => setYt(true)}>
                <Settings2 size={14} /> {t('YouTube settings')}
              </button>
            )}
            {addTyped}
          </div>
        </FlowHead>
      ) : (
        <PageHead title={t('Network streams')} />
      )}
      {!bare && data.problem && <p className="core-warn">{friendly(data.problem)}</p>}

      {!only && <SubTabs<'sources' | 'destinations'>
        items={[
          { id: 'sources', label: t('Sources · received'), count: data.inputs.length },
          { id: 'destinations', label: t('Destinations · sent'), count: data.outputs.length },
        ]}
        value={tab0}
        onChange={setTab}
      >
        {tab === 'sources' ? (
          <>
          <button type="button" className="st-btn ghost" onClick={() => setYt(true)}>
            <Settings2 size={14} /> YouTube
          </button>
            {addTyped}
          </>
        ) : (
          addOut
        )}
      </SubTabs>}

      {!bare && tab === 'sources' &&
        (inputs.length === 0 ? (
          <NoFlow icon={Cast} />
        ) : (
          <Bands>
            {inputs.map(({ x, gone }) => (
              <InBand key={x.id} x={x} dirty={changedIds.has(x.id)} fresh={newIds.has(x.id)} gone={gone} onOpen={() => setOpened(x.id)} onDelete={() => remove('inputs', x.id)} onRestore={() => restore('inputs', x.id)} />
            ))}
          </Bands>
        ))}

      {!bare && tab === 'destinations' &&
        (outputs.length === 0 ? (
          <NoFlow icon={Cast} />
        ) : (
          <Bands>
            {outputs.map(({ x: o, gone }) => (
              <OutBand key={o.id} o={o} dirty={changedIds.has(o.id)} fresh={newIds.has(o.id)} gone={gone} on={onOf(o)} busy={o.id in pending} sources={data.sources} onToggle={(on) => void toggle(o.id, on)} onOpen={() => setOpened(o.id)} onDelete={() => remove('outputs', o.id)} onRestore={() => restore('outputs', o.id)} />
            ))}
          </Bands>
        ))}

      {!bare && <nav className="st-ltabs bottom bar" aria-label={t('Type')}>
        {([['all', t('All')], ...(out ? DST_TABS : SRC_TABS)] as [View, string][]).map(([k, label]) => (
          <button key={k} type="button" className={view === k ? 'on' : undefined} aria-pressed={view === k} onClick={() => (out ? setOutType(k) : setInType(k))}>
            {label}
            <small>{(out ? data.outputs : data.inputs).filter((x) => k === 'all' || tabOf(x.url) === k).length}</small>
          </button>
        ))}
      </nav>}
      {adding && (
        <NewStream
          out={out}
          type={type}
          label={typeLabel}
          data={data}
          busy={saving}
          onType={view === 'all' ? setNewType : undefined}
          onClose={() => setAdding(false)}
          onInput={async (v) => {
            if (await putIn(v)) setAdding(false);
          }}
          onOutput={async (v) => {
            if (await putOut(v)) setAdding(false);
          }}
        />
      )}
      {openIn && (
        <InWindow
          key={openIn.id}
          x={openIn}
          base={(server?.inputs as Input[] | undefined)?.find((y) => y.id === openIn.id)}
          onClose={() => setOpened(null)}
          onSave={(v) => save((cur) => ({ ...cur, inputs: cur.inputs.map((y) => (y.id === v.id ? { ...y, url: v.url, opts: v.opts } : y)) }))}
          onDelete={() => remove('inputs', openIn.id)}
          onDuplicate={async () => {
            let id = '';
            if (await save((cur) => {
              id = slug(t('{name} (copy)', { name: openIn.name }), idsOf(cur));
              return { ...cur, inputs: [...cur.inputs, { ...openIn, id, name: t('{name} (copy)', { name: openIn.name }), enabled: false, relayPort: 0, status: undefined }] };
            }))
              setOpened(id);
          }}
        />
      )}
      {openOut && !editOut && (
        <OutModal
          o={openOut}
          on={onOf(openOut)}
          busy={openOut.id in pending}
          sources={data.sources.filter((x) => x.output !== openOut.id)}
          onToggle={(on) => void toggle(openOut.id, on)}
          onSaved={() => void res.reload().catch(() => {})}
          onClose={() => setOpened(null)}
          onEdit={() => setEditOut(openOut)}
          onDelete={() => remove('outputs', openOut.id)}
        />
      )}
      {editOut && (
        <OutputEditor
          value={editOut}
          base={editOut.id ? (server?.outputs as Output[] | undefined)?.find((y) => y.id === editOut.id) : undefined}
          busy={saving}
          onClose={() => setEditOut(null)}
          onSave={async (v) => {
            const ok = await save((cur) => {
              const outputs = [...cur.outputs];
              const item = { ...v, id: v.id || slug(v.name, idsOf(cur)) };
              const k = editOut.id ? outputs.findIndex((y) => y.id === editOut.id) : -1;
              if (k < 0) outputs.push(item);
              else outputs[k] = item;
              return { ...cur, outputs };
            });
            if (ok) setEditOut(null);
          }}
        />
      )}
      {yt && (
        <YoutubeEditor
          value={{ ...NO_YOUTUBE, ...(data.youtube ?? {}) }}
          base={{ ...NO_YOUTUBE, ...((server?.youtube as YoutubeCfg | null) ?? {}) }}
          ytdlp={data.ytdlp ?? null}
          busy={saving}
          onClose={() => setYt(false)}
          onSave={async (y) => {
            if (await save((cur) => ({ ...cur, youtube: y }))) setYt(false);
          }}
        />
      )}
    </>
  );
}

// ---------- Les bandeaux et leurs fenêtres ----------

/** L'image d'une source (`fmt` : son format en surimpression). */
function inPic(x: Input, fmt?: string | null) {
  const st = x.status;
  const wait = x.enabled && settling(st);
  return (
    <Preview src={`/api/streams/inputs/${enc(x.id)}/preview.jpg`} on={st?.state === 'running'} empty={x.enabled ? t('No picture') : t('Off')} wait={wait ? t('Reception in progress') : null}>
      {fmt && <span className="core-fm-fmt">{fmt}</span>}
    </Preview>
  );
}

function inView(x: Input) {
  const st = x.status;
  const wait = x.enabled && settling(st);
  const reserve = st?.state === 'running' && st.reserveMs != null ? t('{n} s ahead', { n: (st.reserveMs / 1000).toFixed(0) }) : null;
  const state = !x.enabled ? { text: t('Off') } : wait ? { text: t('Reception in progress') } : stateOf(st?.state, t('Receiving'));
  const from = [proto(x.url), st?.format, st?.state === 'running' ? `${st.fps} ${t('fps')}` : null, reserve].filter(Boolean).join(' · ');
  const pic = inPic(x);
  // Ses essences : ce qui est reçu (vidéo, son), sinon la vidéo attendue.
  const parts = (st?.state === 'running' && st.source?.length ? st.source : ['Video: ']).map((d, i) => ({ key: String(i), name: /^Audio/.test(d) ? t('Audio') : t('Video'), what: codec(d) || undefined }));
  return { st, state, from, pic, parts };
}

type Gone = { gone: boolean; fresh?: boolean; onDelete: () => void; onRestore: () => void };

function InBand({ x, dirty, fresh, gone, onOpen, onDelete, onRestore }: { x: Input; dirty?: boolean; onOpen: () => void } & Gone) {
  const v = inView(x);
  const s = useSource(`stream-in/${x.id}`);
  return (
    <Band
      pic={v.pic}
      src={`stream-in/${x.id}`}
      name={<SourceName k={`stream-in/${x.id}`} name={x.name} />}
      from={v.from}
      tone={v.state.tone}
      state={v.state.text}
      use={<Plugins list={(s?.usedBy ?? []).map((id) => ({ id }))} none="—" />}
      dirty={dirty}
      fresh={fresh}
      gone={gone}
      onDelete={onDelete}
      onRestore={onRestore}
      on={x.enabled}
      lanes={v.parts.map((p, i) => (
        <Lane key={p.key} title={p.name} what={p.what}>
          {i === 0 && <LaneAddr tone={v.state.tone}>{x.url}</LaneAddr>}
        </Lane>
      ))}
      sw={<SourceSw k={`stream-in/${x.id}`} />}
      onOpen={onOpen}
    />
  );
}

/** La fenêtre d'une source IP : son adresse et les réglages de son protocole, directement. */
function InWindow({ x, base, onClose, onSave, onDelete, onDuplicate }: { x: Input; base?: { url: string; opts?: ProtoOpts }; onClose: () => void; onSave: (v: Input) => Promise<boolean>; onDelete: () => void; onDuplicate: () => void }) {
  const v = inView(x);
  const [d, setD] = useState<Input>(x);
  const set = <K extends keyof Input>(k: K, val: Input[K]) => setD((cur) => ({ ...cur, [k]: val }));
  const fmt = v.st?.state === 'running' ? v.st.format : null;
  return (
    <SourceWindow
      k={`stream-in/${x.id}`}
      name={x.name}
      tag={`IP · ${proto(x.url)}`}
      tone={v.state.tone}
      state={v.state.text}
      media={inPic(x, fmt)}
      info={
        <>
          {v.from && <FlowLine label={t('Received')}>{v.from}</FlowLine>}
          {v.st?.state === 'running' && v.parts.map((p) => p.what && <FlowLine key={p.key} label={p.name}>{p.what}</FlowLine>)}
          {x.relayUrl && (
            <FlowLine label={t('Original')}>
              <span className="st-mono">{x.relayUrl}</span>
            </FlowLine>
          )}
          {x.enabled && v.st?.error && <p className="core-warn core-fm-err">{friendly(v.st.error)}</p>}
        </>
      }
      limits="stream"
      valid={!!d.url.trim()}
      actions={
        <button type="button" className="st-btn ghost" onClick={onDuplicate}>
          {t('Duplicate')}
        </button>
      }
      onSave={() => onSave(d)}
      onDelete={onDelete}
      onClose={onClose}
    >
      <ProtoFields url={d.url} opts={d.opts ?? {}} output={false} kinds={IN_KINDS} base={base && { url: base.url, opts: base.opts ?? {} }} onUrl={(u) => set('url', u)} onOpts={(o) => set('opts', o)} />
      {/^https?:\/\//.test(d.url) && d.url.includes('.m3u8') && (
        <HlsVariant
          url={d.url}
          value={d.opts?.hlsVariant ?? ''}
          onChange={(h) => set('opts', { ...(d.opts ?? {}), hlsVariant: h })}
          changed={base ? differs(d.opts?.hlsVariant ?? '', base.opts?.hlsVariant ?? '', (h) => set('opts', { ...(d.opts ?? {}), hlsVariant: h }), (h) => (h ? t('Variant {n}', { n: Number(h) + 1 }) : t('The best (highest bit rate)'))) : undefined}
        />
      )}
    </SourceWindow>
  );
}

function outView(o: Output, on: boolean) {
  const st = o.status;
  const ds = st?.destinations[0];
  const state = !on ? { text: t('Cut') } : ds && ds.state !== 'running' ? stateOf(ds.state, '') : stateOf(st?.state, st?.live ? (ds && ds.kbps > 0 ? `${t('On air')} · ${Math.round(ds.kbps)} kb/s` : t('On air')) : t('Black on air'));
  const pic = <Preview src={`/api/streams/outputs/${enc(o.id)}/preview.jpg`} on={!!st?.live} empty={st && !st.live ? t('Black and silence') : on ? t('No picture') : t('Off')} />;
  const addr = o.servedUrl ? full(o.servedUrl) : o.url;
  const video = [st?.encoder?.toUpperCase(), o.format || st?.format, `${Math.round(o.videoKbps / 100) / 10} Mb/s`].filter(Boolean).join(' · ');
  const audio = `${o.audioKbps} kb/s`;
  const error = on ? (ds?.error ? friendly(ds.error) : st?.error ? friendly(st.error) : null) : null;
  return { st, state, pic, addr, video, audio, error };
}

function OutBand({ o, dirty, fresh, gone, on, busy, sources, onToggle, onOpen, onDelete, onRestore }: { o: Output; dirty?: boolean; on: boolean; busy: boolean; sources: StreamsView['sources']; onToggle: (on: boolean) => void; onOpen: () => void } & Gone) {
  const v = outView(o, on);
  return (
    <Band
      pic={v.pic}
      name={o.name}
      from={proto(o.url)}
      tone={v.state.tone}
      state={v.state.text}
      use={<DestUse id={o.id} sources={sources} />}
      dirty={dirty}
      fresh={fresh}
      gone={gone}
      onDelete={onDelete}
      onRestore={onRestore}
      on={on}
      lanes={
        <>
          <Lane title={t('Video')} what={v.video}>
            <LaneAddr tone={v.state.tone}>{v.addr}</LaneAddr>
          </Lane>
          <Lane title={t('Audio')} what={v.audio} />
        </>
      }
      sw={<DestSwitch id={o.id} name={o.name} on={on} disabled={busy} onChange={onToggle} />}
      onOpen={onOpen}
    />
  );
}

function OutModal({ o, on, busy, sources, onToggle, onSaved, onClose, onEdit, onDelete }: { o: Output; on: boolean; busy: boolean; sources: StreamsView['sources']; onToggle: (on: boolean) => void; onSaved: () => void; onClose: () => void; onEdit: () => void; onDelete: () => void }) {
  const v = outView(o, on);
  const st = v.st;
  return (
    <BandModal
      name={o.name}
      tone={v.state.tone}
      state={v.state.text}
      sw={<DestSwitch id={o.id} name={o.name} on={on} disabled={busy} onChange={onToggle} />}
      media={v.pic}
      onClose={onClose}
      onDelete={onDelete}
      actions={
        <button type="button" className="st-btn primary" onClick={onEdit}>
          {t('Edit')}
        </button>
      }
    >
      <FeedBlock id={o.id} sources={sources} onSaved={onSaved} />
      {st?.repeats || st?.drops ? <FlowLine label={t('Repeated / dropped')}>{`${st.repeats ?? 0} / ${st.drops ?? 0}`}</FlowLine> : null}
      <FluidityLine p={st?.fluidity} />
      <EssenceTable
        heads={[t('Address')]}
        rows={[
          {
            key: 'v',
            name: t('Video'),
            what: v.video,
            cells: [
              {
                tone: v.state.tone,
                text: o.servedUrl ? (
                  <a href={o.servedUrl} target="_blank" rel="noreferrer">
                    {v.addr} <ExternalLink size={11} />
                  </a>
                ) : (
                  v.addr
                ),
              },
            ],
          },
          { key: 'a', name: t('Audio'), what: v.audio, cells: [{ tone: v.state.tone, text: '—' }] },
        ]}
      />
      {v.error && <p className="core-warn core-fm-err">{v.error}</p>}
    </BandModal>
  );
}

/** Les clients dont yt-dlp peut se faire passer, avec ce qu'ils permettent. */
const YT_CLIENTS: { value: string; label: string; sub: string }[] = [
  { value: '', label: 'Automatic', sub: 'yt-dlp’s choice (advised to begin with)' },
  { value: 'tv', label: 'TV', sub: 'A television’s app: often let through without a PO Token' },
  { value: 'web_safari', label: 'Web (Safari)', sub: 'Safari on a computer: lives in HLS' },
  { value: 'mweb', label: 'Mobile web', sub: 'The mobile site: works with a PO Token' },
  { value: 'web', label: 'Web', sub: 'The computer site: needs a PO Token today' },
  { value: 'ios', label: 'iOS', sub: 'The iPhone app' },
  { value: 'android_vr', label: 'Android VR', sub: 'The headsets’ app: no account' },
];

/** Ce que yt-dlp utilise pour que YouTube laisse ce serveur lire ses directs. */
function YoutubeEditor({ value, base, ytdlp, busy, onClose, onSave }: { value: YoutubeCfg; base?: YoutubeCfg; ytdlp: string | null; busy: boolean; onClose: () => void; onSave: (v: YoutubeCfg) => void }) {
  const [y, setY] = useState<YoutubeCfg>(value);
  const set = (p: Partial<YoutubeCfg>) => setY((cur) => ({ ...cur, ...p }));
  const ch = windowMarks<YoutubeCfg>(y, base, (k, v) => set({ [k]: v } as Partial<YoutubeCfg>));
  const importCookies = (file: File | undefined) => {
    if (file) void file.text().then((text) => set({ cookies: text }));
  };
  return (
    <Modal
      wide
      title={t('YouTube lives')}
      icon={<MonitorPlay size={16} />}
      onClose={onClose}
      onSubmit={() => onSave(y)}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy}>
            {t('OK')}
          </button>
        </>
      }
    >
      {!ytdlp && <p className="core-warn">{t('yt-dlp is not on this server: run the installer again (it puts it in the data folder and keeps it up to date).')}</p>}
      <Field
        label={t('Cookies of a signed-in account')}
        group
        changed={ch('cookies', hidden)}
        hint={t('The most effective: YouTube lets a signed-in account through. In a private window, sign in to YouTube (an account made for this), export its cookies.txt (extension “Get cookies.txt LOCALLY”), close the window and import the file here.')}
      >
        {y.cookies === MASK ? (
          <span className="st-badge ok">{t('Cookies saved')}</span>
        ) : (
          <textarea rows={4} className="st-mono" value={y.cookies} spellCheck={false} placeholder="# Netscape HTTP Cookie File" onChange={(e) => set({ cookies: e.target.value })} />
        )}
        <div className="st-row">
          <label className="st-btn small">
            {t('Import cookies.txt')}
            <input type="file" accept=".txt,text/plain" hidden onChange={(e) => importCookies(e.target.files?.[0])} />
          </label>
          {!!y.cookies && (
            <button type="button" className="st-btn small ghost" onClick={() => set({ cookies: '' })}>
              {t('Remove')}
            </button>
          )}
        </div>
      </Field>
      <Field label={t('YouTube client')} group changed={ch('client', (c) => t(YT_CLIENTS.find((x) => x.value === c)?.label ?? String(c)))} hint={t('The application yt-dlp passes for. YouTube treats them differently: when it refuses one, another may be let through.')}>
        <Dropdown value={y.client} options={YT_CLIENTS.map((c) => ({ value: c.value, label: t(c.label), sub: t(c.sub) }))} onChange={(v) => set({ client: v })} />
      </Field>
      <FieldGrid two>
        <Field label={t('PO Token')} changed={ch('poToken', hidden)} hint={t('Given as is, or as “web.gvs+TOKEN”. Made in a browser where YouTube plays; lasts a few hours to a few days.')}>
          <input type="password" className="st-mono" value={y.poToken} autoComplete="off" placeholder={t('Optional')} spellCheck={false} onFocus={(e) => y.poToken === MASK && e.target.select()} onChange={(e) => set({ poToken: e.target.value })} />
        </Field>
        <Field label={t('Visitor data')} changed={ch('visitorData')} hint={t('Only without cookies.')}>
          <input className="st-mono" value={y.visitorData} placeholder={t('Optional')} spellCheck={false} onChange={(e) => set({ visitorData: e.target.value })} />
        </Field>
      </FieldGrid>
      <Field label={t('Proxy')} changed={ch('proxy', hidden)} hint={t('YouTube refuses some addresses (data centres especially): through a proxy, it sees another one. For YouTube only.')}>
        <input className="st-mono" value={y.proxy} placeholder="socks5://user:password@host:1080" spellCheck={false} onFocus={(e) => y.proxy === MASK && e.target.select()} onChange={(e) => set({ proxy: e.target.value })} />
      </Field>
      <p className="st-muted">{t('The settings apply from the next reading of each live.')}</p>
    </Modal>
  );
}

interface HlsVariantInfo {
  index: number;
  bandwidth: number;
  resolution?: string | null;
  frameRate?: number | null;
  codecs?: string | null;
  name?: string | null;
}

/** La variante d'un flux HLS : celles du master playlist (lu par le Core), la meilleure par défaut. */
function HlsVariant({ url, value, onChange, changed }: { url: string; value: string; onChange: (v: string) => void; changed?: FieldChange }) {
  const [list, setList] = useState<HlsVariantInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let dead = false;
    setList(null);
    setError(null);
    const timer = setTimeout(() => {
      api<{ variants: HlsVariantInfo[] }>('GET', `/api/streams/hls-variants?url=${encodeURIComponent(url)}`)
        .then((r) => !dead && setList(r.variants))
        .catch((e) => !dead && setError(friendly(e)));
    }, 500);
    return () => {
      dead = true;
      clearTimeout(timer);
    };
  }, [url]);
  const label = (x: HlsVariantInfo) => [x.name, x.resolution, x.frameRate ? `${Math.round(x.frameRate * 100) / 100} i/s` : null, x.bandwidth ? `${(x.bandwidth / 1e6).toFixed(1)} Mb/s` : null].filter(Boolean).join(' · ');
  if (error) return <p className="st-muted core-note">{t('The HLS playlist cannot be read: {why}', { why: error })}</p>;
  if (!list) return <p className="st-muted core-note">{t('Reading the HLS playlist…')}</p>;
  if (list.length === 0) return <p className="st-muted core-note">{t('A single HLS stream (no variants).')}</p>;
  return (
    <Field label={t('Variant received')} group changed={changed}>
      <Dropdown
        value={value}
        options={[
          { value: '', label: t('The best (highest bit rate)'), sub: label(list.reduce((a, b) => (b.bandwidth > a.bandwidth ? b : a))) },
          ...list.map((x) => ({ value: String(x.index), label: label(x) || t('Variant {n}', { n: x.index + 1 }), sub: x.codecs ?? undefined })),
        ]}
        onChange={onChange}
      />
    </Field>
  );
}

/** Déclare une destination (nom, protocole, adresse, format) ; ce qui l'alimente se choisit dans sa
 * fenêtre. */
function OutputEditor({ value, base, busy, onClose, onSave }: { value: Output; base?: Output; busy: boolean; onClose: () => void; onSave: (v: Output) => void }) {
  const [v, setV] = useState<Output>(value);
  const set = <K extends keyof Output>(k: K, x: Output[K]) => setV((cur) => ({ ...cur, [k]: x }));
  const ch = windowMarks<Output>(v, base, set);
  const kind = kindOf(v.url);
  const valid = v.name.trim() && kind && (SERVED.includes(kind) || v.url.split('://')[1]?.trim());
  return (
    <Modal
      title={value.name ? t('Edit {name}', { name: value.name }) : t('New flow')}
      icon={<ArrowUpFromLine size={16} />}
      wide
      onClose={onClose}
      onSubmit={() => onSave(v)}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !valid}>
            {t('OK')}
          </button>
        </>
      }
    >
      <Field label={t('Name')} changed={ch('name')}>
        <input value={v.name} placeholder={t('YouTube, CDN…')} onChange={(e) => set('name', e.target.value)} />
      </Field>
      <ProtoFields
        url={v.url}
        opts={v.opts ?? {}}
        output
        kinds={OUT_KINDS}
        served={value.url === v.url ? value.servedUrl : null}
        base={base && { url: base.url, opts: base.opts ?? {} }}
        onUrl={(u) => set('url', u)}
        onOpts={(o) => set('opts', o)}
        extra={
          v.url === 'html5' ? (
            <FieldGrid two>
              <Field label={t('Web address')} changed={ch('path')}>
                <div className="core-path">
                  <span className="st-mono st-muted">/output/</span>
                  <input className="st-mono" value={v.path ?? ''} placeholder={value.id || slugOf(v.name) || 'programme'} onChange={(e) => set('path', e.target.value.replace(/[^A-Za-z0-9_\-/]/g, ''))} />
                </div>
              </Field>
              <Field label={t('Background')} group changed={ch('background', (b) => b || t('Transparent'))}>
                <div className="core-bg">
                  <Switch checked={!v.background} onChange={(x) => set('background', x ? '' : '#000000')} label={t('Transparent')} />
                  {!!v.background && <input type="color" value={/^#[0-9a-fA-F]{6}$/.test(v.background) ? v.background : '#000000'} onChange={(e) => set('background', e.target.value)} aria-label={t('Background')} />}
                </div>
              </Field>
            </FieldGrid>
          ) : (
            (v.url.startsWith('rtmp') || v.key) && (
              <Field label={t('Stream key')} changed={ch('key', hidden)}>
                <input className="st-mono" type="password" autoComplete="off" value={v.key} onFocus={(e) => v.key === MASK && e.target.select()} onChange={(e) => set('key', e.target.value)} />
              </Field>
            )
          )
        }
      />
      <FieldGrid two>
        <Field label={t('Video sent')} group changed={ch('format', (f) => f || t('As the source'))}>
          <Dropdown value={v.format} options={[{ value: '', label: t('As the source') }, ...OUT_FORMATS.map((x) => ({ value: x, label: x }))]} onChange={(x) => set('format', x)} />
        </Field>
        <Field label={t('Encoder')} group changed={ch('encoder', (e) => (e === 'auto' ? t('Auto (GPU)') : e === 'nvenc' ? 'NVENC' : e === 'vaapi' ? 'VA-API' : String(e)))}>
          <Segmented<Output['encoder']>
            value={v.encoder}
            onChange={(x) => set('encoder', x)}
            options={[
              { value: 'auto', label: t('Auto (GPU)') },
              { value: 'nvenc', label: 'NVENC' },
              { value: 'vaapi', label: 'VA-API' },
              { value: 'x264', label: 'x264' },
            ]}
          />
        </Field>
      </FieldGrid>
      <FieldGrid two>
        <Marked changed={ch('videoKbps', (n) => `${n} kb/s`)}>
          <NumberField label={t('Video bitrate')} value={v.videoKbps} onChange={(x) => set('videoKbps', x)} step={500} min={300} max={100000} suffix="kb/s" />
        </Marked>
        <Marked changed={ch('audioKbps', (n) => `${n} kb/s`)}>
          <NumberField label={t('Audio bitrate')} value={v.audioKbps} onChange={(x) => set('audioKbps', x)} step={32} min={32} max={512} suffix="kb/s" />
        </Marked>
      </FieldGrid>
    </Modal>
  );
}

// ---------- Nouveau flux, par type ----------

/** Une clé de flux RTMP : « k7f2-9qx1 ». */
function newKey(): string {
  const a = 'abcdefghijkmnpqrstuvwxyz23456789';
  const pick = (n: number) => Array.from(crypto.getRandomValues(new Uint8Array(n)), (b) => a[b % a.length]).join('');
  return `${pick(4)}-${pick(4)}`;
}

/** « 10.0.0.12:9000 » ou « srt://10.0.0.12:9000 » : l'adresse avec son protocole. */
const withScheme = (scheme: string, v: string) => {
  const x = v.trim();
  if (!x) return '';
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(x) ? x : `${scheme}://${x}`;
};

/** Un port libre à partir de `from`, que n'écoute aucune autre source de ces flux. */
function freePort(from: number, urls: string[]): number {
  const used = new Set(urls.map((u) => Number(/:(\d+)(\/|$)/.exec(u.split('://')[1] ?? '')?.[1] ?? 0)));
  let p = from;
  while (used.has(p)) p++;
  return p;
}

const AUDIO_KBPS = [96, 128, 192, 256, 320];

/** La fenêtre « Nouveau flux » d'un type : seulement ce que ce type demande (`onType` : le type
 *  se choisit aussi dans la fenêtre). */
function NewStream({ out, type, label, data, busy, onClose, onInput, onOutput, onType }: {
  out: boolean;
  type: Tab;
  label: string;
  data: StreamsView;
  busy: boolean;
  onClose: () => void;
  onInput: (v: Input) => void;
  onOutput: (v: Output) => void;
  onType?: (t: Tab) => void;
}) {
  const hw = useHardware();
  const urls = [...data.inputs.map((x) => x.url), ...data.outputs.map((x) => x.url)];
  const [name, setName] = useState('');
  const [listen, setListen] = useState(!out);
  const [addr, setAddr] = useState('');
  const [port, setPort] = useState(() => freePort(out ? 9100 : 9000, urls));
  const [latency, setLatency] = useState(120);
  const [secret, setSecret] = useState('');
  const [transport, setTransport] = useState<'tcp' | 'udp'>('tcp');
  const [iface, setIface] = useState('');
  const [ttl, setTtl] = useState(16);
  const [profile, setProfile] = useState<'simple' | 'main'>('main');
  const [segment, setSegment] = useState(2);
  const [format, setFormat] = useState('');
  const [mbps, setMbps] = useState(6);
  const [audio, setAudio] = useState(192);
  // RTMP reçu : le Core écoute ; l'adresse et la clé à donner à qui pousse le flux.
  const [key] = useState(newKey);
  const rtmpPort = freePort(1935, data.inputs.filter((x) => x.url.startsWith('rtmp')).map((x) => x.url));
  const host = location.hostname;
  const id = slug(name, [...data.inputs.map((x) => x.id), ...data.outputs.map((x) => x.id)]);
  const nics = (hw?.[0].nics ?? []).filter((n) => n.ipv4.length > 0);
  const ifaces = [{ value: '', label: t('Automatic') }, ...nics.map((n) => ({ value: n.ipv4[0].split('/')[0], label: `${n.name} · ${n.ipv4[0].split('/')[0]}` }))];
  const ms = (v: number, set: (v: number) => void) => <Num value={v} onChange={set} unit="ms" max={10000} />;
  const pass = <input type="password" className="st-mono" autoComplete="new-password" value={secret} placeholder="—" onChange={(e) => setSecret(e.target.value)} />;
  const modeSeg = (
    <Segmented<'l' | 'c'>
      value={listen ? 'l' : 'c'}
      onChange={(v) => setListen(v === 'l')}
      options={
        out
          ? [
              { value: 'c', label: t('Caller') },
              { value: 'l', label: t('Listener') },
            ]
          : [
              { value: 'l', label: t('Listener') },
              { value: 'c', label: t('Caller') },
            ]
      }
    />
  );
  const addrIn = (ph: string) => <input className="st-mono" value={addr} placeholder={ph} onChange={(e) => setAddr(e.target.value)} />;
  const ifaceRow = (
    <Row label={t('Interface')}>
      <Dropdown value={iface} options={ifaces} onChange={setIface} />
    </Row>
  );
  const srtSecretOk = !secret || (secret.length >= 10 && secret.length <= 79);
  // Ce que demande chaque type, et le flux qui en sort.
  let fields: React.ReactNode = null;
  let url = '';
  let opts: ProtoOpts = {};
  let ok = true;
  const t0 = type;
  if (t0 === 'srt') {
    fields = (
      <>
        <Row label={t('Mode')}>{modeSeg}</Row>
        {listen ? (
          <Row label={t('Port')}>
            <Num value={port} onChange={setPort} max={65535} />
          </Row>
        ) : (
          <Row label={t('Address')}>{addrIn(out ? 'srt://cdn.example.net:9000' : 'srt://10.0.0.80:9000')}</Row>
        )}
        <Row label={t('Latency')}>{ms(latency, setLatency)}</Row>
        <Row label={t('Passphrase')}>{pass}</Row>
      </>
    );
    url = listen ? `srt://:${port}` : withScheme('srt', addr);
    opts = { srtMode: listen ? 'listener' : 'caller', srtLatencyMs: latency, srtPassphrase: secret };
    ok = (listen ? port > 0 : !!addr.trim()) && srtSecretOk;
  } else if (t0 === 'rtmp' && !out) {
    const server = `rtmp://${host}${rtmpPort === 1935 ? '' : `:${rtmpPort}`}/live`;
    fields = (
      <>
        <Row label={t('Address')}>
          <CopyValue value={server} />
        </Row>
        <Row label={t('Key')}>
          <CopyValue value={key} />
        </Row>
      </>
    );
    url = `rtmp://0.0.0.0:${rtmpPort}/live/${key}`;
    opts = { rtmpListen: true };
  } else if (t0 === 'rtmp') {
    fields = (
      <>
        <Row label={t('Server')}>{addrIn('rtmps://…')}</Row>
        <Row label={t('Key')}>{pass}</Row>
      </>
    );
    url = withScheme('rtmp', addr);
    ok = /^rtmps?:\/\/.+/.test(url);
  } else if (t0 === 'rtsp') {
    fields = (
      <>
        <Row label="URL">{addrIn('rtsp://')}</Row>
        <Row label={t('Transport')}>
          <Segmented<'tcp' | 'udp'> value={transport} onChange={setTransport} options={[{ value: 'tcp', label: 'TCP' }, { value: 'udp', label: 'UDP' }]} />
        </Row>
      </>
    );
    url = withScheme('rtsp', addr);
    opts = { rtspTransport: transport };
    ok = !!addr.trim();
  } else if (t0 === 'https') {
    fields = <Row label="URL">{addrIn('https://…/index.m3u8')}</Row>;
    url = withScheme('https', addr);
    ok = /^https?:\/\/.+/.test(url) && !isYoutube(url);
  } else if (t0 === 'youtube') {
    fields = <Row label="URL">{addrIn('https://www.youtube.com/watch?v=…')}</Row>;
    url = withScheme('https', addr);
    ok = isYoutube(url);
  } else if (t0 === 'udp' || t0 === 'rtp') {
    fields = (
      <>
        <Row label={t('Address')}>{addrIn(t0 === 'udp' ? '239.1.0.1:1234' : '239.1.0.1:5004')}</Row>
        {ifaceRow}
        {out && (
          <Row label="TTL">
            <Num value={ttl} onChange={setTtl} max={255} />
          </Row>
        )}
      </>
    );
    const a = addr.trim().replace(/^[a-z]+:\/\/@?/i, '');
    url = a ? `${t0}://${out ? '' : '@'}${a}` : '';
    opts = { localAddress: iface, ...(out ? { ttl } : {}) };
    ok = /^[^:\s]+:\d+$/.test(a);
  } else if (t0 === 'rist') {
    fields = (
      <>
        <Row label={t('Address')}>{addrIn(out ? 'rist://10.0.0.80:8000' : 'rist://@:8000')}</Row>
        <Row label={t('Profile')}>
          <Segmented<'simple' | 'main'> value={profile} onChange={setProfile} options={[{ value: 'simple', label: 'Simple' }, { value: 'main', label: 'Main' }]} />
        </Row>
        {profile === 'main' && <Row label={t('Secret')}>{pass}</Row>}
      </>
    );
    url = withScheme('rist', addr);
    opts = { ristProfile: profile, ristSecret: profile === 'main' ? secret : '' };
    ok = !!addr.trim();
  } else if (t0 === 'hls') {
    fields = (
      <>
        <Row label={t('Link')}>
          <CopyValue value={`${location.origin}/hls/${id}/index.m3u8`} />
        </Row>
        <Row label={t('Segments')}>
          <Num value={segment} onChange={setSegment} unit="s" max={30} />
        </Row>
      </>
    );
    url = 'hls';
    opts = { hlsSegmentS: segment };
  } else if (t0 === 'html5') {
    fields = (
      <Row label={t('Link')}>
        <CopyValue value={`${location.origin}/output/${id}`} />
      </Row>
    );
    url = 'html5';
  }
  const create = () => {
    const n = name.trim();
    if (out) {
      onOutput({ id: '', name: n, enabled: false, source: '', format, videoKbps: Math.round(mbps * 1000), audioKbps: audio, encoder: 'auto', url, key: t0 === 'rtmp' ? secret : '', opts });
    } else {
      onInput({ id: '', name: n, url, enabled: true, format: '', relay: true, relayPort: 0, opts });
    }
  };
  return (
    <NewFlowModal
      title={t('New {type} flow', { type: label })}
      sub={out ? t('Destination') : t('Source')}
      icon={<Globe size={16} />}
      valid={!!name.trim() && ok && !!url && (!out || mbps > 0)}
      busy={busy}
      onClose={onClose}
      onCreate={create}
    >
      {onType && (
        <Row label={t('Type')}>
          <Dropdown value={type} options={(out ? DST_TABS : SRC_TABS).map(([value, label]) => ({ value, label }))} onChange={(v) => onType(v as Tab)} />
        </Row>
      )}
      <Row label={t('Name')}>
        <input value={name} placeholder={t('Name of the flow')} onChange={(e) => setName(e.target.value)} />
      </Row>
      {fields}
      {out && (
        <>
          <Sep />
          <Row label={t('Video')}>
            <span className="fx-line">
              <span className="fx-tag">H.264</span>
              <Dropdown value={format} options={[{ value: '', label: t('As the source') }, ...OUT_FORMATS.map((x) => ({ value: x, label: x }))]} onChange={setFormat} />
              <Num value={mbps} onChange={setMbps} unit="Mb/s" max={100} />
            </span>
          </Row>
          <Row label={t('Audio')}>
            <Dropdown value={String(audio)} options={AUDIO_KBPS.map((k) => ({ value: String(k), label: `AAC · ${k} kb/s` }))} onChange={(v) => setAudio(Number(v))} />
          </Row>
        </>
      )}
    </NewFlowModal>
  );
}
