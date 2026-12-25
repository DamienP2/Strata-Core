// Les flux IP : les protocoles, leur adresse et les champs de chacun.
import { useEffect, useState } from 'react';
import { ExternalLink } from 'lucide-react';
import { Dropdown, Field, FieldGrid, formatNumber, Segmented, Switch, t, type FieldChange } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { differs, hidden, windowMarks } from '../../changes/Marks';
import type { ProtoOpts } from './model';

export const MASK = '••••••••';
type Net = 'srt' | 'rtmp' | 'rtmps' | 'rtsp' | 'https' | 'udp' | 'rtp' | 'rist';

/** `hls` et `html5` : servis par le Core (pas d'adresse) ; `youtube` : une page de direct lue par yt-dlp. */
export type Kind = Net | 'hls' | 'html5' | 'youtube';

export const SERVED: Kind[] = ['hls', 'html5'];
const NET_LABEL: Record<Net, string> = { srt: 'SRT', rtmp: 'RTMP', rtmps: 'RTMPS', rtsp: 'RTSP', https: 'HLS', udp: 'UDP (TS)', rtp: 'RTP (TS)', rist: 'RIST' };
const kindLabel = (k: Kind) => (k === 'hls' ? t('HLS served by the Core') : k === 'html5' ? t('HTML5 (browser source)') : k === 'youtube' ? 'YouTube' : NET_LABEL[k]);

/** Une page YouTube (un direct), lue par yt-dlp. */
export const isYoutube = (url: string) => /^https?:\/\/([^/?#]*\.)?(youtube\.com|youtu\.be)([/?#:]|$)/i.test(url.trim());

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

export function kindOf(url: string): Kind | null {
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
export const full = (path: string) => `${location.origin}${path}`;

const SRT_MODES = () => [
  { value: '', label: t('Auto (listener without a host)') },
  { value: 'caller', label: t('Caller') },
  { value: 'listener', label: t('Listener') },
  { value: 'rendezvous', label: t('Rendezvous') },
];

const KEY_LENS = () => [{ value: '0', label: t('Default') }, { value: '16', label: 'AES-128' }, { value: '24', label: 'AES-192' }, { value: '32', label: 'AES-256' }];

/** Le type de flux, puis l'adresse et les réglages de ce type. */
export function ProtoFields({ url, opts, output, kinds, served, onUrl, onOpts, extra, base }: {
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

export const enc = encodeURIComponent;

/** Le protocole d'une adresse, pour la montrer en clair. */
export function proto(url: string): string {
  if (isYoutube(url)) return 'YouTube';
  const s = url.split('://')[0]?.toUpperCase() ?? '';
  return s === 'HTTPS' || s === 'HTTP' ? 'HLS / HTTP' : s;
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
export function HlsVariant({ url, value, onChange, changed }: { url: string; value: string; onChange: (v: string) => void; changed?: FieldChange }) {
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
  const label = (x: HlsVariantInfo) => [x.name, x.resolution, x.frameRate ? `${formatNumber(x.frameRate)} i/s` : null, x.bandwidth ? `${formatNumber(x.bandwidth / 1e6, 1)} Mb/s` : null].filter(Boolean).join(' · ');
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
