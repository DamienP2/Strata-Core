// Maquette : Flux › SDI, avec un troisième onglet « Réglages » après In et Out. Il réunit ce qui est
// aujourd'hui dans Matériel › Cartes SDI et dans la Synchro : la cadence maison, la référence de chaque
// carte (signal sur l'entrée REF, calage, cadence vue), chaque carte DeckLink (mode des connecteurs,
// entrée ou sortie par connecteur, sorties calées sur la REF et leur décalage, pilote et firmware), puis
// la surveillance (le calage dans le temps, les images répétées ou sautées par sortie). Les changements
// passent par les changements en attente du Core (Enregistrer en haut). La liste discrète en haut change
// la situation montrée.
// Faite avec les vrais composants et le vrai CSS du Core ; données fausses, sans serveur.
// Construite par docs/maquettes/build-sdi.mjs en un seul fichier : docs/maquettes/sdi.html.
import { StrictMode, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Activity, Archive, ArrowDownToLine, ArrowLeftRight, ArrowRight, ArrowUpFromLine, BellRing, BrainCircuit, Cable, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort,
  FileCog, FlaskConical, Gauge, Globe, Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, MonitorPlay, MonitorUp, Moon, Network, Newspaper, RotateCcw, Save, ScrollText,
  Server as ServersIcon, ServerCog, Settings as SettingsIcon, Sun, Timer, ToggleRight, Trash2, Undo2, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { DialogHost, Dropdown, Field, Modal, NavItem, NavSection, NumberField, Segmented, ServerClock, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t, type FieldChange } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Bento, Tile } from '../src/settings/Bento';
import { Band, Bands, Lane, LaneAddr } from '../src/settings/FlowBand';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { Kv, State } from '../src/settings/hardware/bits';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type Tone = 'ok' | 'warn' | 'bad';
type Rate = '25' | '29.97' | '30' | '24' | '23.98';
type Fn = 'input' | 'output';
type Prof = 'indep' | 'pairs';
type Val = string | number | boolean;

/** Les réglages, à plat : `rate` (la cadence maison, Synchro), puis par carte (`cards[].…` du Core) :
 *  `c1.present` (oubliée : false), `c1.profile` (profil Desktop Video), `c1.fn0`… (le rôle de chaque
 *  connecteur), `c1.genlock` (sorties calées sur la REF), `c1.offset` (leur décalage, en pixels). */
type Cfg = Record<string, Val>;

interface Ref {
  kind: 'blackBurst' | 'triLevel';
  format: string;
  /** La famille de cadence : celle qu'elle peut tenir. */
  fam: string;
}
interface Card {
  id: string;
  name: string;
  model: string;
  connectors: number;
  firmware: string;
  /** Vue par le pilote. */
  present: boolean;
  ref: Ref | null;
  losses: number;
  /** Le calage dans le temps, du plus ancien au plus récent (null : carte pas vue). */
  history: (Tone | null)[];
}
interface World {
  id: string;
  label: string;
  driver: string;
  cards: Card[];
  cfg: Cfg;
}

const RATES: { value: Rate; label: string; fam: string }[] = [
  { value: '25', label: '25 (50 Hz)', fam: '50' },
  { value: '29.97', label: '29,97 (59,94 Hz)', fam: '59.94' },
  { value: '30', label: '30 (60 Hz)', fam: '60' },
  { value: '24', label: '24', fam: '24' },
  { value: '23.98', label: '23,98', fam: '23.98' },
];
const famOf = (r: Val) => RATES.find((x) => x.value === r)?.fam ?? '50';
const hz = (fam: string) => `${fam.replace('.', ',')} Hz`;

const SLOTS = 60;
const hist = (tail: (Tone | null)[] = []) => [...Array<Tone>(SLOTS - tail.length).fill('ok'), ...tail];
const BB: Ref = { kind: 'blackBurst', format: '625i50', fam: '50' };
const C1: Card = { id: 'c1', name: 'Carte 1', model: 'DeckLink 8K Pro', connectors: 4, firmware: '14.2', present: true, ref: BB, losses: 0, history: hist() };
const C2: Card = { id: 'c2', name: 'Carte 2', model: 'DeckLink Duo 2', connectors: 4, firmware: '14.2', present: true, ref: BB, losses: 0, history: hist() };
const CFG: Cfg = {
  rate: '25',
  'c1.present': true,
  'c1.profile': 'indep',
  'c1.fn0': 'input',
  'c1.fn1': 'input',
  'c1.fn2': 'output',
  'c1.fn3': 'output',
  'c1.genlock': true,
  'c1.offset': 0,
  'c2.present': true,
  'c2.profile': 'pairs',
  'c2.fn0': 'input',
  'c2.fn1': 'output',
  'c2.fn2': 'output',
  'c2.fn3': 'output',
  'c2.genlock': true,
  'c2.offset': 0,
};

