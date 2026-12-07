// Réglages › Matériel : Cartes SDI, NDI, ST 2110, Réseau, Horloge. Les réglages sont partagés par
// les cinq pages (store.ts) et enregistrés d'un coup.
import { Suspense, lazy, useEffect, useRef, useState } from 'react';
import { Cable, Gauge, MonitorPlay, Network as NetIcon, Pencil, RefreshCw, Trash2, Waves } from 'lucide-react';
import { Badge, Card, Dropdown, Empty, Field, FieldGrid, InfoTip, Modal, NumberField, PageHead, Segmented, Switch, confirmDialog, t, tn, toast, type DropOption } from '@strata/ui';
import { navigate } from '../../router';
import { api, movedTo } from '../../api';
import { friendly } from '../../errors';
import { HwSaveBar, useHardware } from './common';
import { Meter } from '../health/Resources';
import { TagInput } from '../TagInput';
import { InputsCard, OutputsCard, Preview, SyncBadge, sdiCounts, type InputStatus, type OutputStatus } from './Inputs';
import { usePoll } from '../../poll';
import { useRememberedTab } from '../../remember';
import { FlowHead } from '../FlowHead';
import { printedOf } from './decklink';
// La carte en 3D (et three.js) n'est chargée que là où une carte SDI est dessinée.
const DeckLink3D = lazy(() => import('./Card3D').then((m) => ({ default: m.DeckLink3D })));
import { cardOf, editCard, editHw, loadHw, type DetectedCard, type Diagnosis, type Fn, type Capacity, type HwConfig, type Nic, type NmosStatus, type Port, type Snapshot } from './store';

function Rescan() {
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className="st-btn"
      disabled={busy}
      onClick={async () => {
        setBusy(true);
        await loadHw();
        setBusy(false);
      }}
    >
      <RefreshCw size={14} /> {t('Look again')}
    </button>
  );
}

// ---------- Cartes SDI ----------

const FN_LABEL: Record<Fn, string> = { input: 'Input', output: 'Output', unused: 'Unused' };

/** La fonction d'un connecteur : ce qu'il sait faire seulement. */
function fnOptions(port: Port) {
  return (['input', 'output', 'unused'] as Fn[]).map((f) => ({
    value: f,
    label: t(FN_LABEL[f]),
    disabled: (f === 'input' && port === 'out') || (f === 'output' && port === 'in'),
  }));
}

/** Les modes des connecteurs (profils Desktop Video) : ce qu'ils veulent dire ici. */
function profileLabel(p: string, perPair: boolean): string {
  switch (p) {
    case '2dhd':
      return t('Independent');
    case '1dfd':
      return perPair ? t('In pairs') : t('1 pair');
    case '4dhd':
      return t('4 independent');
    case '2dfd':
      return t('2 pairs');
    case '1dhd':
      return t('1 connector');
    default:
      return p;
  }
}

/** Le mode des connecteurs d'une carte (profils Desktop Video) : chacun à part, ou par paires
 *  (une entrée et sa sortie). */
function DuplexChoice({ d }: { d: DetectedCard }) {
  const [busy, setBusy] = useState(false);
  if (d.profiles.length < 2 || !d.profile) return null;
  const perPair = !/8k/i.test(d.modelName);
  const order = ['4dhd', '2dhd', '1dhd', '2dfd', '1dfd'];
  const profiles = [...d.profiles].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  const several = (k: string) => profiles.filter((p) => p.endsWith(k)).length > 1;
  const label = (p: string) => {
    const pairs = p.endsWith('dfd');
    // Le nom court ; le détail seulement quand deux modes du même genre existent (8K Pro).
    return several(pairs ? 'dfd' : 'dhd') ? profileLabel(p, perPair) : pairs ? t('In pairs') : t('Independent');
  };
  return (
    <Segmented<string>
      value={d.profile}
      options={profiles.map((p) => ({ value: p, label: label(p), disabled: busy }))}
      onChange={async (p) => {
        if (p === d.profile || busy) return;
        const ok = await confirmDialog({
          title: t('Change the connector mode?'),
          message: t('The captures of this card stop for a few seconds. In pairs, each pair is one input and its output (loop-through, or fill and key): the second connector of a pair can no longer be an input.'),
          confirm: t('Change'),
        });
        if (!ok) return;
        setBusy(true);
        try {
          await api('POST', '/api/hardware/decklink/profile', { card: d.id, profile: p });
          await loadHw();
          toast(t('Connector mode changed'));
        } catch (e) {
          toast(friendly(e), 'error');
        }
        setBusy(false);
      }}
    />
  );
}

