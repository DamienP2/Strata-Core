// Les images des réglages du matériel : entrées et sorties SDI, flux ST 2110 vidéo. Une petite
// image par seconde, demandée seulement quand la vignette est à l'écran et l'onglet visible : le
// serveur ne fabrique rien (et ne reçoit aucun flux) pour une page fermée ou cachée.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Cable, Loader2 } from 'lucide-react';
import { Badge, Empty, t, toast } from '@strata/ui';
import { api } from '../../api';
import { usePageVisible, usePoll } from '../../poll';
import { FlowCard, FlowGrid, FlowLine, FlowState, Plugins } from '../FlowCard';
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

/** Le synchronisme d'une entrée en une pastille : synchrone de la REF (et sa phase), ou sa dérive.
 * `plain` : en texte seul (la ligne Synchro d'une carte de flux). */
export function SyncBadge({ s, plain }: { s?: SyncTiming | null; plain?: boolean }) {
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
  if (plain) {
    const text =
      s.against === 'card'
        ? s.driftPpm != null ? `${t('Clock')} ${num(s.driftPpm, 1)} ppm` : t('Measuring…')
        : s.synchronous == null
          ? t('Measuring…')
          : s.synchronous
            ? [t('Synchronous'), phase].filter(Boolean).join(' · ')
            : t('Not synchronous · {d} ppm', { d: num(s.driftPpm ?? 0, 1) });
    return <span title={s.against === 'card' ? `${t('No output of this card locked to the REF: measured against the card clock.')} ${title}` : title}>{text}</span>;
  }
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
  playout?: { state: 'opening' | 'playing' | 'black' | 'error'; format?: string | null; error?: string | null; simulated: boolean; audio?: boolean; repeats?: number; drops?: number } | null;
}


/** Une image par seconde de `src`, seulement quand la vignette est à l'écran et l'onglet visible. */
/** `wait` : la source n'est pas encore stable (elle part, ou sa lecture vient d'être relancée) — un
 * panneau le dit à la place de l'image, qui va et vient pendant ce temps. */
export function Preview({ src, on, empty, wait, children }: { src: string; on: boolean; empty: string; wait?: string | null; children?: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  const visible = usePageVisible();
  const [img, setImg] = useState<string | null>(null);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setSeen(e.isIntersecting));
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => {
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
  }, [src, on, seen, visible]);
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
    i.state === 'off' ? null : i.state === 'error' ? (
      <FlowState tone="bad">{t('Error')}</FlowState>
    ) : i.signal === false ? (
      <FlowState tone="warn">{t('No signal')}</FlowState>
    ) : i.error && !i.frames ? (
      <FlowState tone="bad" title={i.error}>
        {[t('Signal received, not shared'), i.format].filter(Boolean).join(' · ')}
      </FlowState>
    ) : i.state === 'opening' || i.signal == null ? (
      <FlowState>{t('Waiting for a signal')}</FlowState>
    ) : (
      <FlowState tone="ok">{[i.format, i.fps ? `${Math.round(i.fps * 100) / 100} ${t('fps')}` : ''].filter(Boolean).join(' · ')}</FlowState>
    );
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
      name={wire || `SDI ${i.connector}`}
      error={i.error ? friendly(i.error) : null}
    >
      <FlowLine label={t('Connector')}>{[`SDI ${i.connector}`, card].filter(Boolean).join(' · ')}</FlowLine>
      <FlowLine label={t('Synchro')}>{i.timing ? <SyncBadge s={i.timing} plain /> : '—'}</FlowLine>
      <FlowLine label={t('Read by')}>
        <Plugins list={i.readers.map((r) => ({ id: r.app, name: r.name || r.app || t('a program') }))} />
      </FlowLine>
    </FlowCard>
  );
}

