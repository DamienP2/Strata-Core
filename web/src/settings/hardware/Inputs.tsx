// Les entrées et sorties SDI en bandeaux (Flux › SDI), et les images des réglages du matériel
// (entrées et sorties SDI, flux ST 2110 vidéo). Une petite
// image par seconde, demandée seulement quand la vignette est à l'écran et l'onglet visible : le
// serveur ne fabrique rien (et ne reçoit aucun flux) pour une page fermée ou cachée.
import { useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { Cable, Loader2 } from 'lucide-react';
import { Badge, t, formatNumber } from '@strata/ui';
import { usePageVisible, usePoll } from '../../poll';
import { FlowLine, Plugins } from '../FlowCard';
import { NoFlow } from '../FlowHead';
import { useAsked } from '../flowAsk';
import { Band, BandModal, Bands, EssenceTable, Lane, LaneAddr, SourceSw } from '../FlowBand';
import { SourceName, SourceWindow } from '../SourceWindow';
import { friendly } from '../../errors';
import { LivePreview } from '../live';
import { switchHw, useConnDirty, type HwConfig } from './store';
import { BottomFilters, DestSwitch, DestUse, FeedBlock, passes, useDests, useDestsPoll, useFlowFilter, type FlowFilter, type SourceChoice } from './Dest';
import { FluidityLine } from './Fluidity';
import type { Fluidity } from './fluidity';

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
  fluidity?: Fluidity | null;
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
  /** Avec MXL, le Core tient la sortie : ce qui part sur le câble. */
  playout?: { state: 'opening' | 'playing' | 'black' | 'error'; format?: string | null; error?: string | null; simulated: boolean; audio?: boolean; repeats?: number; drops?: number; fluidity?: Fluidity | null } | null;
}


/** Une image par seconde de `src`, seulement quand la vignette est à l'écran et l'onglet visible. */
/** `wait` : la source n'est pas encore stable (elle part, ou sa lecture vient d'être relancée) — un
 * panneau le dit à la place de l'image, qui va et vient pendant ce temps. */
export function Preview({ src, on, empty, wait, children }: { src: string; on: boolean; empty: string; wait?: string | null; children?: ReactNode }) {
  const live = useContext(LivePreview);
  const box = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  const visible = usePageVisible();
  const [img, setImg] = useState<string | null>(null);
  // En direct : un seul flux MJPEG, rouvert s'il s'arrête (source revenue, serveur relancé).
  const [again, setAgain] = useState(0);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!live || !on || !seen || !visible) return;
    setFailed(false);
  }, [live, on, seen, visible, again]);
  useEffect(() => {
    if (!live || !failed) return;
    const id = setTimeout(() => setAgain((n) => n + 1), 1000);
    return () => clearTimeout(id);
  }, [live, failed]);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setSeen(e.isIntersecting));
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => {
    if (!on) setImg(null);
    if (live || !on || !seen || !visible) return;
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
  }, [src, on, seen, visible, live]);
  const stream = live && on && seen && visible && !failed ? `${src}${src.includes('?') ? '&' : '?'}live=1&n=${again}` : null;
  const shown = stream ?? (live ? null : img);
  return (
    <div className="core-input-pic" ref={box}>
      {wait ? (
        <span className="core-input-wait" role="status">
          <Loader2 size={18} className="st-spin" />
          {wait}
        </span>
      ) : shown ? (
        <StreamImg key={shown} src={shown} onError={() => live && setFailed(true)} />
      ) : (
        <span>{empty}</span>
      )}
      {shown && !wait && children}
    </div>
  );
}

function Tc({ tc }: { tc?: string | null }) {
  return tc ? <span className="core-input-tc">{tc}</span> : null;
}

const enc = encodeURIComponent;

// ---------- SDI ----------

/** Le nom d'un connecteur, partout le même (celui du Routage) : « DeckLink Quad 2 · SDI 5 ». */
export const sdiName = (card: string | undefined, n: number) => [card, `SDI ${n}`].filter(Boolean).join(' · ');