/** La ligne d'un connecteur : son image, ce qui y passe, son rôle. */
function PortRow({ d, i, k, printed, ins, outs, sel, onSel }: { d: DetectedCard; i: number; k: { function: Fn; autoSince?: number | null; source?: string }; printed: number | null; ins?: InputStatus[]; outs?: OutputStatus[]; sel: boolean; onSel: () => void }) {
  const enc = encodeURIComponent;
  const n = i + 1;
  const fn = k.function;
  let pic: React.ReactNode = <span className="core-sdi-pic" aria-hidden />;
  let pill: React.ReactNode = null;
  let note = '';
  // Ce que la carte voit arriver sur le connecteur, même quand rien ne le capte (entrée coupée dans
  // Sources, connecteur libre) : dit à part, la capture ne pouvant pas le dire.
  let seen: React.ReactNode = null;
  const sig = d.signals?.[i];
  const sigFmt = d.signalFormats?.[i];
  const captured = ins?.find((x) => x.card === d.id && x.connector === n);
  const uncaptured = fn === 'unused' || (fn === 'input' && (!captured || captured.state === 'off'));
  if (uncaptured && sig != null) {
    seen = sig ? <Badge tone="ok">{[t('Signal'), sigFmt].filter(Boolean).join(' · ')}</Badge> : <Badge>{t('No signal')}</Badge>;
  }
  if (fn === 'input') {
    const st = ins?.find((x) => x.card === d.id && x.connector === n);
    const live = !!st && st.state === 'capturing' && st.signal !== false && st.frames > 0;
    pic = (
      <span className="core-sdi-pic">
        <Preview src={`/api/hardware/inputs/${enc(d.id)}/${n}/preview.jpg`} on={live} empty={st?.signal === false ? t('No signal') : ''} />
      </span>
    );
    // Ce qui se passe vraiment sur le connecteur : coupé dans Sources, en erreur, un signal reçu mais
    // pas partagé (la raison est dite), pas de signal, ou seulement en attente.
    const fmt = [st?.format, st?.fps ? `${Math.round(st.fps * 100) / 100} ${t('fps')}` : ''].filter(Boolean).join(' · ');
    pill = !st ? null : st.state === 'off' ? (
      <Badge title={t('This input is switched off in Sources: nothing is received on it.')}>{t('Off in Sources')}</Badge>
    ) : st.state === 'error' ? (
      <Badge tone="bad">{t('Error')}</Badge>
    ) : live ? (
      <Badge tone="ok">{[t('Input'), fmt].filter(Boolean).join(' · ')}</Badge>
    ) : st.signal === false ? (
      <Badge tone="warn">{t('No signal')}</Badge>
    ) : st.error ? (
      <Badge tone="bad">{[t('Signal received, not shared'), st.format].filter(Boolean).join(' · ')}</Badge>
    ) : st.state === 'opening' ? (
      <Badge>{t('Opening the input')}</Badge>
    ) : (
      <Badge>{t('Waiting for a signal')}</Badge>
    );
    const readers = [...new Set((st?.readers ?? []).map((r) => r.name || r.app))];
    note = st?.error ? friendly(st.error) : readers.length ? t('Read by {apps}', { apps: readers.join(', ') }) : '';
  } else if (fn === 'output') {
    const o = outs?.find((x) => x.card === d.id && x.connector === n);
    pic = (
      <span className="core-sdi-pic">
        <Preview src={`/api/hardware/outputs/${enc(d.id)}/${n}/preview.jpg`} on={!!o?.sending} empty="" />
      </span>
    );
    pill = o ? o.sending ? <Badge tone="accent">{[t('Output'), o.format].filter(Boolean).join(' · ')}</Badge> : <Badge>{t('Nothing sent')}</Badge> : null;
    note = d.paired?.[i] ? t('Output of its pair') : o?.sending && (o.appName || o.app) ? t('Sent by {app}', { app: o.appName || o.app || '' }) : '';
  }
  return (
    <div className={`core-sdi-row${sel ? ' sel' : ''}`} onClick={onSel}>
      <span className="core-sdi-n">
        <b>SDI {n}</b>
        {printed !== null && printed !== n && <small>{t('n° {n}', { n: printed })}</small>}
      </span>
      {pic}
      <span className="core-sdi-state">
        <span className="core-sdi-pills">
          {pill}
          {seen}
          {fn === 'input' && k.autoSince && <Badge tone="accent">AUTO</Badge>}
          {fn === 'input' && <SyncBadge s={ins?.find((x) => x.card === d.id && x.connector === n)?.timing} />}
        </span>
        {note && <small>{note}</small>}
      </span>
      <Segmented<Fn>
        value={fn}
        options={fnOptions(d.ports[i] ?? 'both').map((o) => (o.value === 'unused' ? { ...o, label: '—' } : o))}
        onChange={(f) => editCard(d, (x) => void (x.connectors[i].function = f))}
      />
    </div>
  );
}

interface RefState {
  hasReference: boolean;
  locked?: boolean | null;
  kind?: 'blackBurst' | 'triLevel' | null;
  format?: string | null;
  since?: number | null;
  losses: number;
  genlock: boolean;
}

function since(ms?: number | null): string {
  if (!ms) return '—';
  const d = new Date(ms);
  const mins = Math.max(0, Math.floor((Date.now() - ms) / 60000));
  const hm = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  return mins < 60 ? `${hm} (${mins} min)` : `${hm} (${Math.floor(mins / 60)} h ${String(mins % 60).padStart(2, '0')})`;
}

/** Le signal de référence autour de son top de synchro (0H), en mV, à l'instant `us` (µs) :
 *  tri-level HD (−300 / +300 mV, 0,59 µs chaque) ou black burst SD (top −300 mV de 4,7 µs, puis
 *  la salve de sous-porteuse ±150 mV). */
function refLevel(kind: RefState['kind'], us: number): number {
  if (kind === 'triLevel') {
    if (us >= -0.593 && us < 0) return -300;
    if (us >= 0 && us < 0.593) return 300;
    return 0;
  }
  if (us >= -2.35 && us < 2.35) return -300;
  if (us >= 5.6 && us < 7.85) return 150 * Math.sin((us - 5.6) * 2 * Math.PI * 4.43);
  return 0;
}

/** Un oscilloscope de la référence : le graticule, les niveaux attendus et leurs tolérances, le
 *  top de synchro centré (0H), une trace stable qui rémane comme un tube (un changement d'état se
 *  fond). La carte ne transmet pas le signal analogique : la trace suit le format et le calage
 *  qu'elle détecte, sans bruit inventé. */
