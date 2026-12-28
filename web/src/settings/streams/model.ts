// Les flux IP : leurs réglages et ce que le Core dit de chacun (`GET /api/streams`).
import { t, tn } from '@strata/ui';
import type { Fluidity } from '../hardware/fluidity';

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
export function settling(st: InputStatus | null | undefined) {
  return st?.state === 'starting' || (st?.state === 'running' && !!st.settling);
}

export interface Input {
  id: string;
  name: string;
  url: string;
  enabled: boolean;
  format: string;
  relay: boolean;
  relayPort: number;
  opts?: ProtoOpts;
  /** Elle passe par Strata Gate : lequel, et au bout de combien d'heures elle se ferme (0 : jamais). */
  gate?: { id: string; hours: number };
  /** Ce qui l'empêche d'arriver par Gate ; quand elle se ferme (secondes Unix). */
  gateError?: string | null;
  closesAt?: number | null;
  mxlFlow?: string;
  relayUrl?: string | null;
  status?: InputStatus | null;
}

/** Les réglages propres au protocole (vide ou 0 : par défaut). */
export interface ProtoOpts {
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

export interface Output {
  id: string;
  name: string;
  enabled: boolean;
  source: string;
  format: string;
  videoKbps: number;
  audioKbps: number;
  encoder: 'auto' | 'nvenc' | 'vaapi' | 'x264';
  /** HLS et HTML5 : toujours `h264`. */
  codec: 'h264' | 'hevc' | 'hevc10';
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
export interface YoutubeCfg {
  cookies: string;
  client: string;
  poToken: string;
  visitorData: string;
  proxy: string;
}

export const NO_YOUTUBE: YoutubeCfg = { cookies: '', client: '', poToken: '', visitorData: '', proxy: '' };

export interface StreamsView {
  ffmpeg?: string | null;
  /** yt-dlp (les directs YouTube), s'il est sur le serveur. */
  ytdlp?: string | null;
  youtube?: YoutubeCfg;
  inputs: Input[];
  outputs: Output[];
}

/** Quand se ferme une entrée par Gate, en heures (0 : quand on la coupe). */
export const closings = () => [
  ...[1, 4, 12, 24].map((n) => ({ value: String(n), label: tn(n, 'After {n} hour', 'After {n} hours') })),
  { value: '0', label: t('When I cut it') },
];

/** Ce qu'on donne à qui envoie une source par Gate : l'adresse, puis la clé ou le mot de passe. */
export function toGive(x: Input, host: string): { address: string; key?: string; password?: string } | null {
  const m = /^([a-z]+):\/\/(?:@|0\.0\.0\.0)?(?::(\d+))?(\/[^?]*)?/i.exec(x.url);
  if (!m) return null;
  const o = x.opts ?? {};
  if (m[1] === 'rtmp' && (o.rtmpListen || x.url.startsWith('rtmp://0.0.0.0'))) {
    const [app, key] = (m[3] ?? '').split('/').filter(Boolean);
    return { address: `rtmp://${host}/${app ?? ''}`, key };
  }
  if ((m[1] === 'srt' && o.srtMode === 'listener' && m[2]) || (m[1] === 'rist' && m[2])) return { address: `${m[1]}://${host}:${m[2]}`, password: m[1] === 'srt' ? o.srtPassphrase : o.ristSecret };
  return null;
}

type Tone = 'ok' | 'warn' | 'bad';

export function stateOf(s: State | undefined, running: string): { tone?: Tone; text: string } {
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
export function codec(desc: string): string {
  const parts = desc
    .replace(/^(Video|Audio):\s*/, '')
    .replace(/\s*\(\[[^)]*\)/g, '')
    .replace(/\s*\[[^\]]*\]/g, '')
    .split(/,\s*(?![^(]*\))/);
  return parts.filter((p, i) => i === 0 || /\d+x\d+|fps|Hz|stereo|mono|5\.1/.test(p)).join(', ');
}