const WORLDS: World[] = [
  { id: 'ok', label: 'Référence OK', driver: '14.2.1', cards: [C1, C2], cfg: CFG },
  {
    id: 'lost',
    label: 'Référence perdue',
    driver: '14.2.1',
    cards: [C1, { ...C2, ref: null, losses: 2, history: hist([...Array(6).fill('bad'), 'ok', 'ok', ...Array(12).fill('bad')]) }],
    cfg: CFG,
  },
  {
    id: 'rate',
    label: 'Mauvaise cadence',
    driver: '14.2.1',
    cards: [
      { ...C1, ref: { kind: 'triLevel', format: '1080i59.94', fam: '59.94' }, history: hist(Array(30).fill('bad')) },
      { ...C2, ref: { kind: 'triLevel', format: '1080i59.94', fam: '59.94' }, history: hist(Array(30).fill('bad')) },
    ],
    cfg: CFG,
  },
  {
    id: 'absent',
    label: 'Carte absente',
    driver: '14.2.1',
    cards: [C1, { ...C2, present: false, ref: null, history: hist(Array(22).fill(null)) }],
    cfg: CFG,
  },
];

// ---------- Les mots ----------
const PROF: Record<Prof, string> = { indep: t('Independent'), pairs: t('In pairs') };
const FN: Record<Fn, string> = { input: t('Input'), output: t('Output') };
const refText = (r: Ref) => `${r.kind === 'triLevel' ? 'Tri-level' : 'Black burst'} ${r.format}`;

function label(k: string, cards: Card[]): [string | null, string] {
  if (k === 'rate') return [null, 'Cadence maison'];
  const [id, f] = k.split('.');
  const card = cards.find((c) => c.id === id)?.name ?? id;
  if (f === 'present') return [card, card];
  if (f === 'profile') return [card, t('Connectors')];
  if (f === 'genlock') return [card, t('Outputs')];
  if (f === 'offset') return [card, t('Offset')];
  return [card, `SDI ${Number(f.slice(2)) + 1}`];
}
function show(k: string, v: Val): string {
  if (k === 'rate') return RATES.find((x) => x.value === v)?.label ?? String(v);
  const f = k.split('.')[1];
  if (f === 'present') return v ? 'Gardée' : 'Oubliée';
  if (f === 'profile') return PROF[v as Prof];
  if (f === 'genlock') return v ? t('Locked to REF') : t('Internal clock');
  if (f === 'offset') return `${v} px`;
  return FN[v as Fn];
}

/** Le connecteur `i` d'une carte en paires : les connecteurs pairs sont la sortie de leur paire. */
const paired = (c: Cfg, id: string, i: number) => c[`${id}.profile`] === 'pairs' && i % 2 === 1;
const fnOf = (c: Cfg, id: string, i: number): Fn => (paired(c, id, i) ? 'output' : (c[`${id}.fn${i}`] as Fn));

// ---------- Ce qui tourne (les réglages enregistrés, sur ces cartes) ----------
interface CardRun {
  tone: Tone | null;
  /** Ce que dit la REF : « Verrouillée », « Pas de signal », « 59,94 Hz ». */
  text: string;
  locked: boolean;
}
function runOf(card: Card, c: Cfg): CardRun {
  if (!card.present) return { tone: null, text: '—', locked: false };
  if (!card.ref) return { tone: 'bad', text: t('Not locked'), locked: false };
  if (card.ref.fam !== famOf(c.rate)) return { tone: 'bad', text: hz(card.ref.fam), locked: false };
  return { tone: 'ok', text: t('Locked'), locked: true };
}

// ---------- Les mesures, en direct ----------
interface Slip {
  rep: number;
  skip: number;
  /** Le tic du dernier compté. */
  last: number;
}
interface Sim {
  t: number;
  history: Record<string, (Tone | null)[]>;
  slips: Record<string, Slip>;
}
const outsOf = (w: World, c: Cfg) => w.cards.filter((k) => k.present).flatMap((k) => Array.from({ length: k.connectors }, (_, i) => i).filter((i) => fnOf(c, k.id, i) === 'output').map((i) => ({ card: k, i, id: `${k.id}/${i}` })));