function RefScope({ r }: { r: RefState }) {
  const box = useRef<HTMLCanvasElement>(null);
  const live = useRef(r);
  live.current = r;
  useEffect(() => {
    const cv = box.current;
    if (!cv) return;
    const ctx = cv.getContext('2d');
    if (!ctx) return;
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    let raf = 0;
    let last = 0;
    // La trace ne bouge pas : dessinée le temps que la rémanence se fonde après un changement
    // (état, format, taille), puis plus rien jusqu'au suivant.
    let shown = '';
    let frames = 0;
    const draw = (now: number) => {
      raf = requestAnimationFrame(draw);
      if (still && now - last < 500) return;
      last = now;
      const dpr = devicePixelRatio || 1;
      const w = cv.clientWidth;
      const h = cv.clientHeight;
      const sig = `${live.current.locked}|${live.current.kind}|${w}x${h}|${dpr}`;
      if (sig !== shown) {
        shown = sig;
        frames = 0;
      }
      if (frames++ > 45) return;
      if (cv.width !== Math.round(w * dpr) || cv.height !== Math.round(h * dpr)) {
        cv.width = Math.round(w * dpr);
        cv.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      const st = live.current;
      const present = st.locked === true;
      const tri = st.kind !== 'blackBurst';
      const span = tri ? 4 : 16; // µs de part et d'autre de 0H
      const x = (us: number) => ((us + span) / (2 * span)) * w;
      const y = (mv: number) => h / 2 - (mv / 400) * (h / 2 - 10);
      // Rémanence : l'image d'avant s'efface doucement.
      ctx.fillStyle = 'rgba(4, 6, 9, 0.28)';
      ctx.fillRect(0, 0, w, h);
      // Graticule : 10 divisions, sous-graduations sur les axes.
      ctx.lineWidth = 1;
      ctx.strokeStyle = 'rgba(120, 140, 170, 0.16)';
      ctx.beginPath();
      for (let i = 1; i < 10; i++) {
        ctx.moveTo(Math.round((i * w) / 10) + 0.5, 0);
        ctx.lineTo(Math.round((i * w) / 10) + 0.5, h);
      }
      for (let mv = -300; mv <= 300; mv += 100) {
        ctx.moveTo(0, Math.round(y(mv)) + 0.5);
        ctx.lineTo(w, Math.round(y(mv)) + 0.5);
      }
      ctx.stroke();
      // Les niveaux attendus et leur tolérance (±10 %).
      const levels = tri ? [-300, 0, 300] : [-300, 0];
      for (const mv of levels) {
        ctx.fillStyle = 'rgba(95, 212, 154, 0.07)';
        ctx.fillRect(0, y(mv + 30), w, y(mv - 30) - y(mv + 30));
        ctx.strokeStyle = 'rgba(95, 212, 154, 0.35)';
        ctx.setLineDash([4, 4]);
        ctx.beginPath();
        ctx.moveTo(0, Math.round(y(mv)) + 0.5);
        ctx.lineTo(w, Math.round(y(mv)) + 0.5);
        ctx.stroke();
        ctx.setLineDash([]);
      }
      // 0H : le point de calage, au centre.
      ctx.strokeStyle = 'rgba(245, 165, 36, 0.55)';
      ctx.beginPath();
      ctx.moveTo(Math.round(x(0)) + 0.5, 0);
      ctx.lineTo(Math.round(x(0)) + 0.5, h);
      ctx.stroke();
      ctx.font = '10px "JetBrains Mono", monospace';
      ctx.fillStyle = 'rgba(160, 170, 190, 0.75)';
      for (const mv of [300, 0, -300]) ctx.fillText(`${mv > 0 ? '+' : ''}${mv} mV`, 6, y(mv) - 4);
      ctx.fillText('0H', x(0) + 5, 12);
      ctx.fillText(`${span} µs`, w - 44, h - 6);
      // La trace : la forme du signal détecté, stable.
      ctx.strokeStyle = present ? '#5fd49a' : 'rgba(150, 160, 180, 0.6)';
      ctx.lineWidth = 1.6;
      ctx.shadowColor = present ? 'rgba(95, 212, 154, 0.6)' : 'transparent';
      ctx.shadowBlur = 6;
      ctx.beginPath();
      for (let px = 0; px <= w; px += 1) {
        const us = (px / w) * 2 * span - span;
        const mv = present ? refLevel(st.kind, us) : 0;
        if (px === 0) ctx.moveTo(px, y(mv));
        else ctx.lineTo(px, y(mv));
      }
      ctx.stroke();
      ctx.shadowBlur = 0;
      if (!present) {
        ctx.font = '600 13px Inter, system-ui, sans-serif';
        ctx.fillStyle = '#f5a524';
        ctx.textAlign = 'center';
        ctx.fillText(t('No signal on REF IN'), w / 2, h / 2 - 14);
        ctx.textAlign = 'start';
      }
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, []);
  return <canvas ref={box} className="core-sdi-scope" role="img" aria-label={r.locked ? t('Shape of the reference') : t('No signal on REF IN')} />;
}

/** La référence de la carte : l'oscilloscope, ce que font les sorties, depuis quand elle est
 *  calée, ses pertes de calage. */
function RefPanel({ d }: { d: DetectedCard }) {
  const r = usePoll<RefState>(`/api/hardware/sdi/${encodeURIComponent(d.id)}/reference`, 1000);
  if (!r) return null;
  const present = r.locked === true;
  const kind = r.kind === 'triLevel' ? 'Tri-level' : r.kind === 'blackBurst' ? 'Black burst' : '';
  return (
    <section className="core-sdi-ref" aria-label={t('Reference (REF IN)')}>
      <header>
        <b>REF IN</b>
        <span className="st-mono">{present ? [kind, r.format].filter(Boolean).join(' · ') : t('absent')}</span>
        <span className="st-grow" />
        <Badge tone={present ? 'ok' : 'warn'}>{present ? t('REF locked') : t('REF absent')}</Badge>
      </header>
      <RefScope r={r} />
      <dl className="core-sdi-dl">
        <div>
          <dt>{t('Outputs')}</dt>
          <dd className={present && r.genlock ? 'core-ok' : ''}>{r.genlock ? (present ? t('Locked to REF') : t('Waiting for the REF')) : t('Internal clock')}</dd>
        </div>
        <div>
          <dt>{present ? t('Locked since') : t('Absent since')}</dt>
          <dd className="st-mono">{since(r.since)}</dd>
        </div>
        <div>
          <dt>{t('Losses of lock')}</dt>
          <dd className="st-mono">{t('{n} in 24 h', { n: r.losses })}</dd>
        </div>
      </dl>
    </section>
  );
}

/** Une carte : sa 3D, son nom et la disposition de ses connecteurs ; ses connecteurs ; la synchro
 *  de ses sorties et sa référence. */
function SdiCard({ d, snap, draft }: { d: DetectedCard; snap: Snapshot; draft: HwConfig }) {
  const [sel, setSel] = useState<number | null>(null);
  const ins = usePoll<{ inputs: InputStatus[] }>('/api/hardware/inputs', 2000);
  const outs = usePoll<{ outputs: OutputStatus[] }>('/api/hardware/outputs', 2000);
  const c = cardOf(draft, d);
  const m = snap.models.find((x) => x.name.toLowerCase() === d.modelName.toLowerCase());
  const order = m && m.order.length === d.connectors ? m.order : Array.from({ length: d.connectors }, (_, i) => i + 1);
  const jack = m?.jack ?? (d.connectors > 4 ? 'din' : 'bnc');
  const reference = m?.reference ?? d.hasReference;
  const functions = c.connectors.map((k) => k.function);
  return (
    <div className="core-sdi">
      <div className="core-sdi-top">
        <div className="core-sdi-3d">
          <Suspense fallback={<div className="core-hw-card3d" style={{ aspectRatio: '1.6' }} />}>
            <DeckLink3D model={d.modelName} jack={jack} order={order} reference={reference} functions={functions} genlock={c.genlock} sel={sel} onPick={setSel} />
          </Suspense>
        </div>
        <div className="core-sdi-side">
          <div className="core-sdi-set">
            <input className="core-sdi-name" value={c.name} placeholder={d.modelName} aria-label={t('Card name')} onChange={(e) => editCard(d, (x) => void (x.name = e.target.value))} />
            <div className="core-sdi-line">
              <span>{t('Connectors')}</span>
              <DuplexChoice d={d} />
            </div>
            <div className="core-sdi-line">
              <span>{t('Outputs')}</span>
              <Segmented<'internal' | 'genlock'>
                value={c.genlock ? 'genlock' : 'internal'}
                options={[
                  { value: 'internal', label: t('Internal clock') },
                  { value: 'genlock', label: t('Locked to REF'), disabled: !reference },
                ]}
                onChange={(v) => editCard(d, (x) => void (x.genlock = v === 'genlock'))}
              />
              {c.genlock && (
                <span className="core-sdi-offset">
                  <NumberField value={c.genlockOffset} min={-1485000} max={1485000} onChange={(v) => editCard(d, (x) => void (x.genlockOffset = Math.round(v)))} />
                  <small className="st-muted" title={t('Timing of the outputs against the REF, in pixels (a 1080i50 line is 2640 pixels). Depending on the card: a few hundred pixels at most, or up to half a frame.')}>
                    {t('pixels')}
                  </small>
                </span>
              )}
            </div>
          </div>
          {reference && <RefPanel d={d} />}
        </div>
      </div>
      <section className="core-sdi-ports" aria-label={t('Connectors')}>
        {c.connectors.map((k, i) => (
          <PortRow key={i} d={d} i={i} k={k} printed={printedOf(d.modelName, order, i + 1)} ins={ins?.inputs} outs={outs?.outputs} sel={sel === i} onSel={() => setSel(i)} />
        ))}
      </section>
    </div>
  );
}

/** Les cartes : un onglet par carte (gardé par utilisateur). */
function SdiTabs({ cards, snap, draft }: { cards: DetectedCard[]; snap: Snapshot; draft: HwConfig }) {
  const ids = cards.map((c) => c.id);
  const [cur, setCur] = useRememberedTab<string>('sdi.card', ids[0], ids);
  const d = cards.find((c) => c.id === cur) ?? cards[0];
  return (
    <>
      <div className="core-ptabs" role="tablist" aria-label={t('SDI cards')}>
        {cards.map((c) => {
          const k = cardOf(draft, c);
          const warn = k.genlock && c.hasReference && c.referenceLocked === false;
          return (
            <button key={c.id} type="button" role="tab" aria-selected={c.id === d.id} className={c.id === d.id ? 'on' : ''} onClick={() => setCur(c.id)}>
              <span className={`st-dot ${warn ? 'warn' : 'ok'}`} />
              {k.name || c.modelName}
              <small>{`${c.modelName.replace('DeckLink ', '')} · ${c.connectors} SDI`}</small>
            </button>
          );
        })}
        <span className="core-ptabs-fill" />
        <Rescan />
      </div>
      <SdiCard key={d.id} d={d} snap={snap} draft={draft} />
    </>
  );
}

/** SDI : `only` montre une partie seule (les cartes et leurs connecteurs, les entrées, les sorties). */
export function SdiPage({ only }: { only?: 'cards' | 'inputs' | 'outputs' } = {}) {
  const hw = useHardware();
  if (!hw) return null;
  const [snap, draft] = hw;
  const dl = snap.decklink;
  const connectors = dl.cards.reduce((n, c) => n + c.connectors, 0);
  const absent = draft.cards.filter((c) => !dl.cards.some((d) => d.id === c.id));
  const diag = dl.built && !dl.fake && dl.diagnosis ? diagnosisOf(dl.diagnosis, dl.driver, dl.cards.length) : null;
  const sub = !dl.built
    ? t('DeckLink support is not built into this Core')
    : !dl.driver
      ? t('Desktop Video not found')
      : `${tn(dl.cards.length, '{n} card', '{n} cards')} · ${tn(connectors, '{n} connector', '{n} connectors')}${dl.version ? ` · Desktop Video ${dl.version}` : ''}${dl.fake ? ` · ${t('simulated')}` : ''}`;
  return (
    <>
      {only === 'inputs' || only === 'outputs' ? (
        <FlowHead kind="sdi" tab={only === 'inputs' ? 'in' : 'out'} counts={sdiCounts(snap.config)}>
          <Rescan />
        </FlowHead>
      ) : (
        dl.cards.length === 0 && (
          <PageHead title={t('SDI cards')} sub={sub}>
            <Rescan />
          </PageHead>
        )
      )}
      {only !== 'inputs' && only !== 'outputs' && diag && <SdiDiagnosis diag={diag} />}
      {only !== 'inputs' && only !== 'outputs' && (dl.cards.length === 0 ? (
        !diag && (
        <div className="core-empty">
          <Empty icon={MonitorPlay} text={dl.driver ? t('No DeckLink card') : t('No DeckLink card: Blackmagic Desktop Video is not installed (the installer can set it up).')} />
        </div>
        )
      ) : (
        <SdiTabs cards={dl.cards} snap={snap} draft={draft} />
      ))}
      {(!only || only === 'inputs') && <InputsCard cfg={snap.config} />}
      {(!only || only === 'outputs') && <OutputsCard cfg={snap.config} />}
      {only !== 'inputs' && only !== 'outputs' && absent.map((c) => (
        <Card
          key={c.id}
          icon={<MonitorPlay size={16} />}
          title={c.name || c.modelName}
          actions={
            <button type="button" className="st-btn small danger" onClick={() => editHw((x) => void (x.cards = x.cards.filter((y) => y.id !== c.id)))}>
              <Trash2 size={13} /> {t('Forget')}
            </button>
          }
        >
          <p className="core-warn">{t('{model} is not seen any more (removed, or Desktop Video stopped). Its settings are kept.', { model: c.modelName || c.id })}</p>
        </Card>
      ))}
      <HwSaveBar />
    </>
  );
}

const FAQ = 'https://github.com/DamienP2/Strata-Core/blob/HEAD/docs/FAQ.md';

/** Ce qui empêche des cartes Blackmagic de se montrer, et les commandes pour y remédier. */
function diagnosisOf(d: Diagnosis, driver: boolean, cards: number): { title: string; text: string; cmds: string[]; faq: string } | null {
  const outdated = d.firmware.filter((f) => f.status !== 'OK');
  if (outdated.length > 0) {
    const models = [...new Set(outdated.map((f) => f.model || f.device))].join(', ');
    const first = outdated[0];
    return {
      title: t('Firmware to update: {models}', { models }),
      text: t('A DeckLink whose firmware is older than the driver stays hidden. Update it, then power the server off completely and back on: a restart is not enough, and in a VM it is the physical host that must be powered off.'),
      cmds: [
        `sudo BlackmagicFirmwareUpdater update ${first.index}`,
        ...(outdated.length > 1 ? [`sudo BlackmagicFirmwareUpdater status   # ${t('then update each index still in PLEASE_UPDATE')}`] : []),
      ],
      faq: '#firmware-à-mettre-à-jour-please_update',
    };
  }
  if (driver && !d.loaded && d.nodes > 0)
    return {
      title: t('Desktop Video was installed after the Core started'),
      text: t('The Core loads the Blackmagic library once, when it starts. Restart it to see the cards.'),
      cmds: ['sudo systemctl restart strata-core'],
      faq: '#le-pilote-est-installé-mais-le-core-ne-voit-rien',
    };
  if (d.pci > 0 && d.nodes === 0)
    return {
      title: tn(d.pci, '{n} Blackmagic card on the PCI bus, driver not loaded', '{n} Blackmagic cards on the PCI bus, driver not loaded'),
      text: driver
        ? t('The blackmagic_io module did not load. With Secure Boot on, enrol the MOK key at boot; after a kernel update, reinstall Desktop Video so its module is rebuilt.')
        : t('Install Blackmagic Desktop Video (the installer can set it up), then restart the Core.'),
      cmds: driver
        ? ['sudo modprobe blackmagic_io', 'sudo dmesg | grep -i blackmagic', 'mokutil --sb-state']
        : ['curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh | sudo bash'],
      faq: '#le-module-blackmagic_io-ne-se-charge-pas',
    };
  if (d.pci === 0 && d.nodes === 0 && cards === 0 && driver)
    return {
      title: t('No Blackmagic card on the PCI bus'),
      text: t('The server does not see the card. In a virtual machine, pass it through (PCI passthrough, all functions of the device); otherwise check its seating and power.'),
      cmds: ['lspci -d bdbd:'],
      faq: '#dans-une-vm-proxmox',
    };
  return null;
}

function SdiDiagnosis({ diag }: { diag: NonNullable<ReturnType<typeof diagnosisOf>> }) {
  return (
    <Card icon={<MonitorPlay size={16} />} title={diag.title}>
      <p className="core-warn">{diag.text}</p>
      <pre className="core-pre">{diag.cmds.join('\n')}</pre>
      <p className="st-muted core-note">
        <a href={FAQ + diag.faq} target="_blank" rel="noreferrer">
          {t('More in the FAQ')}
        </a>
      </p>
    </Card>
  );
}

// ---------- Réseau ----------

const ROLE_COLOR = { management: '#a1a7b3', ndi: '#c084fc', media1: '#2dd4bf', media2: '#f59e0b', ptp: '#f5c542', red: '#f87171', blue: '#60a5fa' };

/** Les rôles d'une interface, avec leur nom et leur couleur. */
function rolesOf(cfg: HwConfig, name: string): { label: string; color: string }[] {
  const n = cfg.network;
  const redundant = n.mediaMode !== 'separate';
  const out: { label: string; color: string }[] = [];
  if (n.media1 === name) out.push(redundant ? { label: t('ST 2110 red'), color: ROLE_COLOR.red } : { label: t('Media 1'), color: ROLE_COLOR.media1 });
  if (n.media2 === name) out.push(redundant ? { label: t('ST 2110 blue'), color: ROLE_COLOR.blue } : { label: t('Media 2'), color: ROLE_COLOR.media2 });
  if (n.ptp === name) out.push({ label: 'PTP', color: ROLE_COLOR.ptp });
  if (n.ndi === name) out.push({ label: 'NDI', color: ROLE_COLOR.ndi });
  if (n.management === name) out.push({ label: t('Management'), color: ROLE_COLOR.management });
  return out;
}

function speed(mb?: number | null) {
  if (!mb) return '—';
  return mb >= 1000 ? `${mb / 1000} Gb/s` : `${mb} Mb/s`;
}

export function nicOptions(nics: Nic[]): DropOption<string>[] {
  return [{ value: '', label: t('None') }, ...nics.map((n) => ({ value: n.name, label: n.name, note: n.ipv4[0] ?? '' }))];
}

type RoleKey = 'management' | 'ndi' | 'ptp' | 'media1' | 'media2';

/** Les rôles qu'un port peut prendre, dans l'ordre où on les propose. */
function roleChoices(cfg: HwConfig): { k: RoleKey; label: string; color: string }[] {
  const redundant = cfg.network.mediaMode !== 'separate';
  return [
    { k: 'media1', label: redundant ? t('ST 2110 red') : t('Media 1'), color: redundant ? ROLE_COLOR.red : ROLE_COLOR.media1 },
    { k: 'media2', label: redundant ? t('ST 2110 blue') : t('Media 2'), color: redundant ? ROLE_COLOR.blue : ROLE_COLOR.media2 },
    { k: 'ptp', label: 'PTP', color: ROLE_COLOR.ptp },
    { k: 'ndi', label: 'NDI', color: ROLE_COLOR.ndi },
    { k: 'management', label: t('Management'), color: ROLE_COLOR.management },
  ];
}

/** Ce que fait chaque rôle, dans l'ordre où on les règle. */
function roleRows(cfg: HwConfig): { k: RoleKey; label: string; color: string; help: string }[] {
  const redundant = cfg.network.mediaMode !== 'separate';
  const by = Object.fromEntries(roleChoices(cfg).map((r) => [r.k, r]));
  return [
    { ...by.management, help: t('The cockpit, the apps, SSH and the updates (the port of the default route)') },
    { ...by.ptp, help: t('The clock: the port that hears the PTP grandmaster, ideally with a hardware clock') },
    { ...by.media1, help: redundant ? t('ST 2110 flows, red network (SMPTE 2022-7)') : t('ST 2110 flows, first media port') },
    { ...by.media2, help: redundant ? t('ST 2110 flows, blue network (SMPTE 2022-7)') : t('ST 2110 flows, second media port') },
    { ...by.ndi, help: t('NDI sources and outputs (empty: the management port)') },
  ];
}

/** L'état d'un port en une ligne : lien, vitesse, adresse. */
function NicState({ n }: { n?: Nic }) {
  if (!n) return <span className="st-muted">—</span>;
  return (
    <span className="core-nic-state">
      <span className={`st-dot ${n.up ? 'ok' : n.up === false ? 'bad' : ''}`} />
      <span>{n.up === false ? t('No link') : speed(n.speed)}</span>
      <span className="st-muted st-mono">{n.ipv4[0] ?? t('no address')}</span>
    </span>
  );
}

/** Les rôles des ports : une ligne par rôle, le port choisi dans une liste. */
function RolesCard({ nics, cfg }: { nics: Nic[]; cfg: HwConfig }) {
  const n = cfg.network as Record<RoleKey, string>;
  const usable = nics.filter((x) => x.kind !== 'virtual' || x.ipv4.length > 0);
  const options = (current: string): DropOption<string>[] => {
    const list = usable.some((x) => x.name === current) || !current ? usable : [...usable, { name: current, ipv4: [], onboard: false } as Nic];
    return [
      { value: '', label: t('None') },
      ...list.map((x) => ({ value: x.name, label: x.name, note: [x.model ?? (x.onboard ? t('motherboard') : x.kind === 'virtual' ? t('virtual') : ''), x.ipv4[0], x.speed ? speed(x.speed) : ''].filter(Boolean).join(' · ') })),
    ];
  };
  const set = (k: RoleKey, v: string) =>
    editHw((x) => {
      const m = x.network as Record<RoleKey, string>;
      m[k] = v;
      // Les deux ports média sont deux interfaces différentes.
      if (v && k === 'media1' && m.media2 === v) m.media2 = '';
      if (v && k === 'media2' && m.media1 === v) m.media1 = '';
    });
  return (
    <Card icon={<Cable size={16} />} title={t('Roles of the ports')}>
      <table className="st-table core-roles">
        <tbody>
          {roleRows(cfg).map((r) => {
            const nic = nics.find((x) => x.name === n[r.k]);
            return (
              <tr key={r.k}>
                <td>
                  <span className="core-hw-role on" style={{ ['--c' as string]: r.color }}>
                    {r.label}
                  </span>
                  <div className="st-muted core-role-help">{r.help}</div>
                </td>
                <td className="core-role-port">
                  <Dropdown value={n[r.k] ?? ''} options={options(n[r.k] ?? '')} onChange={(v) => set(r.k, v)} />
                </td>
                <td>
                  {!n[r.k] ? (
                    <Badge tone={r.k === 'management' ? 'warn' : undefined}>{t('Not given')}</Badge>
                  ) : nic ? (
                    <NicState n={nic} />
                  ) : (
                    <Badge tone="bad">{t('Not on this server')}</Badge>
                  )}
                  {r.k === 'ptp' && nic && !nic.phc && <div className="st-muted">{t('no hardware clock: less precise')}</div>}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </Card>
  );
}

/** Toutes les interfaces, rangées par carte : cartes ajoutées, carte mère, Wi-Fi, virtuelles (celles
 *  sans adresse ni rôle sont seulement comptées). */
/** Les adresses réglées par Strata, et un changement à confirmer. */
interface IfaceIp {
  name: string;
  mode: 'static' | 'dhcp';
  addresses: string[];
  gateway?: string | null;
  dns: string[];
  mtu?: number | null;
}
interface IpState {
  interfaces: IfaceIp[];
  pendingUntil: number | null;
  reverted: boolean;
  error: string | null;
  defaultRoute: string | null;
}

/** Un changement d'adresse à garder ou défaire, avant le retour arrière automatique. */
function PendingIp({ ip }: { ip: IpState }) {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(id);
  }, []);
  if (!ip.pendingUntil) return null;
  const left = Math.max(0, Math.round(ip.pendingUntil - now));
  const act = async (what: 'confirm' | 'revert') => {
    try {
      await api('POST', `/api/hardware/ip/${what}`);
      toast(what === 'confirm' ? t('Network settings kept') : t('Previous network settings restored'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <div className="core-pending">
      <span>
        <strong>{t('New network settings to confirm')}</strong> {t('Without confirmation, the previous ones come back in {time}.', { time: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}` })}
      </span>
      <span className="st-spacer" />
      <button type="button" className="st-btn small" onClick={() => void act('revert')}>
        {t('Go back now')}
      </button>
      <button type="button" className="st-btn small primary" onClick={() => void act('confirm')}>
        {t('Keep')}
      </button>
    </div>
  );
}

/** Les adresses d'une interface : celles du système (Ubuntu), DHCP, ou fixes. */
function IpModal({ nic, current, onClose }: { nic: Nic; current?: IfaceIp; onClose: () => void }) {
  const [mode, setMode] = useState<'system' | 'dhcp' | 'static'>(current?.mode ?? 'system');
  const [addresses, setAddresses] = useState((current?.addresses ?? (nic.ipv4.length ? nic.ipv4 : [])).join(', '));
  const [gateway, setGateway] = useState(current?.gateway ?? '');
  const [dns, setDns] = useState((current?.dns ?? []).join(', '));
  const [mtu, setMtu] = useState(current?.mtu ? String(current.mtu) : '');
  const [busy, setBusy] = useState(false);
  const list = (s: string) => s.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean);
  const save = async () => {
    setBusy(true);
    try {
      const r = await api<{ guard: boolean; movedTo?: string | null }>('PUT', `/api/hardware/ip/${encodeURIComponent(nic.name)}`, {
        mode,
        addresses: list(addresses),
        gateway: gateway.trim() || null,
        dns: list(dns),
        mtu: mtu.trim() ? Number(mtu) : null,
      });
      onClose();
      if (r.movedTo) {
        movedTo(`${location.protocol}//${r.movedTo}${location.port ? `:${location.port}` : ''}/reglages/reseau`);
      } else {
        toast(r.guard ? t('Applied: confirm it within 2 minutes, or the previous settings come back') : t('Network settings applied'));
      }
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('Addresses of {name}', { name: nic.name })}
      icon={<NetIcon size={16} />}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy}>
            {t('Apply')}
          </button>
        </>
      }
    >
      <Field label={t('Addresses')} group>
        <Segmented<'system' | 'dhcp' | 'static'>
          value={mode}
          onChange={setMode}
          options={[
            { value: 'system', label: t('As set by Ubuntu') },
            { value: 'dhcp', label: 'DHCP' },
            { value: 'static', label: t('Fixed') },
          ]}
        />
      </Field>
      {mode === 'static' && (
        <FieldGrid two>
          <Field label={t('Address and prefix')}>
            <input className="st-mono" value={addresses} placeholder="10.0.0.2/24" onChange={(e) => setAddresses(e.target.value)} />
          </Field>
          <Field label={t('Gateway')}>
            <input className="st-mono" value={gateway} placeholder={t('none')} onChange={(e) => setGateway(e.target.value)} />
          </Field>
        </FieldGrid>
      )}
      {mode !== 'system' && (
        <FieldGrid two>
          <Field label={t('DNS servers')}>
            <input className="st-mono" value={dns} placeholder="10.0.0.53" onChange={(e) => setDns(e.target.value)} />
          </Field>
          <Field label="MTU">
            <input className="st-mono" value={mtu} placeholder="1500 / 9000" onChange={(e) => setMtu(e.target.value.replace(/[^0-9]/g, ''))} />
          </Field>
        </FieldGrid>
      )}
      <p className="st-muted core-note">
        {mode === 'system'
          ? t('The interface goes back to the settings of Ubuntu (netplan).')
          : t('If this is the interface you reach the server through, the change must be confirmed within 2 minutes; otherwise the previous settings come back by themselves.')}
      </p>
    </Modal>
  );
}

function InterfacesCard({ nics, cfg, ip }: { nics: Nic[]; cfg: HwConfig; ip: IpState | null }) {
  const [editing, setEditing] = useState<Nic | null>(null);
  const groups: { title: string; note?: string; list: Nic[] }[] = [];
  const cards = new Map<string, Nic[]>();
  const board: Nic[] = [];
  const wifi: Nic[] = [];
  const virt: Nic[] = [];
  for (const x of nics) {
    if (x.kind === 'virtual') virt.push(x);
    else if (x.kind === 'wifi') wifi.push(x);
    else if (x.pci && !x.onboard) cards.set(x.pci, [...(cards.get(x.pci) ?? []), x]);
    else board.push(x);
  }
  for (const [pci, ports] of cards) groups.push({ title: ports[0].model ?? t('Network card'), note: pci, list: ports.sort((a, b) => (a.port ?? 0) - (b.port ?? 0)) });
  if (board.length) groups.push({ title: t('Motherboard'), list: board });
  if (wifi.length) groups.push({ title: 'Wi-Fi', list: wifi });
  const shown = virt.filter((x) => x.ipv4.length > 0 || rolesOf(cfg, x.name).length > 0);
  if (shown.length) groups.push({ title: t('Virtual'), list: shown });
  const hidden = virt.length - shown.length;
  return (
    <Card icon={<NetIcon size={16} />} title={t('Interfaces')}>
      <table className="st-table">
        <thead>
          <tr>
            <th>{t('Interface')}</th>
            <th>{t('Address')}</th>
            <th>{t('Link')}</th>
            <th>MTU</th>
            <th>{t('Roles')}</th>
            <th className="r" />
          </tr>
        </thead>
        <tbody>
          {groups.map((g) => [
            <tr key={`g-${g.title}-${g.note ?? ''}`} className="core-table-group">
              <td colSpan={6}>
                {g.title} {g.note && <span className="st-mono">{g.note}</span>}
              </td>
            </tr>,
            ...g.list.map((x) => (
              <tr key={x.name}>
                <td>
                  <strong className="st-mono">{x.name}</strong>
                  {x.connector === 'sfp' && <span className="st-muted"> · SFP</span>}
                </td>
                <td>
                  <span className="st-mono">{x.ipv4.join(', ') || <span className="st-muted">—</span>}</span>{' '}
                  {(() => {
                    const set = ip?.interfaces.find((i) => i.name === x.name);
                    return set ? <Badge tone="ok">{set.mode === 'dhcp' ? 'DHCP' : t('fixed')}</Badge> : null;
                  })()}
                </td>
                <td>
                  <span className="core-nic-state">
                    <span className={`st-dot ${x.up ? 'ok' : x.up === false ? 'bad' : ''}`} />
                    {x.up === false ? t('No link') : speed(x.speed)}
                  </span>
                </td>
                <td className="st-mono st-muted">{x.mtu ?? '—'}</td>
                <td>
                  <span className="core-chips">
                    {rolesOf(cfg, x.name).map((r) => (
                      <span key={r.label} className="core-hw-role" style={{ ['--c' as string]: r.color }}>
                        {r.label}
                      </span>
                    ))}
                  </span>
                </td>
                <td className="r">
                  {x.kind !== 'virtual' && (
                    <button type="button" className="st-icon-btn ghost" title={t('Addresses')} onClick={() => setEditing(x)}>
                      <Pencil size={14} />
                    </button>
                  )}
                </td>
              </tr>
            )),
          ])}
        </tbody>
      </table>
      {hidden > 0 && <p className="st-muted core-note">{tn(hidden, '{n} virtual interface without address is not shown', '{n} virtual interfaces without address are not shown')}</p>}
      {ip?.error && <p className="core-warn">{friendly(ip.error)}</p>}
      {editing && <IpModal nic={editing} current={ip?.interfaces.find((i) => i.name === editing.name)} onClose={() => setEditing(null)} />}
    </Card>
  );
}

/** Un débit en Mb/s, lisible. */
function rate(mbps: number): string {
  return mbps >= 1000 ? `${(mbps / 1000).toLocaleString(undefined, { maximumFractionDigits: 1 })} Gb/s` : `${Math.round(mbps)} Mb/s`;
}

/** La charge des ports média : une tuile par port, la place restante au format maison, le détail
 *  par format replié. */
export function PortsLoad({ cap }: { cap: Capacity | null }) {
  if (!cap || cap.ports.length === 0) return null;
  const margin = Math.round(cap.headroom * 100);
  const row = (p: Capacity['ports'][number], dir: 'rx' | 'tx') => {
    const used = p.used[dir];
    const pctOf = p.speed ? (used / p.speed) * 100 : 0;
    return (
      <div className="core-port-row" title={p.measured ? t('Measured {m} · planned {p}', { m: rate(p.measured[dir]), p: rate(p.planned[dir]) }) : t('Planned {p}', { p: rate(p.planned[dir]) })}>
        <span className="st-muted">{dir === 'rx' ? t('Received') : t('Sent')}</span>
        {p.speed ? <Meter value={pctOf} warn={margin - 10} bad={margin} /> : <span />}
        <span className="st-mono">
          {rate(used)}
          {p.speed ? <span className="st-muted"> · {Math.round(pctOf)} %</span> : null}
        </span>
      </div>
    );
  };
  const house = cap.formats.find((f) => f.name === cap.house) ?? cap.formats[0];
  const help = cap.redundant
    ? t('Used: the larger of the measured rate and what the flows set need. Margin: {m} % of the link. In SMPTE 2022-7 each flow uses both ports.', { m: margin })
    : t('Used: the larger of the measured rate and what the flows set need. Margin: {m} % of the link.', { m: margin });
  return (
    <Card
      icon={<Gauge size={16} />}
      title={
        <>
          {t('Load')} <InfoTip text={help} />
        </>
      }
    >
      <div className="core-port-tiles">
        {cap.ports.map((p) => (
          <div key={p.iface} className="core-port-tile">
            <header>
              <strong>{cap.redundant ? (p.n === 1 ? t('Port 1 · red') : t('Port 2 · blue')) : t('Port {n}', { n: p.n })}</strong>
              <span className="st-mono st-muted">{p.iface}</span>
              <span className="st-spacer" />
              {p.up === false ? <Badge tone="bad">{t('Down')}</Badge> : <span className="st-muted">{p.speed ? rate(p.speed) : t('Unknown')}</span>}
            </header>
            {row(p, 'rx')}
            {row(p, 'tx')}
            {p.dropped ? <span className="st-muted">{tn(Math.round(p.dropped), '{n} packet dropped/s', '{n} packets dropped/s')}</span> : null}
          </div>
        ))}
      </div>
      {house && house.rx != null && house.tx != null && (
        <p className="core-room">{t('Still room for {rx} received and {tx} sent flows in {format}.', { rx: String(house.rx), tx: String(house.tx), format: house.name })}</p>
      )}
      <details className="core-fold core-fold-inline">
        <summary>{t('Room by format')}</summary>
        <div className="core-fold-body">
          <table className="st-table">
            <thead>
              <tr>
                <th>{t('Format')}</th>
                <th>{t('Rate')}</th>
                <th>{t('Still room to receive')}</th>
                <th>{t('Still room to send')}</th>
              </tr>
            </thead>
            <tbody>
              {cap.formats.map((f) => (
                <tr key={f.name}>
                  <td>{f.name}</td>
                  <td className="st-mono">{rate(f.mbps)}</td>
                  <td>{f.rx ?? '—'}</td>
                  <td>{f.tx ?? '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </Card>
  );
}

const IO_HELP: Record<'off' | 'kernel' | 'afXdp' | 'dpdk', string> = {
  off: 'The flows are only set: the apps receive and send them themselves.',
  kernel: 'Through the kernel: simple, for a few HD flows.',
  afXdp: 'AF_XDP: the port stays with the kernel, much faster.',
  dpdk: 'DPDK: the fastest (UHD, many flows); the ports are reserved for ST 2110 and need their own address.',
};

/** Les ports média du ST 2110 : leur usage (2022-7 ou séparés), qui les tient (MTL), lesquels. */
export function MediaPortsCard({ draft }: { draft: HwConfig }) {
  const r = draft.network;
  const redundant = r.mediaMode !== 'separate';
  const set = (k: keyof HwConfig['network'], v: string) => editHw((x) => void ((x.network as Record<string, string>)[k] = v));
  const io = r.mediaIo ?? 'off';
  const modeHelp = redundant
    ? t('Each flow goes through both ports at once, on two networks: if one fails, the other carries on.')
    : t('Each flow goes through one port or the other: twice the bandwidth, no redundancy.');
  return (
    <Card
      icon={<Waves size={16} />}
      title={t('Media ports')}
      actions={
        <button type="button" className="st-btn small" onClick={() => navigate('/reglages/reseau')}>
          <NetIcon size={13} /> {t('Choose the ports')}
        </button>
      }
    >
      <p className="core-room">
        {redundant
          ? t('Port 1 (red): {a} · port 2 (blue): {b}', { a: r.media1 || '—', b: r.media2 || '—' })
          : t('Port 1: {a} · port 2: {b}', { a: r.media1 || '—', b: r.media2 || '—' })}
      </p>
      <FieldGrid two>
        <Field
          label={
            <>
              {t('Use of the two ports')} <InfoTip text={modeHelp} />
            </>
          }
          group
        >
          <Segmented<'redundant' | 'separate'>
            value={redundant ? 'redundant' : 'separate'}
            onChange={(v) => set('mediaMode', v)}
            options={[
              { value: 'redundant', label: t('SMPTE 2022-7 (red + blue)') },
              { value: 'separate', label: t('Two separate ports') },
            ]}
          />
        </Field>
        <Field
          label={
            <>
              {t('Flows received and sent by the Core (MTL)')} <InfoTip text={t(IO_HELP[io])} />
            </>
          }
          group
        >
          <Segmented<'off' | 'kernel' | 'afXdp' | 'dpdk'>
            value={io}
            onChange={(v) => set('mediaIo', v)}
            options={[
              { value: 'off', label: t('No') },
              { value: 'kernel', label: t('Kernel') },
              { value: 'afXdp', label: 'AF_XDP' },
              { value: 'dpdk', label: 'DPDK' },
            ]}
          />
        </Field>
      </FieldGrid>
      {io === 'dpdk' && (
        <>
          <p className="st-muted core-note">{t(IO_HELP.dpdk)}</p>
          <FieldGrid two>
            <Field label={t('Address of port 1')}>
              <input className="st-mono" value={r.media1Address ?? ''} placeholder="10.10.1.21/24" onChange={(e) => set('media1Address', e.target.value)} />
            </Field>
            <Field label={t('Address of port 2')}>
              <input className="st-mono" value={r.media2Address ?? ''} placeholder="10.20.1.21/24" onChange={(e) => set('media2Address', e.target.value)} />
            </Field>
          </FieldGrid>
        </>
      )}
    </Card>
  );
}

/** NMOS : le Core annoncé en mDNS (sans registre) et branché par un contrôleur (Buttons…). */
export function NmosCard({ draft, opts, status }: { draft: HwConfig; opts: DropOption<string>[]; status: NmosStatus | null }) {
  const n = draft.nmos ?? { enabled: false, port: 3212, interface: '' };
  const set = (fn: (x: NonNullable<HwConfig['nmos']>) => void) =>
    editHw((x) => {
      x.nmos = { ...(x.nmos ?? { enabled: false, port: 3212, interface: '' }) };
      fn(x.nmos);
    });
  const badge = !n.enabled ? undefined : status?.error ? <Badge tone="bad">{t('Error')}</Badge> : status?.running ? <Badge tone="ok">{t('Announced')}</Badge> : undefined;
  return (
    <Card icon={<Cable size={16} />} title="NMOS (IS-04 · IS-05)" actions={badge}>
      <span className="core-service">
        <Switch checked={n.enabled} onChange={(v) => set((x) => void (x.enabled = v))} label={t('Announce the ST 2110 flows to an NMOS controller')} />
        <InfoTip text={t('Without a registry: the Core announces itself in mDNS (peer-to-peer) and the controller connects the receivers. The addresses of the flows sent stay those set here.')} />
      </span>
      {n.enabled && (
        <>
          {status?.error ? <p className="core-warn">{friendly(status.error)}</p> : status?.running && status.url ? <p className="core-note st-mono">{status.url}</p> : null}
          <FieldGrid two>
            <Field
              label={
                <>
                  {t('Interface')} <InfoTip text={t('The controller reaches the Core through it.')} />
                </>
              }
              group
            >
              <Dropdown value={n.interface} options={[{ value: '', label: t('Management interface') }, ...opts.filter((o) => o.value !== '')]} onChange={(v) => set((x) => void (x.interface = v))} />
            </Field>
            <Field label={t('Port')}>
              <NumberField value={n.port} min={1} max={65535} onChange={(v) => set((x) => void (x.port = v))} />
            </Field>
          </FieldGrid>
          <details className="core-fold core-fold-inline" open={(n.allowed?.length ?? 0) + (n.origins?.length ?? 0) > 0 || undefined}>
            <summary>{t('Who may connect')}</summary>
            <div className="core-fold-body">
              <FieldGrid two>
                <Field
                  label={
                    <>
                      {t('Allowed controllers')} <InfoTip text={t('Addresses or networks (10.0.0.0/24); empty: any address of this network.')} />
                    </>
                  }
                >
                  <TagInput value={n.allowed ?? []} onChange={(v) => set((x) => void (x.allowed = v))} placeholder="10.10.0.0/24" />
                </Field>
                <Field
                  label={
                    <>
                      {t('Web pages allowed to connect')} <InfoTip text={t('Only for a controller that runs in a web browser (http://10.0.0.5:8080). Others can only read.')} />
                    </>
                  }
                >
                  <TagInput value={n.origins ?? []} onChange={(v) => set((x) => void (x.origins = v))} placeholder="http://10.10.0.5:8080" />
                </Field>
              </FieldGrid>
            </div>
          </details>
        </>
      )}
    </Card>
  );
}

/** Réseau : les cartes de la machine et leurs rôles (un clic sur un port). Le ST 2110 (usage des
 *  ports, charge, NMOS) est sur sa page. */
export function NetworkPage() {
  const ip = usePoll<IpState>('/api/hardware/ip');
  const hw = useHardware();
  if (!hw) return null;
  const [snap, draft] = hw;
  return (
    <>
      <PageHead title={t('Network')} sub={tn(snap.nics.length, '{n} interface', '{n} interfaces')}>
        <Rescan />
      </PageHead>
      {ip && <PendingIp ip={ip} />}
      <RolesCard nics={snap.nics} cfg={draft} />
      <InterfacesCard nics={snap.nics} cfg={draft} ip={ip} />
      <HwSaveBar />
    </>
  );
}

// ---------- NDI ----------

/** Les sources NDI du réseau, cherchées à l'ouverture puis toutes les 10 s, chacune avec son
 *  aperçu (reçu en basse qualité pendant qu'on regarde). */
export { NdiPage } from './Ndi';
export { ClockPage } from './Clock';