/** Le nombre d'entrées et de sorties SDI réglées (les onglets In et Out). */
export function sdiCounts(cfg: HwConfig): { in: number; out: number } {
  const all = cfg.cards.flatMap((c) => c.connectors);
  return { in: all.filter((x) => x.function === 'input').length, out: all.filter((x) => x.function === 'output').length };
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

/** Ce qui part sur une sortie : son état sur l'aperçu. */
function sentState(o: OutputStatus) {
  const p = o.playout;
  const text = [o.sending ? o.format || t('Sending') : t('Nothing sent'), p?.state === 'playing' ? (p.audio ? t('with sound') : t('no sound')) : '', p?.state === 'black' ? t('black on the output') : ''].filter(Boolean).join(' · ');
  return <FlowState tone={o.sending ? 'ok' : undefined}>{text}</FlowState>;
}

/** Les sorties SDI : pour une appli (celle qui l'a dans ses Accès la lance) ou une source choisie ici. */
export function OutputsCard({ cfg }: { cfg: HwConfig }) {
  const r = usePoll<{ outputs: OutputStatus[]; sources?: SourceChoice[] }>('/api/hardware/outputs');
  // « Une source » choisi, la source pas encore : rien n'est enregistré avant elle.
  const [picking, setPicking] = useState<string[]>([]);
  // Les sources choisies : montrées aussitôt, jusqu'à ce que le serveur les dise (ou les refuse).
  const [pend, setPend] = useState<Record<string, string>>({});
  useEffect(() => {
    if (!r) return;
    setPend((p) => {
      const left = Object.fromEntries(Object.entries(p).filter(([k, v]) => r.outputs.find((o) => `${o.card}/${o.connector}` === k)?.source !== v));
      return Object.keys(left).length === Object.keys(p).length ? p : left;
    });
  }, [r]);
  if (!r) return null;
  if (r.outputs.length === 0) return <Empty icon={Cable} text={t('No SDI output')} />;
  const sources = r.sources ?? [];
  const setSource = async (o: OutputStatus, source: string) => {
    const key = `${o.card}/${o.connector}`;
    setPend((p) => ({ ...p, [key]: source }));
    try {
      await api('PUT', `/api/hardware/outputs/${enc(o.card)}/${o.connector}/source`, { source });
    } catch (e) {
      setPend(({ [key]: _, ...rest }) => rest);
      toast(friendly(e), 'error');
    }
  };
  return (
    <FlowGrid>
      {r.outputs.map((live) => {
        const key = `${live.card}/${live.connector}`;
        const o = key in pend ? { ...live, source: pend[key] } : live;
        const { wire, card } = wireOf(cfg, o.card, o.connector);
        const held = o.heldBy ?? [];
        const mode: DestMode = o.source || picking.includes(key) ? 'source' : 'app';
        return (
          <FlowCard
            key={key}
            out
            pic={
              <Preview src={`/api/hardware/outputs/${enc(o.card)}/${o.connector}/preview.jpg`} on={o.sending} empty={o.sending ? t('No picture') : ''}>
                <Tc tc={o.timecode} />
              </Preview>
            }
            state={sentState(o)}
            name={wire || `SDI ${o.connector}`}
            toggle={false}
            error={o.playout?.error ? friendly(o.playout.error) : null}
          >
            <FlowLine label={t('Connector')}>{[`SDI ${o.connector}`, card].filter(Boolean).join(' · ')}</FlowLine>
            {o.playout?.repeats || o.playout?.drops ? <FlowLine label={t('Repeated / dropped')}>{`${o.playout.repeats ?? 0} / ${o.playout.drops ?? 0}`}</FlowLine> : null}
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
            {!held.length && mode === 'app' ? (
              <FlowLine label={t('Sends')}>
                <Plugins list={o.sending && (o.app || o.appName) ? [{ id: o.app ?? '', name: o.appName }] : []} none={o.sending ? t('a program') : t('No plugin sends to it')} />
              </FlowLine>
            ) : null}
          </FlowCard>
        );
      })}
    </FlowGrid>
  );
}

/** `state` : déjà relu par la page (une seule lecture par seconde pour les deux). */