function startSim(w: World): Sim {
  const slips: Record<string, Slip> = {};
  for (const o of outsOf(w, w.cfg)) {
    const r = runOf(o.card, w.cfg);
    slips[o.id] = { rep: r.locked || !w.cfg[`${o.card.id}.genlock`] ? 0 : 140 + o.i * 7, skip: o.card.ref && !r.locked ? 120 + o.i * 5 : 0, last: 0 };
  }
  return { t: 0, history: Object.fromEntries(w.cards.map((k) => [k.id, k.history])), slips };
}
function step(s: Sim, w: World, c: Cfg): Sim {
  const slips = { ...s.slips };
  for (const o of outsOf(w, c)) {
    const r = runOf(o.card, c);
    const cur = slips[o.id] ?? { rep: 0, skip: 0, last: -99 };
    if (r.locked || !c[`${o.card.id}.genlock`]) continue;
    const rep = Math.random() < 0.3 ? 1 : 0;
    const skip = o.card.ref && Math.random() < 0.25 ? 1 : 0;
    if (rep || skip) slips[o.id] = { rep: cur.rep + rep, skip: cur.skip + skip, last: s.t + 1 };
  }
  // Une case toutes les 3 s (30 s en vrai).
  const shift = (s.t + 1) % 3 === 0;
  const history = Object.fromEntries(w.cards.map((k) => [k.id, shift ? [...s.history[k.id].slice(1), runOf(k, c).tone] : s.history[k.id]]));
  return { t: s.t + 1, history, slips };
}

// ---------- In et Out (simplifiés) ----------
const FMT: Record<string, string | null> = { 'c1/0': '1080i50', 'c1/1': '1080i50', 'c2/0': null };
const USE: Record<string, string> = { 'c1/0': 'LiveCut', 'c1/1': 'LiveCut · Multiview', 'c2/0': '—', 'c1/2': 'LiveCut · PGM', 'c1/3': 'Multiview', 'c2/1': 'Sortie de sa paire', 'c2/2': 'LiveCut · Clean', 'c2/3': '—' };
const PICS = ['', 'b', 'c'];

function PortsTab({ w, c, dir }: { w: World; c: Cfg; dir: Fn }) {
  const list = w.cards.filter((k) => k.present).flatMap((k) => Array.from({ length: k.connectors }, (_, i) => ({ k, i })).filter(({ i }) => fnOf(c, k.id, i) === dir));
  return (
    <Bands>
      {list.map(({ k, i }, n) => {
        const id = `${k.id}/${i}`;
        const input = dir === 'input';
        const fmt = input ? FMT[id] ?? null : '1080i50';
        const pair = paired(c, k.id, i);
        const on = input ? !!fmt : !pair && USE[id] !== '—';
        const [tone, state]: [Tone | undefined, string] = input ? (fmt ? ['ok', t('Signal')] : ['warn', t('No signal')]) : on ? ['ok', t('Sending')] : [undefined, pair ? t('Output of its pair') : t('Nothing sent')];
        return (
          <Band
            key={id}
            pic={<div className={`mq-pic ${on ? `on ${PICS[n % 3]}` : ''}`}>{on ? '' : '—'}</div>}
            name={`SDI ${i + 1}`}
            from={k.name}
            tone={tone}
            state={state}
            use={<span className="st-muted">{USE[id] ?? '—'}</span>}
            on={on}
            lanes={
              <Lane
                title={
                  <>
                    {input ? <ArrowDownToLine size={12} /> : <ArrowUpFromLine size={12} />}
                    {input ? t('Input') : t('Output')}
                  </>
                }
                what={fmt ?? '—'}
              >
                <LaneAddr tone={tone === 'ok' ? 'ok' : undefined}>{fmt ? 'HD-SDI' : '—'}</LaneAddr>
              </Lane>
            }
            sw={input ? undefined : <Switch checked={on} onChange={() => {}} />}
            onOpen={() => {}}
          />
        );
      })}
    </Bands>
  );
}

// ---------- Réglages ----------
type Mark = (k: string) => FieldChange | undefined;
type Put = (p: Cfg) => void;