function wireOf(cfg: HwConfig, card: string, n: number) {
  const c = cfg.cards.find((x) => x.id === card);
  return { wire: c?.connectors[n - 1]?.name, card: c?.name || c?.modelName || '', off: !!c?.connectors[n - 1]?.off };
}

type Tone = 'ok' | 'warn' | 'bad';

/** L'état d'une entrée : sa pastille et ce qu'elle dit. */
function inState(i: InputStatus): { tone?: Tone; text: string; title?: string } {
  if (i.state === 'off') return { text: t('Cut') };
  if (i.state === 'error') return { tone: 'bad', text: t('Error') };
  if (i.signal === false) return { tone: 'warn', text: t('No signal') };
  if (i.error && !i.frames) return { tone: 'bad', text: [t('Signal received, not shared'), i.format].filter(Boolean).join(' · '), title: i.error };
  if (i.state === 'opening' || i.signal == null) return { text: t('Waiting for a signal') };
  return { tone: 'ok', text: [i.format, i.fps ? `${formatNumber(i.fps)} ${t('fps')}` : ''].filter(Boolean).join(' · ') };
}

/** `fmt` : le format en surimpression (sa fenêtre). */
function inPic(i: InputStatus, fmt?: boolean) {
  const live = i.state === 'capturing' && i.signal !== false && i.frames > 0;
  return (
    <Preview src={`/api/hardware/inputs/${enc(i.card)}/${i.connector}/preview.jpg`} on={live} empty={i.state === 'error' ? t('Error') : i.state === 'off' ? t('Cut') : t('No picture')}>
      {fmt && i.format && <span className="core-fm-fmt">{i.format}</span>}
      <Tc tc={i.timecode} />
      {i.simulated && <span className="core-input-sim">{t('test pattern')}</span>}
    </Preview>
  );
}

const readersOf = (i: InputStatus) => i.readers.map((r) => ({ id: r.app, name: r.name || r.app || t('a program') }));

function InputBand({ i, cfg, onOpen }: { i: InputStatus; cfg: HwConfig; onOpen: () => void }) {
  const { wire, card } = wireOf(cfg, i.card, i.connector);
  const key = `sdi/${i.card}/${i.connector}`;
  const st = inState(i);
  const dirty = useConnDirty(i.card, i.connector);
  return (
    <Band
      dirty={dirty}
      pic={inPic(i)}
      src={key}
      name={<SourceName k={key} name={wire || `SDI ${i.connector}`} />}
      from={card || undefined}
      tone={st.tone}
      state={st.text}
      use={<Plugins list={readersOf(i)} none="—" />}
      on={i.state !== 'off'}
      lanes={
        <Lane title={t('Video')} what={i.format ?? undefined}>
          <LaneAddr tone={st.tone}>{`SDI ${i.connector}`}</LaneAddr>
        </Lane>
      }
      sw={<SourceSw k={key} />}
      onOpen={onOpen}
    />
  );
}

/** La fenêtre d'une entrée SDI : rien à régler que son libellé et son logo. */
function InputWindow({ i, cfg, onClose }: { i: InputStatus; cfg: HwConfig; onClose: () => void }) {
  const { wire, card } = wireOf(cfg, i.card, i.connector);
  const st = inState(i);
  return (
    <SourceWindow
      k={`sdi/${i.card}/${i.connector}`}
      name={wire || sdiName(card, i.connector)}
      tag="SDI"
      tone={st.tone}
      state={st.text}
      media={inPic(i, true)}
      info={
        <>
          <FlowLine label={t('Connector')}>{sdiName(card, i.connector)}</FlowLine>
          <FlowLine label={t('Format')}>{i.format || '—'}</FlowLine>
          <FlowLine label={t('Synchro')}>{i.timing ? <SyncBadge s={i.timing} plain /> : '—'}</FlowLine>
          <FluidityLine p={i.fluidity} />
          {i.error && <p className="core-warn core-fm-err">{friendly(i.error)}</p>}
        </>
      }
      onClose={onClose}
    />
  );
}

