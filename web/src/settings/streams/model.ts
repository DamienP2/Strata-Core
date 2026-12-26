// Les flux IP : leurs réglages et ce que le Core dit de chacun (`GET /api/streams`).
import { t } from '@strata/ui';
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
