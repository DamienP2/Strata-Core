// Maquette : une seule fenêtre pour toutes les sources (2110, SDI, NDI, IP, mire), faite avec les vrais
// composants et le vrai CSS du Core. Les données sont fausses ; l'aperçu est dessiné en direct.
// Construite par docs/maquettes/build-source-app.mjs en un seul fichier : docs/maquettes/source.html.
import { StrictMode, useEffect, useRef, useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { ArrowLeftRight, Cable, Copy, FileText, FileUp, Globe, ImagePlus, Plus, Radio, Rainbow, RefreshCw, Waves } from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { DialogHost, Dropdown, Field, FieldGrid, Modal, NavItem, NavSection, Segmented, SidePage, Switch, Toasts, TopBar, Vu, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme } from '@strata/ui';
import { fr } from '../src/fr';
import { Band, BandState, Bands, Lane, LaneAddr } from '../src/settings/FlowBand';
import { FlowLine } from '../src/settings/FlowCard';
import { PageHero } from '../src/settings/PageHero';
import { SourceLogo } from '../src/settings/SourceIdentity';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

type Kind = 'st2110' | 'sdi' | 'ndi' | 'ip' | 'mire';
type Tone = 'ok' | 'warn' | 'bad';
type Scene = 'cam' | 'ptz' | 'city' | 'mire' | null;
type Params = Record<string, string | boolean>;

interface Src {
  id: string;
  kind: Kind;
  name: string;
  label: string;
  logo: string;
  on: boolean;
  scene: Scene;
  tone?: Tone;
  state: string;
  channels: number;
  info: [string, string][];
  lanes: [string, string, string][];
  p: Params;
}

const LOGO = (txt: string, bg: string) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#fff"/><circle cx="32" cy="32" r="22" fill="${bg}"/><text x="32" y="38" text-anchor="middle" font-family="Arial" font-weight="700" font-size="17" fill="#fff">${txt}</text></svg>`)}`;

const START: Src[] = [
  { id: 's1', kind: 'sdi', name: 'Carte 1 · SDI 1', label: 'Caméra 1', logo: '', on: true, scene: 'cam', tone: 'ok', state: '1080i50', channels: 8, info: [['Connecteur', 'Carte 1 · SDI 1'], ['Format', '1080i50 · YUV 10 bits'], ['Synchro', 'Verrouillée']], lanes: [['Vidéo', '1080i50', 'SDI 1'], ['Audio', '16 canaux', 'SDI 1']], p: {} },
  { id: 's2', kind: 'sdi', name: 'Carte 1 · SDI 2', label: 'Caméra 2', logo: '', on: true, scene: 'ptz', tone: 'ok', state: '1080i50', channels: 8, info: [['Connecteur', 'Carte 1 · SDI 2'], ['Format', '1080i50 · YUV 10 bits'], ['Synchro', 'Verrouillée']], lanes: [['Vidéo', '1080i50', 'SDI 2'], ['Audio', '16 canaux', 'SDI 2']], p: {} },
  { id: 's3', kind: 'sdi', name: 'Carte 1 · SDI 3', label: '', logo: '', on: true, scene: null, tone: 'warn', state: 'Pas de signal', channels: 2, info: [['Connecteur', 'Carte 1 · SDI 3'], ['Format', '—'], ['Synchro', '—']], lanes: [['Vidéo', '', 'SDI 3']], p: {} },
  { id: 't1', kind: 'st2110', name: 'CAM-PLATEAU-1', label: 'Plateau large', logo: '', on: true, scene: 'cam', tone: 'ok', state: '1080p50 · 2022-7', channels: 8, info: [['Émetteur', 'Sony HDCU-5500'], ['Paquets perdus', '0'], ['PTP', 'Verrouillé · domaine 127']], lanes: [['Vidéo', '1080p50', '239.10.4.21:5004'], ['Audio', '8 canaux', '239.10.4.22:5004']], p: { content: 'av', nets: 'both', format: 'sdp', v_r: '239.10.4.21', v_b: '239.20.4.21', a_r: '239.10.4.22', a_b: '239.20.4.22', port: '5004', ssm_r: '10.10.4.21', ssm_b: '10.20.4.21' } },
  { id: 't2', kind: 'st2110', name: 'MICROS-PLATEAU', label: 'Micros plateau', logo: '', on: true, scene: null, tone: 'ok', state: 'Audio · 16 canaux', channels: 16, info: [['Émetteur', 'Lawo A__stage'], ['Paquets perdus', '0'], ['PTP', 'Verrouillé · domaine 127']], lanes: [['Audio', '16 canaux', '239.10.6.1:5004']], p: { content: 'a', nets: 'red', format: 'sdp', a_r: '239.10.6.1', a_b: '', port: '5004', ssm_r: '10.10.6.10', ssm_b: '' } },
  { id: 'n1', kind: 'ndi', name: 'STUDIO-A (Caméra PTZ)', label: 'PTZ studio', logo: '', on: true, scene: 'ptz', tone: 'ok', state: '1080p25 · 42 Mb/s', channels: 2, info: [['Machine', 'STUDIO-A · 10.0.3.14'], ['Version', 'NDI 6']], lanes: [['Vidéo', '1080p25', 'STUDIO-A (Caméra PTZ)'], ['Audio', '2 canaux', '']], p: { ndi: 'STUDIO-A (Caméra PTZ)', groups: 'public', bw: 'full', fps: '0' } },
  { id: 'i1', kind: 'ip', name: 'Duplex Lyon', label: '', logo: '', on: true, scene: 'city', tone: 'ok', state: '1080p25 · H.264 · 8 Mb/s', channels: 2, info: [['Reçu', '1080p25 · H.264 · AAC'], ['RTT', '38 ms'], ['Pertes', '0,02 %']], lanes: [['Vidéo', '1080p25 · H.264', 'srt://lyon.duplex.example.net:9000'], ['Audio', 'AAC · 2 canaux', '']], p: { type: 'srt', mode: 'caller', host: 'lyon.duplex.example.net', port: '9000', latency: '200', pass: 'motdepasse', decode: '', height: '0', fps: '0' } },
  { id: 'i2', kind: 'ip', name: 'Invité régie mobile', label: '', logo: '', on: true, scene: null, tone: undefined, state: 'En attente du flux', channels: 2, info: [['Reçu', '—']], lanes: [['Vidéo', '', 'rtmp://strata.local/live']], p: { type: 'rtmp', iface: '', key: 'k7Q2-v9Xe-1mPz', decode: '', height: '0', fps: '0' } },
  { id: 'i3', kind: 'ip', name: 'Chaîne partenaire', label: 'Partenaire', logo: LOGO('P', '#7c3aed'), on: true, scene: 'city', tone: 'ok', state: '720p50 · H.264', channels: 2, info: [['Reçu', '720p50 · H.264 · AAC'], ['Segments', '6 s']], lanes: [['Vidéo', '720p50 · H.264', 'https://partenaire.example.com/live/index.m3u8'], ['Audio', 'AAC · 2 canaux', '']], p: { type: 'hls', url: 'https://partenaire.example.com/live/index.m3u8', variant: '720', decode: '', height: '0', fps: '0' } },
  { id: 'm1', kind: 'mire', name: 'Mire régie', label: '', logo: '', on: true, scene: 'mire', tone: 'ok', state: '1080i50', channels: 2, info: [], lanes: [['Vidéo', '1080i50', 'Barres 75 %'], ['Audio', '2 canaux', '1 kHz · −18 dBFS']], p: { pattern: 'bars75', color: '#1e6bd6', format: '1080i50', tone: '1k', level: '-18', channels: '2', ident: true, marker: true } },
];

const KINDS: { k: Kind; label: string; icon: typeof Waves }[] = [
  { k: 'st2110', label: '2110', icon: Waves },
  { k: 'sdi', label: 'SDI', icon: Cable },
  { k: 'ndi', label: 'NDI', icon: Radio },
  { k: 'ip', label: 'IP', icon: Globe },
  { k: 'mire', label: 'Mires', icon: Rainbow },
];
const SIDE: Record<Kind, [string, string]> = { st2110: ['Receivers', 'Senders'], sdi: ['In', 'Out'], ndi: ['Sources', 'Destinations'], ip: ['Sources', 'Destinations'], mire: ['', ''] };
const PROTO: Record<string, string> = { srt: 'SRT', rtmp: 'RTMP', hls: 'HLS', rtsp: 'RTSP', udp: 'UDP / RTP', whip: 'WHIP' };
const PATTERNS: [string, string][] = [['bars75', 'Barres 75 %'], ['bars100', 'Barres 100 %'], ['smpte', 'SMPTE RP 219'], ['ramp', 'Rampe'], ['checker', 'Damier'], ['solid', 'Couleur unie'], ['black', 'Noir'], ['lipsync', 'Calage image/son']];
const TONES: [string, string][] = [['1k', '1 kHz'], ['400', '400 Hz'], ['pink', 'Bruit rose'], ['silence', 'Silence']];

const tag = (s: Src) => (s.kind === 'ip' ? `IP · ${PROTO[s.p.type as string]}` : s.kind === 'st2110' ? '2110' : s.kind === 'mire' ? 'Mire' : s.kind.toUpperCase());
const shown = (s: Src) => s.label || s.name;
const opts = (l: [string, string][]) => l.map(([value, label]) => ({ value, label }));

// ---------- L'aperçu, dessiné en direct ----------
const BARS75 = ['#bfbfbf', '#bfbf00', '#00bfbf', '#00bf00', '#bf00bf', '#bf0000', '#0000bf'];
const BARS100 = ['#fff', '#ff0', '#0ff', '#0f0', '#f0f', '#f00', '#00f'];

function drawMire(g: CanvasRenderingContext2D, W: number, H: number, t: number, p: Params, name: string) {
  const pat = p.pattern as string;
  if (pat === 'bars75' || pat === 'bars100' || pat === 'smpte') {
    (pat === 'bars100' ? BARS100 : BARS75).forEach((c, i) => {
      g.fillStyle = c;
      g.fillRect((i * W) / 7, 0, W / 7 + 1, pat === 'smpte' ? H * 0.67 : H);
    });
    if (pat === 'smpte') {
      ['#0000bf', '#131313', '#bf00bf', '#131313', '#00bfbf', '#131313', '#bfbfbf'].forEach((c, i) => {
        g.fillStyle = c;
        g.fillRect((i * W) / 7, H * 0.67, W / 7 + 1, H * 0.08);
      });
      [['#00214c', 0], ['#fff', 1], ['#32006a', 2]].forEach(([c, i]) => {
        g.fillStyle = c as string;
        g.fillRect(((i as number) * W) / 6, H * 0.75, W / 6 + 1, H);
      });
      g.fillStyle = '#131313';
      g.fillRect(W / 2, H * 0.75, W / 2, H);
    }
  } else if (pat === 'ramp') {
    const gr = g.createLinearGradient(0, 0, W, 0);
    gr.addColorStop(0, '#000');
    gr.addColorStop(1, '#fff');
    g.fillStyle = gr;
    g.fillRect(0, 0, W, H);
  } else if (pat === 'checker') {
    for (let y = 0; y < 9; y++)
      for (let x = 0; x < 16; x++) {
        g.fillStyle = (x + y) % 2 ? '#fff' : '#000';
        g.fillRect((x * W) / 16, (y * H) / 9, W / 16 + 1, H / 9 + 1);
      }
  } else if (pat === 'solid') {
    g.fillStyle = p.color as string;
    g.fillRect(0, 0, W, H);
  } else {
    g.fillStyle = '#000';
    g.fillRect(0, 0, W, H);
    if (pat === 'lipsync') {
      const ph = (t / 1000) % 1;
      if (ph < 0.04) {
        g.fillStyle = '#fff';
        g.fillRect(0, 0, W, H);
      }
      g.strokeStyle = '#fff';
      g.lineWidth = 3;
      g.beginPath();
      g.arc(W / 2, H / 2, H * 0.3, 0, Math.PI * 2);
      g.stroke();
      g.beginPath();
      g.moveTo(W / 2, H / 2);
      g.lineTo(W / 2 + Math.sin(ph * Math.PI * 2) * H * 0.3, H / 2 - Math.cos(ph * Math.PI * 2) * H * 0.3);
      g.stroke();
    }
  }
  if (p.marker) {
    g.fillStyle = '#fff';
    g.fillRect(((t / 20) % (W + 40)) - 20, H * 0.92, 14, 10);
  }
  if (p.ident) {
    g.textAlign = 'center';
    g.textBaseline = 'middle';
    g.font = `600 ${Math.round(H / 15)}px Inter, sans-serif`;
    const w = g.measureText(name).width + 24;
    g.fillStyle = 'rgba(0,0,0,.75)';
    g.fillRect(W / 2 - w / 2, H / 2 - H / 22, w, H / 11);
    g.fillStyle = '#fff';
    g.fillText(name, W / 2, H / 2 + 1);
  }
}

function drawScene(g: CanvasRenderingContext2D, W: number, H: number, t: number, kind: Scene) {
  const sky = g.createLinearGradient(0, 0, 0, H);
  sky.addColorStop(0, kind === 'city' ? '#5b7fa8' : '#20232c');
  sky.addColorStop(1, kind === 'city' ? '#c9b38f' : '#3a3f4d');
  g.fillStyle = sky;
  g.fillRect(0, 0, W, H);
  const k = W / 640;
  const pan = (kind === 'ptz' ? Math.sin(t / 2600) * 60 : Math.sin(t / 5000) * 6) * k;
  if (kind === 'city') {
    for (let i = 0; i < 14; i++) {
      const h = (80 + ((i * 53) % 130)) * k;
      g.fillStyle = i % 2 ? '#3d4a5c' : '#4b5a6e';
      g.fillRect((i * 48 - 10) * k + pan, H - h, 44 * k, h);
    }
    g.fillStyle = '#2a2f38';
    g.fillRect(0, H - 40 * k, W, 40 * k);
  } else {
    g.fillStyle = '#14161c';
    g.fillRect(0, H * 0.72, W, H);
    g.fillStyle = '#2b5fd9';
    g.fillRect(W * 0.08 + pan, H * 0.18, W * 0.34, H * 0.42);
    g.fillStyle = '#e6e8ee';
    g.font = `700 ${H / 14}px Inter, sans-serif`;
    g.textAlign = 'left';
    g.textBaseline = 'alphabetic';
    g.fillText('JOURNAL', W * 0.11 + pan, H * 0.42);
    g.fillStyle = '#6b4a3a';
    g.beginPath();
    g.ellipse(W * 0.62 + pan * 0.6, H * 0.5, W * 0.07, H * 0.13, 0, 0, Math.PI * 2);
    g.fill();
    g.fillStyle = '#1d2b4a';
    g.fillRect(W * 0.52 + pan * 0.6, H * 0.62, W * 0.2, H * 0.3);
    g.fillStyle = '#4a3a2c';
    g.fillRect(W * 0.35, H * 0.74, W * 0.5, H * 0.06);
  }
}

function Live({ s, p, name }: { s: Src; p: Params; name: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const cur = useRef({ s, p, name });
  cur.current = { s, p, name };
  useEffect(() => {
    let raf = 0;
    const draw = (t: number) => {
      const c = ref.current;
      if (c) {
        const r = c.getBoundingClientRect();
        const W = Math.max(160, Math.round(r.width * devicePixelRatio));
        const H = Math.round((W * 9) / 16);
        if (c.width !== W) [c.width, c.height] = [W, H];
        const g = c.getContext('2d')!;
        const { s, p, name } = cur.current;
        if (!s.on || !s.scene) {
          g.fillStyle = '#05060a';
          g.fillRect(0, 0, W, H);
        } else if (s.scene === 'mire') drawMire(g, W, H, t, p, name);
        else drawScene(g, W, H, t, s.scene);
      }
      raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, []);
  return <canvas ref={ref} style={{ width: '100%', height: '100%', display: 'block' }} />;
}

/** Des niveaux qui bougent (dBFS). */
function useLevels(n: number, on: boolean, steady?: number | null) {
  const [lv, setLv] = useState<number[]>(() => Array(n).fill(-60));
  useEffect(() => {
    const id = setInterval(() => {
      const t = performance.now();
      setLv(Array.from({ length: n }, (_, i) => (!on ? -90 : steady != null ? steady : -22 + 12 * Math.sin(t / 230 + i * 1.7) + Math.random() * 4)));
    }, 80);
    return () => clearInterval(id);
  }, [n, on, steady]);
  return lv;
}

// ---------- La fenêtre unique ----------
function SourceWindow({ src, onClose, onSave, onDelete }: { src: Src; onClose: () => void; onSave: (s: Src) => void; onDelete: () => void }) {
  const [d, setD] = useState<Src>(src);
  const set = (k: string, v: string | boolean) => setD((x) => ({ ...x, p: { ...x.p, [k]: v } }));
  const p = d.p;
  const mire = d.kind === 'mire';
  const n = mire ? Number(p.channels) : d.channels;
  const steady = mire ? (p.tone === 'silence' ? -90 : Number(p.level)) : null;
  const levels = useLevels(n, d.on && !!d.scene, steady);
  const pick = (f?: File) => {
    if (!f) return;
    const r = new FileReader();
    r.onload = () => setD((x) => ({ ...x, logo: String(r.result) }));
    r.readAsDataURL(f);
  };
  const format = mire ? (p.format as string) : d.state.split(' · ')[0];
  return (
    <Modal
      wide
      title={
        <span className="core-fm-head">
          <SourceLogo s={{ label: shown(d), logo: d.logo }} size={30} />
          <span className="core-fm-name">{shown(d)}</span>
          <span className="core-so-tag">{tag(d)}</span>
          <BandState tone={d.on ? d.tone : undefined}>{d.on ? d.state : 'Coupée'}</BandState>
          <span className="core-grow" />
          <Switch checked={d.on} onChange={(on) => setD({ ...d, on })} />
        </span>
      }
      onClose={onClose}
      onSubmit={() => onSave(d)}
      footer={
        <>
          {d.kind !== 'sdi' && (
            <button
              type="button"
              className="st-btn"
              onClick={() => void confirmDialog({ title: `Supprimer ${shown(d)} ?`, confirm: 'Supprimer', danger: true }).then((ok) => ok && onDelete())}
            >
              Supprimer
            </button>
          )}
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary">
            Enregistrer
          </button>
        </>
      }
    >
      <div className="core-fm">
        <div className="core-fm-left">
          <div className="core-fm-media">
            <div className="core-input-pic">
              <Live s={d} p={p} name={shown(d)} />
              {d.on && d.scene && format && <span className="core-fm-fmt">{format}</span>}
            </div>
            <div className="core-fm-vu">
              <Vu levels={levels} size="compact" />
            </div>
          </div>
          {d.info.map(([k, v]) => (
            <FlowLine key={k} label={k}>
              {v}
            </FlowLine>
          ))}
        </div>
        <div className="core-fm-right mq-params">
          <FieldGrid two>
            <Field label="Libellé">
              <input value={d.label} placeholder={d.name} onChange={(e) => setD({ ...d, label: e.target.value })} />
            </Field>
            <Field group label="Logo">
              <div className="st-row core-src-logo-pick">
                <SourceLogo s={{ label: shown(d), logo: d.logo }} size={32} />
                <label className="st-btn small">
                  <ImagePlus size={14} /> {d.logo ? 'Changer…' : 'Choisir…'}
                  <input type="file" accept="image/png,image/jpeg,image/webp,image/svg+xml" hidden onChange={(e) => pick(e.target.files?.[0])} />
                </label>
                {d.logo && (
                  <button type="button" className="st-btn small ghost" onClick={() => setD({ ...d, logo: '' })}>
                    Retirer
                  </button>
                )}
              </div>
            </Field>
          </FieldGrid>
          {d.kind !== 'sdi' && <div className="mq-sep" />}
          {params(d, set)}
        </div>
      </div>
    </Modal>
  );
}

function limits(p: Params, set: (k: string, v: string) => void, decode: boolean) {
  return (
    <>
      <h3 className="core-src-h">Limites</h3>
      <FieldGrid two>
        {decode && (
          <Field group label="Décodage">
            <Segmented value={p.decode as string} options={[{ value: '', label: 'Meilleur' }, { value: 'gpu', label: 'GPU' }, { value: 'cpu', label: 'CPU' }]} onChange={(v) => set('decode', v)} />
          </Field>
        )}
        {decode && (
          <Field group label="Hauteur max">
            <Dropdown value={p.height as string} options={opts([['0', 'Comme reçue'], ['2160', '2160 p'], ['1080', '1080 p'], ['720', '720 p']])} onChange={(v) => set('height', v)} />
          </Field>
        )}
        <Field group label="Images/s max">
          <Dropdown value={p.fps as string} options={opts([['0', 'Comme reçues'], ['60', '60'], ['50', '50'], ['30', '30'], ['25', '25']])} onChange={(v) => set('fps', v)} />
        </Field>
      </FieldGrid>
    </>
  );
}

function CopyField({ value, extra }: { value: string; extra?: ReactNode }) {
  return (
    <div className="mq-copy">
      <input readOnly value={value} />
      <button type="button" className="st-icon-btn" title="Copier" onClick={() => void navigator.clipboard?.writeText(value)}>
        <Copy size={14} />
      </button>
      {extra}
    </div>
  );
}

function params(d: Src, set: (k: string, v: string | boolean) => void): ReactNode {
  const p = d.p;
  const v = (k: string) => (p[k] as string) ?? '';
  const input = (k: string, mono?: boolean, type = 'text') => <input type={type} className={mono ? 'st-mono' : undefined} value={v(k)} onChange={(e) => set(k, e.target.value)} />;
  switch (d.kind) {
    case 'st2110': {
      const nets = v('nets');
      const rows = [
        ...(v('content') !== 'a' ? [['Vidéo', 'v']] : []),
        ...(v('content') !== 'v' ? [['Audio', 'a']] : []),
      ];
      return (
        <>
          <FieldGrid two>
            <Field group label="Contenu">
              <Segmented value={v('content')} options={opts([['av', 'Vidéo + audio'], ['v', 'Vidéo'], ['a', 'Audio']])} onChange={(x) => set('content', x)} />
            </Field>
            <Field group label="Réseaux">
              <Segmented value={nets} options={opts([['red', 'Rouge'], ['blue', 'Bleu'], ['both', '2022-7']])} onChange={(x) => set('nets', x)} />
            </Field>
            {v('content') !== 'a' && (
              <Field group label="Format vidéo">
                <Dropdown value={v('format')} options={opts([['sdp', 'Comme le SDP'], ['1080p50', '1080p50'], ['1080i50', '1080i50'], ['2160p50', '2160p50']])} onChange={(x) => set('format', x)} />
              </Field>
            )}
            <Field group label="SDP">
              <div className="st-row">
                <button type="button" className="st-btn small">
                  <FileUp size={14} /> Importer
                </button>
                <button type="button" className="st-btn small ghost">
                  <FileText size={14} /> Voir
                </button>
              </div>
            </Field>
          </FieldGrid>
          <table className="core-fm-t mq-ess">
            <thead>
              <tr>
                <th>Essence</th>
                <th>Multicast</th>
                <th>Port</th>
                <th>Source (SSM)</th>
              </tr>
            </thead>
            <tbody>
              {rows.flatMap(([name, k]) =>
                (nets === 'both' ? ['r', 'b'] : [nets === 'blue' ? 'b' : 'r']).map((n) => (
                  <tr key={k + n}>
                    <td>
                      <b>{name}</b>
                      <small>{n === 'r' ? 'Rouge' : 'Bleu'}</small>
                    </td>
                    <td>{input(`${k}_${n}`, true)}</td>
                    <td>{input('port', true)}</td>
                    <td>{input(`ssm_${n}`, true)}</td>
                  </tr>
                )),
              )}
            </tbody>
          </table>
        </>
      );
    }
    case 'ndi':
      return (
        <>
          <FieldGrid two>
            <Field group label="Source NDI" className="mq-full">
              <Dropdown value={v('ndi')} options={['STUDIO-A (Caméra PTZ)', 'STUDIO-A (Caméra 2)', 'REGIE-2 (Prog)', 'LAPTOP-INVITE (Skype)'].map((x) => ({ value: x, label: x }))} onChange={(x) => set('ndi', x)} />
            </Field>
            <Field label="Groupes">{input('groups')}</Field>
            <Field group label="Bande passante">
              <Segmented value={v('bw')} options={opts([['full', 'Pleine'], ['low', 'Réduite']])} onChange={(x) => set('bw', x)} />
            </Field>
          </FieldGrid>
          {limits(p, set, false)}
        </>
      );
    case 'ip': {
      const type = v('type');
      return (
        <>
          <FieldGrid two>
            <Field group label="Type">
              <Dropdown value={type} options={Object.entries(PROTO).map(([value, label]) => ({ value, label }))} onChange={(x) => set('type', x)} />
            </Field>
            {type === 'srt' && (
              <>
                <Field group label="Mode">
                  <Segmented value={v('mode') || 'caller'} options={opts([['caller', 'Caller'], ['listener', 'Listener']])} onChange={(x) => set('mode', x)} />
                </Field>
                {v('mode') !== 'listener' && <Field label="Adresse">{input('host', true)}</Field>}
                <Field label="Port">{input('port', true)}</Field>
                <Field label="Latence (ms)">{input('latency')}</Field>
                <Field label="Passphrase">{input('pass', false, 'password')}</Field>
              </>
            )}
            {type === 'rtmp' && (
              <>
                <Field group label="Interface">
                  <Dropdown value={v('iface')} options={opts([['', 'Toutes'], ['eno1', 'eno1 · 10.0.3.2'], ['eno2', 'eno2 · 192.168.1.20']])} onChange={(x) => set('iface', x)} />
                </Field>
                <Field group label="Serveur" className="mq-full">
                  <CopyField value="rtmp://strata.local/live" />
                </Field>
                <Field group label="Clé" className="mq-full">
                  <CopyField
                    value={v('key') || 'k7Q2-v9Xe-1mPz'}
                    extra={
                      <button type="button" className="st-icon-btn" title="Nouvelle clé" onClick={() => set('key', Math.random().toString(36).slice(2, 6) + '-' + Math.random().toString(36).slice(2, 6))}>
                        <RefreshCw size={14} />
                      </button>
                    }
                  />
                </Field>
              </>
            )}
            {type === 'hls' && (
              <>
                <Field group label="Variante">
                  <Dropdown value={v('variant') || 'best'} options={opts([['best', 'La meilleure'], ['1080', '1080p · 6 Mb/s'], ['720', '720p · 3 Mb/s'], ['480', '480p · 1,2 Mb/s']])} onChange={(x) => set('variant', x)} />
                </Field>
                <Field label="URL" className="mq-full">
                  {input('url', true)}
                </Field>
              </>
            )}
            {(type === 'rtsp' || type === 'udp') && (
              <Field label="URL" className="mq-full">
                <input className="st-mono" placeholder={type === 'rtsp' ? 'rtsp://' : 'udp://239.1.1.1:1234'} />
              </Field>
            )}
            {type === 'whip' && (
              <Field group label="Lien" className="mq-full">
                <CopyField value="https://strata.local/whip/invite-regie" />
              </Field>
            )}
          </FieldGrid>
          {limits(p, set, true)}
        </>
      );
    }
    case 'mire':
      return (
        <>
          <h3 className="core-src-h">Image</h3>
          <FieldGrid two>
            <Field group label="Motif">
              <Dropdown value={v('pattern')} options={opts(PATTERNS)} onChange={(x) => set('pattern', x)} />
            </Field>
            <Field group label="Format">
              <Dropdown value={v('format')} options={['1080i50', '1080p25', '1080p50', '720p50', '2160p50'].map((x) => ({ value: x, label: x }))} onChange={(x) => set('format', x)} />
            </Field>
            {v('pattern') === 'solid' && (
              <Field label="Couleur">
                <input type="color" value={v('color')} onChange={(e) => set('color', e.target.value)} />
              </Field>
            )}
            <Field group label="Incrustations" className="mq-full">
              <div className="mq-sws">
                <Switch checked={!!p.ident} onChange={(x) => set('ident', x)} label="Nom" />
                <Switch checked={!!p.marker} onChange={(x) => set('marker', x)} label="Repère mobile" />
              </div>
            </Field>
          </FieldGrid>
          <h3 className="core-src-h">Son</h3>
          <FieldGrid two>
            <Field group label="Signal">
              <Dropdown value={v('tone')} options={opts(TONES)} onChange={(x) => set('tone', x)} />
            </Field>
            <Field group label="Niveau">
              <Dropdown value={v('level')} options={opts([['-12', '−12 dBFS'], ['-18', '−18 dBFS'], ['-20', '−20 dBFS']])} onChange={(x) => set('level', x)} />
            </Field>
            <Field group label="Canaux">
              <Dropdown value={v('channels')} options={['2', '8', '16'].map((x) => ({ value: x, label: x }))} onChange={(x) => set('channels', x)} />
            </Field>
          </FieldGrid>
        </>
      );
    default:
      return null;
  }
}

// ---------- La page ----------
function App() {
  const [list, setList] = useState<Src[]>(START);
  const [kind, setKind] = useState<Kind>('ip');
  const [open, setOpen] = useState<string | null>(null);
  const k = KINDS.find((x) => x.k === kind)!;
  const rows = list.filter((s) => s.kind === kind);
  const opened = list.find((s) => s.id === open);
  const [inTab, outTab] = SIDE[kind];
  return (
    <div className="st-app">
      <TopBar module="Core" />
      <div className="st-content">
        <SidePage
          className="core-settings"
          nav={
            <div>
              <NavSection title="Flux" />
              {KINDS.map((x) => (
                <NavItem key={x.k} icon={x.icon} label={x.label} on={kind === x.k} onClick={() => setKind(x.k)} />
              ))}
              <NavItem icon={ArrowLeftRight} label="Gestion des flux" onClick={() => {}} />
            </div>
          }
        >
          <PageHero
            icon={<k.icon size={26} />}
            title={k.label}
            actions={
              <button type="button" className="st-btn primary">
                <Plus size={14} /> Nouveau flux
              </button>
            }
            tabs={inTab ? [{ id: 'in', label: inTab, count: rows.length }, { id: 'out', label: outTab }] : undefined}
            value="in"
            onTab={() => {}}
          />
          <Bands>
            {rows.map((s) => (
              <Band
                key={s.id}
                pic={
                  <div className="core-input-pic">
                    <Live s={s} p={s.p} name={shown(s)} />
                  </div>
                }
                name={
                  <span className="mq-bandname">
                    <SourceLogo s={{ label: shown(s), logo: s.logo }} size={18} />
                    {shown(s)}
                  </span>
                }
                from={s.label ? s.name : undefined}
                tone={s.on ? s.tone : undefined}
                state={s.on ? s.state : 'Coupée'}
                on={s.on}
                lanes={s.lanes.map(([t, what, addr]) => (
                  <Lane key={t} title={t} what={what}>
                    {addr && <LaneAddr tone={s.on ? s.tone : undefined}>{addr}</LaneAddr>}
                  </Lane>
                ))}
                sw={<Switch checked={s.on} onChange={(on) => setList((l) => l.map((x) => (x.id === s.id ? { ...x, on } : x)))} />}
                onOpen={() => setOpen(s.id)}
              />
            ))}
          </Bands>
        </SidePage>
      </div>
      {opened && (
        <SourceWindow
          key={opened.id}
          src={opened}
          onClose={() => setOpen(null)}
          onSave={(s) => {
            const lanes = s.kind === 'mire' ? [['Vidéo', s.p.format, PATTERNS.find(([k]) => k === s.p.pattern)![1]], ['Audio', `${s.p.channels} canaux`, `${TONES.find(([k]) => k === s.p.tone)![1]} · ${String(s.p.level).replace('-', '−')} dBFS`]] : s.lanes;
            setList((l) => l.map((x) => (x.id === s.id ? { ...s, lanes: lanes as Src['lanes'], state: s.kind === 'mire' ? String(s.p.format) : s.state } : x)));
            setOpen(null);
          }}
          onDelete={() => {
            setList((l) => l.filter((x) => x.id !== opened.id));
            setOpen(null);
          }}
        />
      )}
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