/** Une image (un flux MJPEG en direct) : retirée, sa connexion est fermée (Chrome la garde sinon
 * ouverte, et au-delà de six le navigateur n'envoie plus rien au serveur). */
export function StreamImg({ src, onError }: { src: string; onError: () => void }) {
  const ref = useRef<HTMLImageElement>(null);
  useEffect(() => {
    const el = ref.current;
    return () => {
      if (!el) return;
      // Une image vide valide : pas d'erreur (qui relancerait le flux), la connexion fermée.
      el.src = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';
    };
  }, []);
  return <img ref={ref} src={src} alt="" onError={onError} />;
}

/** Le nombre d'entrées et de sorties SDI réglées (les onglets In et Out) des cartes vues (`seen`) :
 * celles d'une carte qui n'est plus vue sont cachées. */
export function sdiCounts(cfg: HwConfig, seen: string[]): { in: number; out: number } {
  const all = cfg.cards.filter((c) => seen.includes(c.id)).flatMap((c) => c.connectors);
  return { in: all.filter((x) => x.function === 'input').length, out: all.filter((x) => x.function === 'output').length };
}

/** Les entrées SDI, en bandeaux (rien quand aucun connecteur n'est réglé en entrée). */
export function InputsCard({ cfg, bare }: { cfg: HwConfig; bare?: boolean }) {
  const [opened, setOpened] = useState<string | null>(null);
  // Sans liste ni fenêtre, rien à lire.
  const r = usePoll<{ inputs: InputStatus[] }>(bare && !opened ? null : '/api/hardware/inputs');
  const [filter, setFilter] = useFlowFilter('sdi.in', false);
  useAsked('sdi', 'in', (a) => a.id && setOpened(a.id));
  if (!r) return null;
  if (bare) {
    const o = r.inputs.find((i) => `${i.card}/${i.connector}` === opened);
    return o ? <InputWindow key={opened!} i={o} cfg={cfg} onClose={() => setOpened(null)} /> : null;
  }
  if (r.inputs.length === 0) return <NoFlow icon={Cable} />;
  const idOf = (i: InputStatus) => `${i.card}/${i.connector}`;
  const on = (i: InputStatus) => i.state !== 'off';
  const open = r.inputs.find((i) => idOf(i) === opened);
  return (
    <>
      <Bands>
        {r.inputs
          .filter((i) => passes(filter, on(i)))
          .map((i) => (
            <InputBand key={idOf(i)} i={i} cfg={cfg} onOpen={() => setOpened(idOf(i))} />
          ))}
      </Bands>
      <BottomFilters out={false} value={filter} onChange={setFilter} count={(f) => r.inputs.filter((i) => passes(f, on(i))).length} />
      {open && <InputWindow key={idOf(open)} i={open} cfg={cfg} onClose={() => setOpened(null)} />}
    </>
  );
}

/** Ce qui part sur une sortie : son état. */
function outState(o: OutputStatus, on: boolean): { tone?: Tone; text: string } {
  if (!on) return { text: t('Cut') };
  const p = o.playout;
  if (p?.state === 'error') return { tone: 'bad', text: t('Error') };
  const text = [o.sending ? o.format || t('Sending') : t('Nothing sent'), p?.state === 'playing' ? (p.audio ? t('with sound') : t('no sound')) : '', p?.state === 'black' ? t('black on the output') : ''].filter(Boolean).join(' · ');
  return { tone: o.sending ? 'ok' : undefined, text };
}

function outPic(o: OutputStatus) {
  return (
    <Preview src={`/api/hardware/outputs/${enc(o.card)}/${o.connector}/preview.jpg`} on={o.sending} empty={o.sending ? t('No picture') : ''}>
      <Tc tc={o.timecode} />
    </Preview>
  );
}

/** Coupe ou rallume une sortie (coupée : du noir). */
function switchOut(o: OutputStatus, on: boolean) {
  void switchHw('sdi', `${o.card}/${o.connector}`, on, (x) => {
    const k = x.cards.find((c) => c.id === o.card)?.connectors[o.connector - 1];
    if (k) k.off = !on;
  });
}

