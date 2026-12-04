// Les images des réglages du matériel : entrées et sorties SDI, flux ST 2110 vidéo. Une petite
// image par seconde, demandée seulement quand la vignette est à l'écran et l'onglet visible : le
// serveur ne fabrique rien (et ne reçoit aucun flux) pour une page fermée ou cachée.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Cable, Loader2 } from 'lucide-react';
import { Badge, Empty, t, toast } from '@strata/ui';
import { api } from '../../api';
import { usePageVisible, usePoll } from '../../poll';
import { FlowCard, FlowGrid, FlowLine } from '../FlowCard';
import { friendly } from '../../errors';
import type { HwConfig } from './store';
import { DestUse, type DestMode, type Holder, type SourceChoice } from './Dest';

export interface InputStatus {
  card: string;
  connector: number;
  simulated: boolean;
  state: 'opening' | 'capturing' | 'error' | 'off';
  error?: string | null;
  signal?: boolean | null;
  format?: string | null;
  fps: number;
  frames: number;
  timecode?: string | null;
  readers: { app: string; pid: number; name?: string }[];
  share: string;
  /** Le flux MXL de l'entrée (ce que lisent les applis), quand MXL est là. */
  mxlFlow?: string | null;
  /** Son synchronisme, mesuré sur l'horloge matérielle de la carte. */
  timing?: SyncTiming | null;
}

export interface SyncTiming {
  synchronous?: boolean | null;
  against: 'ref' | 'card';
  phaseUs?: number | null;
  phaseLines?: number | null;
  driftPpm?: number | null;
  jitterUs: number;
  skipped: number;
}

const num = (v: number, d = 1) => (Math.round(v * 10 ** d) / 10 ** d).toString().replace('.', ',');

/** Le synchronisme d'une entrée en une pastille : synchrone de la REF (et sa phase), ou sa dérive. */
export function SyncBadge({ s }: { s?: SyncTiming | null }) {
  if (!s) return null;
  const phase = s.phaseLines != null ? `${s.phaseLines > 0 ? '+' : ''}${num(s.phaseLines)} ${s.phaseLines === 1 || s.phaseLines === -1 ? t('line') : t('lines')}` : '';
  const title = [
    s.phaseUs != null ? `${t('Phase')} : ${s.phaseUs > 0 ? '+' : ''}${num(s.phaseUs)} µs` : '',
    s.driftPpm != null ? `${t('Drift')} : ${num(s.driftPpm, 2)} ppm` : '',
    `${t('Largest gap between two frames')} : ${s.jitterUs} µs`,
    s.skipped ? t('{n} frames skipped', { n: s.skipped }) : '',
  ]
    .filter(Boolean)
    .join(' · ');
  if (s.against === 'card')
    return (
      <Badge>
        <span title={`${t('No output of this card locked to the REF: measured against the card clock.')} ${title}`}>{s.driftPpm != null ? `${t('Clock')} ${num(s.driftPpm, 1)} ppm` : t('Measuring…')}</span>
      </Badge>
    );
  if (s.synchronous == null)
    return (
      <Badge>
        <span title={title}>{t('Measuring…')}</span>
      </Badge>
    );
  return s.synchronous ? (
    <Badge tone="ok">
      <span title={title}>{[t('Synchronous with the REF'), phase].filter(Boolean).join(' · ')}</span>
    </Badge>
  ) : (
    <Badge tone="warn">
      <span title={title}>{t('Not synchronous · {d} ppm', { d: num(s.driftPpm ?? 0, 1) })}</span>
    </Badge>
  );
}

/** Ce qu'une appli envoie sur une sortie (SDI ou flux ST 2110 sortant). */
interface Sent {
  sending: boolean;
  share: string;
  app?: string | null;
  appName?: string | null;
  format?: string | null;
  timecode?: string | null;
}

export interface OutputStatus extends Sent {
  card: string;
  connector: number;
  /** Une source du serveur envoyée au lieu du flux d'une appli (`pattern/<id>`…). */
  source?: string;
  /** Les applis qui l'ont dans leurs Accès : elles seules la pilotent. */
  heldBy?: Holder[];
  /** Avec MXL, le Core tient la sortie : ce qui part sur le câble. */
  playout?: { state: 'opening' | 'playing' | 'black' | 'error'; format?: string | null; error?: string | null; simulated: boolean; audio?: boolean } | null;
}


/** Une image par seconde de `src`, seulement quand la vignette est à l'écran et l'onglet visible. */
/** `wait` : la source n'est pas encore stable (elle part, ou sa lecture vient d'être relancée) — un
 * panneau le dit à la place de l'image, qui va et vient pendant ce temps. */
/** `live` : une WebSocket qui pousse chaque image (JPEG) en direct, à la place de l'image par
 * seconde ; celle-ci revient si la WebSocket ne s'ouvre pas (un relais qui ne la laisse pas passer). */