function SettingsTab({ w, c, saved, sim, mk, put }: { w: World; c: Cfg; saved: Cfg; sim: Sim; mk: Mark; put: Put }) {
  const fam = famOf(saved.rate);
  const outs = outsOf(w, saved);
  const slipped = outs.filter((o) => (sim.slips[o.id]?.rep ?? 0) + (sim.slips[o.id]?.skip ?? 0) > 0);
  const num = (v: number) => (v ? String(v) : '');
  return (
    <Bento>
      <Tile icon={<Timer size={15} />} title={t('House format')} span={1}>
        <Field label={t('Frame rate')} changed={mk('rate')}>
          <Dropdown value={c.rate as Rate} options={RATES} onChange={(v) => put({ rate: v })} />
        </Field>
      </Tile>
      <Tile icon={<Clock size={15} />} title={t('Reference')} span={3} flush>
        <table className="core-ctbl dense">
          <thead>
            <tr>
              <th />
              <th>{t('REF signal')}</th>
              <th>{t('State')}</th>
              <th className="r">{t('Losses of lock')}</th>
            </tr>
          </thead>
          <tbody>
            {w.cards.map((k) => {
              const r = runOf(k, saved);
              return (
                <tr key={k.id} data-ref={k.id}>
                  <td>
                    {k.name}
                    <span className="mq-sub">{k.model}</span>
                  </td>
                  <td>{!k.present ? <span className="st-muted">—</span> : k.ref ? <span className="st-mono">{refText(k.ref)}</span> : <State tone="bad">{t('No signal')}</State>}</td>
                  <td>{r.tone ? <State tone={r.tone}>{k.ref && !r.locked ? `${hz(k.ref.fam)} · maison ${hz(fam)}` : r.text}</State> : <State tone="warn">{t('Not seen any more')}</State>}</td>
                  <td className="r st-mono">{k.present ? k.losses : '—'}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </Tile>

      {w.cards.map((k) => {
        const forgotten = c[`${k.id}.present`] === false;
        if (!k.present)
          return (
            <Tile
              key={k.id}
              icon={<MonitorPlay size={15} />}
              title={k.model}
              span={2}
              right={
                forgotten ? (
                  <button type="button" className="st-btn small" onClick={() => put({ [`${k.id}.present`]: true })}>
                    <Undo2 size={13} /> {t('Undo')}
                  </button>
                ) : (
                  <button type="button" className="st-btn small danger" onClick={() => put({ [`${k.id}.present`]: false })}>
                    <Trash2 size={13} /> {t('Forget')}
                  </button>
                )
              }
            >
              <div className="mq-off">
                <State tone="warn">{forgotten ? 'Oubliée' : t('Not seen any more')}</State>
                <span className="st-muted">{k.name}</span>
              </div>
            </Tile>
          );
        const pairs = c[`${k.id}.profile`] === 'pairs';
        const genlock = !!c[`${k.id}.genlock`];
        return (
          <Tile key={k.id} icon={<MonitorPlay size={15} />} title={k.model} span={2} right={<span className="st-muted">{k.name}</span>}>
            <div className="mq-two">
              <Field label={t('Connectors')} group changed={mk(`${k.id}.profile`)}>
                <Segmented<Prof> className="core-seg-full" value={pairs ? 'pairs' : 'indep'} options={(['indep', 'pairs'] as Prof[]).map((v) => ({ value: v, label: PROF[v] }))} onChange={(v) => put({ [`${k.id}.profile`]: v })} />
              </Field>
              <Field label={t('Outputs')} group changed={mk(`${k.id}.genlock`)}>
                <Segmented<'genlock' | 'internal'>
                  className="core-seg-full"
                  value={genlock ? 'genlock' : 'internal'}
                  options={[
                    { value: 'genlock', label: t('Locked to REF') },
                    { value: 'internal', label: t('Internal clock') },
                  ]}
                  onChange={(v) => put({ [`${k.id}.genlock`]: v === 'genlock' })}
                />
              </Field>
            </div>
            <table className="core-ctbl dense mq-conns">
              <tbody>
                {Array.from({ length: k.connectors }, (_, i) => {
                  const key = `${k.id}.fn${i}`;
                  const p = paired(c, k.id, i);
                  const ch = p ? undefined : mk(key);
                  return (
                    <tr key={i}>
                      <td>SDI {i + 1}</td>
                      <td>
                        {p ? (
                          <span className="st-muted">{t('Output of its pair')}</span>
                        ) : (
                          <Field label="" group changed={ch} className="mq-fn">
                            <Segmented<Fn> className="core-seg-full" value={c[key] as Fn} options={(['input', 'output'] as Fn[]).map((v) => ({ value: v, label: FN[v] }))} onChange={(v) => put({ [key]: v })} />
                          </Field>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
            {genlock && (
              <Field label={t('Offset')} group className="mq-offset" changed={mk(`${k.id}.offset`)}>
                <NumberField value={c[`${k.id}.offset`] as number} min={-1485000} max={1485000} suffix="px" onChange={(v) => put({ [`${k.id}.offset`]: Math.round(v) })} />
              </Field>
            )}
            <div className="core-lines">
              <Kv label={t('Driver')}>Desktop Video {w.driver}</Kv>
              <Kv label="Firmware">{k.firmware}</Kv>
            </div>
          </Tile>
        );
      })}

      <Tile icon={<Activity size={15} />} title="Calage" span={slipped.length ? 2 : 4}>
        <div className="mq-tl">
          {w.cards.map((k) => {
            const r = runOf(k, saved);
            return (
              <div key={k.id} style={{ display: 'contents' }} data-tl={k.id}>
                <span className="mq-tl-name">{k.name}</span>
                <span className="mq-strip">
                  {sim.history[k.id].map((tone, i) => (
                    <i key={i} className={tone ?? ''} />
                  ))}
                </span>
                {r.tone ? <State tone={r.tone}>{r.locked ? t('Locked') : t('Not locked')}</State> : <State>—</State>}
              </div>
            );
          })}
          <span className="mq-tl-axis">
            <span>30 min</span>
            <span>0</span>
          </span>
        </div>
      </Tile>
      {slipped.length > 0 && (
        <Tile icon={<MonitorUp size={15} />} title={t('Outputs')} span={2} flush>
          <table className="core-ctbl dense">
            <thead>
              <tr>
                <th />
                <th className="r">Répétées</th>
                <th className="r">Sautées</th>
              </tr>
            </thead>
            <tbody>
              {slipped.map((o) => (
                <tr key={o.id} data-out={o.id}>
                  <td>
                    <span className="mq-out">
                      <span className={`st-dot ${sim.t - sim.slips[o.id].last < 8 ? 'warn' : 'ok'}`} />
                      {o.card.name} · SDI {o.i + 1}
                    </span>
                  </td>
                  <td className="r st-mono">{num(sim.slips[o.id].rep)}</td>
                  <td className="r st-mono">{num(sim.slips[o.id].skip)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Tile>
      )}
    </Bento>
  );
}

// ---------- Le récapitulatif ----------
interface Line {
  key: string;
  card: string | null;
  what: string;
  from: string;
  to: string;
}

function Recap({ lines, busy, onDrop, onSave, onClose }: { lines: Line[]; busy: boolean; onDrop: (k: string) => void; onSave: () => void; onClose: () => void }) {
  const n = lines.length;
  return (
    <Modal
      wide
      title={
        <>
          {t('Changes')} <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && onSave()}
      footer={
        <button type="submit" className="st-btn primary" disabled={busy}>
          <Save size={14} /> Enregistrer {n} changement{n > 1 ? 's' : ''}
        </button>
      }
    >
      <div className="core-recap">
        {lines.map((l) => (
          <div key={l.key} className="core-recap-l">
            <span className="core-recap-path">
              <span>{t('Flows')}</span>
              <ChevronRight size={12} />
              <span>SDI</span>
              {l.card && l.card !== l.what && (
                <>
                  <ChevronRight size={12} />
                  <span>{l.card}</span>
                </>
              )}
              <ChevronRight size={12} />
              <b>{l.what}</b>
            </span>
            <span className="core-recap-v">
              <span className="core-recap-old">{l.from}</span>
              <ArrowRight size={13} />
              <span className="core-recap-new">{l.to}</span>
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(l.key)}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

// ---------- Le menu ----------
const APPS = [
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid' },
  { id: 'recplay', name: 'RecPlay', icon: 'recplay' },
];

function Nav({ pending }: { pending: number }) {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} pending={pending} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} on={k === 'sdi'} pending={k === 'sdi' ? pending : undefined} onClick={go} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

// ---------- L'appli ----------
type Tab = 'in' | 'out' | 'reglages';

function App() {
  const [w, setW] = useState<World>(WORLDS[0]);
  const [saved, setSaved] = useState<Cfg>(WORLDS[0].cfg);
  const [draft, setDraft] = useState<Cfg>(WORLDS[0].cfg);
  const [sim, setSim] = useState<Sim>(() => startSim(WORLDS[0]));
  const [tab, setTab] = useState<Tab>('reglages');
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [dark, setDark] = useState(true);
  const gen = useRef(0);

  // Une carte oubliée et enregistrée disparaît.
  const shown: World = { ...w, cards: w.cards.filter((k) => saved[`${k.id}.present`] !== false) };
  const live = useRef({ w: shown, saved });
  live.current = { w: shown, saved };
  useEffect(() => {
    const id = setInterval(() => setSim((x) => step(x, live.current.w, live.current.saved)), 1000);
    return () => clearInterval(id);
  }, []);

  const keys = Object.keys(saved).filter((k) => saved[k] !== draft[k]);
  const n = keys.length;
  const lines: Line[] = keys.map((k) => {
    const [card, what] = label(k, w.cards);
    return { key: k, card, what, from: show(k, saved[k]), to: show(k, draft[k]) };
  });
  const put: Put = (p) => setDraft((d) => ({ ...d, ...p }));
  const mk: Mark = (k) => (saved[k] === draft[k] ? undefined : { old: show(k, saved[k]), revert: () => put({ [k]: saved[k] }) });
  const count = (dir: Fn) => shown.cards.filter((k) => k.present).reduce((s, k) => s + Array.from({ length: k.connectors }, (_, i) => i).filter((i) => fnOf(saved, k.id, i) === dir).length, 0);
  const warn = shown.cards.some((k) => runOf(k, saved).tone === 'bad' || !k.present);

  useEffect(() => {
    if (!n) setRecap(false);
  }, [n]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setRecap(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [n]);

  const pick = (id: string) => {
    const x = WORLDS.find((y) => y.id === id)!;
    gen.current++;
    setW(x);
    setSaved(x.cfg);
    setDraft(x.cfg);
    setSim(startSim(x));
    setRecap(false);
  };
  const discard = () => void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((y) => y && setDraft(saved));
  const save = () => {
    setBusy(true);
    const at = gen.current;
    setTimeout(() => {
      setBusy(false);
      if (at !== gen.current) return;
      setSaved(draft);
    }, 900);
  };

  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette : la situation montrée">
              <FlaskConical size={13} />
              <Dropdown value={w.id} options={WORLDS.map((x) => ({ value: x.id, label: x.label }))} onChange={pick} />
            </span>
            {n > 0 && (
              <span className="core-save">
                <button type="button" className="st-btn" onClick={discard}>
                  <RotateCcw size={14} /> {t('Cancel')}
                </button>
                <button type="button" className="st-btn core-save-go" onClick={() => setRecap(true)}>
                  <Save size={14} /> {t('Save')} ({n})
                </button>
              </span>
            )}
            <ServerClock />
            <button type="button" className="st-help" title={dark ? t('Light theme') : t('Dark theme')} onClick={() => { setTheme(dark ? 'light' : 'dark'); setDark(!dark); }}>
              {dark ? <Moon size={17} /> : <Sun size={17} />}
            </button>
            <button type="button" className="st-help" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav pending={n} />}>
          <PageHero
            icon={<Cable size={26} />}
            title="SDI"
            tabs={[
              { id: 'in', label: 'In', count: count('input') },
              { id: 'out', label: 'Out', count: count('output') },
              {
                id: 'reglages',
                label: (
                  <>
                    {warn && <span className="st-dot bad" />}
                    {t('Settings')}
                  </>
                ),
                pending: n,
              },
            ]}
            value={tab}
            onTab={(v) => setTab(v as Tab)}
            tabsLabel="SDI"
          />
          {tab === 'in' && <PortsTab w={shown} c={saved} dir="input" />}
          {tab === 'out' && <PortsTab w={shown} c={saved} dir="output" />}
          {tab === 'reglages' && <SettingsTab w={shown} c={draft} saved={saved} sim={sim} mk={mk} put={put} />}
        </SidePage>
      </div>
      {recap && n > 0 && <Recap lines={lines} busy={busy} onDrop={(k) => put({ [k]: saved[k] })} onSave={save} onClose={() => setRecap(false)} />}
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