/** Les sorties SDI, en bandeaux : chacune alimentée par un plugin (à qui elle est réservée) ou une
 * source du serveur. */
export function OutputsCard({ cfg, bare }: { cfg: HwConfig; bare?: boolean }) {
  const [opened, setOpened] = useState<string | null>(null);
  // Sans liste ni fenêtre, rien à lire.
  const idle = !!bare && !opened;
  const r = usePoll<{ outputs: OutputStatus[]; sources?: SourceChoice[] }>(idle ? null : '/api/hardware/outputs');
  const [filter, setFilter] = useFlowFilter('sdi.out', true);
  useAsked('sdi', 'out', (a) => a.id && setOpened(a.id));
  useDestsPoll(!idle);
  const dests = useDests();
  if (!r) return null;
  if (r.outputs.length === 0 && !bare) return <NoFlow icon={Cable} />;
  const sources = r.sources ?? [];
  const idOf = (o: OutputStatus) => `sdi:${o.card}/${o.connector}`;
  const on = (o: OutputStatus) => !wireOf(cfg, o.card, o.connector).off;
  const pass = (f: FlowFilter, o: OutputStatus) => passes(f, on(o), dests.find((d) => d.id === idOf(o)));
  const o = r.outputs.find((x) => idOf(x) === opened);
  const view = (o: OutputStatus) => {
    const { wire, card } = wireOf(cfg, o.card, o.connector);
    const name = wire || sdiName(card, o.connector);
    const st = outState(o, on(o));
    const sw = <DestSwitch id={idOf(o)} name={name} on={on(o)} onChange={(v) => switchOut(o, v)} />;
    return { name, card, st, sw };
  };
  return (
    <>
      {!bare && (
      <Bands>
        {r.outputs
          .filter((o) => pass(filter, o))
          .map((o) => {
            const { name, card, st, sw } = view(o);
            return (
              <ConnBand
                card={o.card}
                n={o.connector}
                key={idOf(o)}
                pic={outPic(o)}
                name={name}
                from={card || undefined}
                tone={st.tone}
                state={st.text}
                use={<DestUse id={idOf(o)} sources={sources} />}
                on={on(o)}
                lanes={
                  <Lane title={t('Video')} what={o.format ?? undefined}>
                    <LaneAddr tone={st.tone}>{`SDI ${o.connector}`}</LaneAddr>
                  </Lane>
                }
                sw={sw}
                onOpen={() => setOpened(idOf(o))}
              />
            );
          })}
      </Bands>
      )}
      {!bare && <BottomFilters out value={filter} onChange={setFilter} count={(f) => r.outputs.filter((o) => pass(f, o)).length} />}
      {o &&
        (() => {
          const { name, card, st, sw } = view(o);
          return (
            <BandModal name={name} dest={idOf(o)} tone={st.tone} state={st.text} sw={sw} media={outPic(o)} onClose={() => setOpened(null)}>
              <FeedBlock id={idOf(o)} />
              {o.playout?.repeats || o.playout?.drops ? <FlowLine label={t('Repeated / dropped')}>{`${o.playout.repeats ?? 0} / ${o.playout.drops ?? 0}`}</FlowLine> : null}
              <FluidityLine p={o.playout?.fluidity} />
              <EssenceTable heads={[t('Connector')]} rows={[{ key: 'v', name: t('Video'), what: o.format ?? undefined, cells: [{ tone: st.tone, text: sdiName(card, o.connector) }] }]} />
              {o.playout?.error && <p className="core-warn core-fm-err">{friendly(o.playout.error)}</p>}
            </BandModal>
          );
        })()}
    </>
  );
}

/** `state` : déjà relu par la page (une seule lecture par seconde pour les deux). */

/** Un bandeau de connecteur SDI : « Modifié » quand ses réglages attendent l'enregistrement. */
function ConnBand({ card, n, ...p }: { card: string; n: number } & Parameters<typeof Band>[0]) {
  return <Band {...p} dirty={useConnDirty(card, n)} />;
}