export function Preview({ src, live, on, empty, wait, children }: { src: string; live?: string; on: boolean; empty: string; wait?: string | null; children?: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  const visible = usePageVisible();
  const [img, setImg] = useState<string | null>(null);
  // La WebSocket ne s'est pas ouverte : l'image par seconde.
  const [noLive, setNoLive] = useState(false);
  const streaming = !!live && !noLive;
  useEffect(() => {
    if (!on) setImg(null);
    if (!live || noLive || !on || !seen || !visible) return;
    let gone = false;
    let ws: WebSocket | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let failed = 0;
    // Les deux dernières images : la précédente reste affichée le temps que la nouvelle soit décodée.
    const urls: string[] = [];
    const open = () => {
      let opened = false;
      ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}${live}`);
      ws.binaryType = 'blob';
      ws.onopen = () => {
        opened = true;
        failed = 0;
      };
      ws.onmessage = (ev: MessageEvent<Blob | string>) => {
        if (gone) return;
        if (typeof ev.data === 'string') {
          setImg(null);
          return;
        }
        urls.push(URL.createObjectURL(ev.data));
        while (urls.length > 2) URL.revokeObjectURL(urls.shift()!);
        setImg(urls[urls.length - 1]);
      };
      ws.onclose = () => {
        if (gone) return;
        if (!opened && ++failed >= 2) {
          setNoLive(true);
          return;
        }
        timer = setTimeout(open, 1000);
      };
    };
    open();
    return () => {
      gone = true;
      clearTimeout(timer);
      if (ws) {
        ws.onclose = ws.onmessage = null;
        ws.close();
      }
      urls.forEach((u) => URL.revokeObjectURL(u));
    };
  }, [live, noLive, on, seen, visible]);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setSeen(e.isIntersecting));
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => {
    if (streaming) return;
    if (!on) setImg(null);
    if (!on || !seen || !visible) return;
    let gone = false;
    let n = 0;
    // La réponse attendue : une image en retard (d'une lecture précédente) est ignorée.
    let seq = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let im: HTMLImageElement | null = null;
    // L'image suivante est demandée une fois la précédente arrivée (ou ratée), au moins 1 s après
    // le début de la précédente : jamais d'images qui s'empilent sur un serveur lent.
    const load = () => {
      const mine = ++seq;
      const start = Date.now();
      const url = `${src}${src.includes('?') ? '&' : '?'}n=${start}-${n++}`;
      const next = () => {
        if (gone || mine !== seq) return;
        timer = setTimeout(load, Math.max(0, 1000 - (Date.now() - start)));
      };
      im = new Image();
      im.onload = () => {
        if (gone || mine !== seq) return;
        setImg(url);
        next();
      };
      im.onerror = () => {
        if (gone || mine !== seq) return;
        setImg(null);
        next();
      };
      im.src = url;
    };
    load();
    return () => {
      gone = true;
      clearTimeout(timer);
      if (im) {
        im.onload = im.onerror = null;
        im.src = '';
      }
    };
  }, [src, streaming, on, seen, visible]);
  return (
    <div className="core-input-pic" ref={box}>
      {wait ? (
        <span className="core-input-wait" role="status">
          <Loader2 size={18} className="st-spin" />
          {wait}
        </span>
      ) : img ? (
        <img src={img} alt="" />
      ) : (
        <span>{empty}</span>
      )}
      {img && !wait && children}
    </div>
  );
}

function Apps({ label, none, names }: { label: string; none: string; names: string[] }) {
  return (
    <div className="core-input-readers">
      {names.length === 0 ? (
        <span className="st-muted">{none}</span>
      ) : (
        <>
          <span className="st-muted">{label}</span>
          {names.map((a) => (
            <span key={a} className="core-input-app">
              {a}
            </span>
          ))}
        </>
      )}
    </div>
  );
}

function Tc({ tc }: { tc?: string | null }) {
  return tc ? <span className="core-input-tc">{tc}</span> : null;
}

const enc = encodeURIComponent;

// ---------- SDI ----------

function wireOf(cfg: HwConfig, card: string, n: number) {
  const c = cfg.cards.find((x) => x.id === card);
  return { wire: c?.connectors[n - 1]?.name, card: c?.name || c?.modelName || '' };
}

function InputTile({ i, cfg }: { i: InputStatus; cfg: HwConfig }) {
  const { wire, card } = wireOf(cfg, i.card, i.connector);
  const live = i.state === 'capturing' && i.signal !== false && i.frames > 0;
  const status =
    i.state === 'off' ? (
      <Badge>{t('Off')}</Badge>
    ) : i.state === 'error' ? (
      <Badge tone="bad">{t('Error')}</Badge>
    ) : i.signal === false ? (
      <Badge tone="warn">{t('No signal')}</Badge>
    ) : i.error && !i.frames ? (
      <Badge tone="bad" title={i.error}>
        {[t('Signal received, not shared'), i.format].filter(Boolean).join(' · ')}
      </Badge>
    ) : i.state === 'opening' || i.signal == null ? (
      <Badge>{t('Waiting for a signal')}</Badge>
    ) : (
      <Badge tone="ok">{[i.format, i.fps ? `${Math.round(i.fps * 100) / 100} ${t('fps')}` : ''].filter(Boolean).join(' · ')}</Badge>
    );
  const readers = [...new Set(i.readers.map((r) => r.name || r.app || t('a program')))];
  return (
    <FlowCard
      source={`sdi/${i.card}/${i.connector}`}
      pic={
        <Preview src={`/api/hardware/inputs/${enc(i.card)}/${i.connector}/preview.jpg`} on={live} empty={i.state === 'error' ? t('Error') : i.state === 'off' ? t('Off') : t('No picture')}>
          <Tc tc={i.timecode} />
          {i.simulated && <span className="core-input-sim">{t('test pattern')}</span>}
        </Preview>
      }
      state={status}
      name={wire ? `SDI ${i.connector} · ${wire}` : `SDI ${i.connector}`}
      meta={card}
      error={i.error ? friendly(i.error) : null}
    >
      {i.timing && <FlowLine label={t('Sync')}>{<SyncBadge s={i.timing} />}</FlowLine>}
      <FlowLine label={t('Read by')}>{readers.length ? readers.join(', ') : <span className="st-muted">{t('No app')}</span>}</FlowLine>
    </FlowCard>
  );
}

/** Les entrées partagées (rien quand aucun connecteur n'est réglé en entrée). */
export function InputsCard({ cfg }: { cfg: HwConfig }) {
  const r = usePoll<{ inputs: InputStatus[] }>('/api/hardware/inputs');
  if (!r) return null;
  if (r.inputs.length === 0) return <Empty icon={Cable} text={t('No SDI input')} />;
  return (
    <FlowGrid>
      {r.inputs.map((i) => (
        <InputTile key={`${i.card}-${i.connector}`} i={i} cfg={cfg} />
      ))}
    </FlowGrid>
  );
}

function sentBadge(s: Partial<Sent>) {
  return s.sending ? <Badge tone="ok">{s.format || t('Sending')}</Badge> : <Badge>{t('Nothing sent')}</Badge>;
}

function sentApps(s: Partial<Sent>) {
  return <Apps label={t('Sent by')} none={s.sending ? t('a program') : t('No app sends to it')} names={s.sending && (s.appName || s.app) ? [s.appName || s.app || ''] : []} />;
}

/** Les sorties SDI : pour une appli (celle qui l'a dans ses Accès la lance) ou une source choisie ici. */
export function OutputsCard({ cfg }: { cfg: HwConfig }) {
  const r = usePoll<{ outputs: OutputStatus[]; sources?: SourceChoice[] }>('/api/hardware/outputs');
  // « Une source » choisi, la source pas encore : rien n'est enregistré avant elle.
  const [picking, setPicking] = useState<string[]>([]);
  if (!r) return null;
  if (r.outputs.length === 0) return <Empty icon={Cable} text={t('No SDI output')} />;
  const sources = r.sources ?? [];
  const setSource = async (o: OutputStatus, source: string) => {
    try {
      await api('PUT', `/api/hardware/outputs/${enc(o.card)}/${o.connector}/source`, { source });
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <FlowGrid>
      {r.outputs.map((o) => {
        const key = `${o.card}/${o.connector}`;
        const { wire, card } = wireOf(cfg, o.card, o.connector);
        const held = o.heldBy ?? [];
        const mode: DestMode = o.source || picking.includes(key) ? 'source' : 'app';
        return (
          <FlowCard
            key={key}
            pic={
              <Preview src={`/api/hardware/outputs/${enc(o.card)}/${o.connector}/preview.jpg`} on={o.sending} empty={o.sending ? t('No picture') : t('Nothing sent')}>
                <Tc tc={o.timecode} />
              </Preview>
            }
            state={sentBadge(o)}
            name={wire ? `SDI ${o.connector} · ${wire}` : `SDI ${o.connector}`}
            meta={[card, o.playout?.state === 'black' ? t('black on the output') : '', o.playout?.state === 'playing' ? (o.playout.audio ? t('with sound') : t('no sound')) : ''].filter(Boolean).join(' · ')}
            toggle={false}
            error={o.playout?.error ? friendly(o.playout.error) : null}
          >
            <DestUse
              mode={mode}
              held={held}
              onMode={(m) => {
                if (m === 'source') setPicking((p) => [...p, key]);
                else {
                  setPicking((p) => p.filter((x) => x !== key));
                  if (o.source) void setSource(o, '');
                }
              }}
              source={o.source ?? ''}
              sources={sources}
              onSource={(v) => {
                setPicking((p) => p.filter((x) => x !== key));
                void setSource(o, v);
              }}
            />
            {!held.length && mode === 'app' && o.sending ? sentApps(o) : null}
          </FlowCard>
        );
      })}
    </FlowGrid>
  );
}

/** `state` : déjà relu par la page (une seule lecture par seconde pour les deux). */
