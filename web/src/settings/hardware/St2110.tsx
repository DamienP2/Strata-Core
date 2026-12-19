// Flux › 2110 : les flux reçus (Receivers) et envoyés (Senders), chacun avec sa vidéo (2110-20),
// ses audios (2110-30, compatibles AES67 : leur annonce SAP est automatique, sans rien à montrer)
// et ses données ANC (2110-40).
// Réglages : les rôles des ports (rouge, bleu, PTP), les ports média et leur charge, NMOS, le PTP.
//
// Dans les réglages, une essence est un `Flow` ; celles d'un même flux partagent son `group`.
// Les flux en bandeaux (FlowBand.tsx) ; un flux envoyé est une destination : « Alimentée par » un
// plugin (à qui il est réservé) ou une source (Dest.tsx).
import { useEffect, useRef, useState } from 'react';
import { Copy, Download, FileText, Pencil, Plus, Waves, X } from 'lucide-react';
import { Badge, ChangeTag, Dot, Dropdown, Field, FieldGrid, Modal, PageHead, Segmented, SubTabs, Switch, Vu, Was, t, tn, toast, type FieldChange, Table } from '@strata/ui';
import { Marked, differs } from '../../changes/Marks';
import { ApiError } from '../../api';
import { friendly } from '../../errors';
import { usePoll } from '../../poll';
import { useHardware } from './common';
import { Preview } from './Inputs';
import { RolesCard, St2110Settings } from './Hardware';
import { PtpTiles } from './Clock';
import { Bento } from '../Bento';
import { featureOn, loadFeatures, useFeatures } from '../Features';
import { changedIn, editHw, freshIn, switchHw, useHw, useSwitching, type Capacity, type Flow, type HwConfig, type Nic, type NmosStatus, type PortQueues } from './store';
import { useRememberedTab } from '../../remember';
import { FlowHead, NoFlow } from '../FlowHead';
import { useAsked } from '../flowAsk';
import { FlowLine, Plugins } from '../FlowCard';
import { RxDiag } from './RxDiag';
import { DestSwitch, DestUse, FeedBlock, useDestsPoll, type SourceChoice } from './Dest';
import { Band, BandModal, Lane, LaneAddr, withGone } from '../FlowBand';
import { SourceName, SourceWindow } from '../SourceWindow';
import { NewFlowModal, Row, Sep } from '../NewFlow';
import { DEFAULT_CONVENTION, address, firstNum, legsFor, manualLegs, partOf, portOf, type Convention, type Slot } from './multicast';

type Dir = 'input' | 'output';

interface LegIo {
  packets: number;
  lost: number;
}

interface FlowIo {
  state: 'running' | 'idle' | 'error' | string;
  format?: string | null;
  frames: number;
  packets: number;
  lost: number;
  unrecovered: number;
  legs: LegIo[];
  error?: string | null;
  /** Envoyé : images (blocs de son) dont la source était en retard, créneaux sautés, recalages. */
  sourceLate?: number;
  missedSlots?: number;
  resyncs?: number;
  /** Envoyé (vidéo) : les compteurs de MTL et le cadencement appliqué (ST 2110-21). */
  mtlTx?: MtlTx | null;
}

interface MtlTx {
  sent: number;
  dropped: number;
  epochDrop: number;
  epochOnward: number;
  badTimestamp: number;
  troffsetMismatch: number;
  troffsetUs: number;
  trsUs: number;
  vrx: number;
}

interface FlowsState {
  flows: { id: string; io?: FlowIo | null; sending?: boolean; appName?: string | null; usedBy?: string[] }[];
  io?: { active: boolean; problem?: string | null; capacity?: PortQueues[] };
  /** La révision des réglages : change quand NMOS (ou un autre) les écrit. */
  revision?: string;
  /** Ce qu'un flux envoyé peut envoyer au lieu du flux d'une appli : les flux du serveur. */
  sources?: SourceChoice[];
}

interface ClockState {
  ptp: { running: boolean; locked: boolean; domain: number; grandmaster?: string | null; offsetNs?: number | null; message?: string | null };
}

const FORMATS = ['1080i50', '1080i59.94', '1080p25', '1080p50', '1080p59.94', '720p50', '720p59.94', '2160p25', '2160p50', '2160p59.94'];
const ORDER: Record<Flow['essence'], number> = { video: 0, audio: 1, data: 2 };

/** Le flux d'une essence. */
const groupOf = (f: Flow) => f.group || f.id;

/** Les flux d'un sens, dans l'ordre des réglages ; leurs essences : vidéo, audios, ANC. */
function groupsOf(flows: Flow[], dir: Dir): { id: string; flows: Flow[] }[] {
  const out: { id: string; flows: Flow[] }[] = [];
  for (const f of flows.filter((x) => x.direction === dir && !x.unused)) {
    const g = groupOf(f);
    const hit = out.find((x) => x.id === g);
    if (hit) hit.flows.push(f);
    else out.push({ id: g, flows: [f] });
  }
  for (const g of out) g.flows.sort((a, b) => ORDER[a.essence] - ORDER[b.essence]);
  return out;
}

/** « 239.10.1.1:5004 » → [ip, port]. */
function split(addr?: string | null): [string, string] {
  if (!addr) return ['', ''];
  const i = addr.lastIndexOf(':');
  return i < 0 ? [addr, ''] : [addr.slice(0, i), addr.slice(i + 1)];
}

const unset = (f: Flow) => !f.red || f.red.startsWith('0.0.0.0');

function essenceName(f: Flow, all: Flow[]): string {
  if (f.essence === 'video') return t('Video');
  if (f.essence === 'data') return 'ANC';
  const audios = all.filter((x) => x.essence === 'audio');
  return audios.length > 1 ? t('Audio {n}', { n: audios.indexOf(f) + 1 }) : t('Audio');
}

/** Les débits JPEG XS proposés, en bits par pixel (4:2:2 10 bits non compressé : 20). */
const BPPS = [2, 3, 4, 6, 8, 10];

/** « 4 bpp · 5:1 · 415 Mb/s » pour ce format (« 1080p50 »). */
function bppLabel(bpp: number, format: string) {
  const m = /^(\d+)([ip])([\d.]+)$/.exec(format);
  const ratio = `${Math.round((20 / bpp) * 10) / 10}:1`;
  if (!m) return `${bpp} bpp · ${ratio}`;
  const h = Number(m[1]);
  const w = h === 2160 ? 3840 : h === 720 ? 1280 : h === 576 ? 720 : h === 486 ? 720 : 1920;
  const fps = Number(m[3]) / (m[2] === 'i' ? 2 : 1);
  return `${bpp} bpp · ${ratio} · ${Math.round((w * h * fps * bpp) / 1e6)} Mb/s`;
}

/** Reçu, vidéo non compressée, sans format réglé : le Core le lit dans les paquets. */
function detects(f: Flow): boolean {
  return f.direction === 'input' && f.essence === 'video' && f.codec !== 'jpegxs' && !f.format;
}

function formatOf(f: Flow, house: string): string {
  if (f.essence === 'audio') return t('{n} ch · L{b} · {p} ms', { n: f.channels ?? 2, b: f.bits ?? 24, p: (f.ptimeUs ?? 1000) / 1000 });
  return f.format || (detects(f) ? t('automatic format') : house);
}

// ---------- La page ----------

type Tone = 'ok' | 'warn' | 'bad';

/** Les crêtes du son des flux audio tenus par le Core (dBFS par canal, par flux). */
type Levels = Record<string, number[]>;

/** ST 2110 : `only` montre une partie seule (flux reçus, flux envoyés, ou les réglages : rôles des
 *  ports, ports média, NMOS, PTP). */
export function St2110Page({ only, bare }: { only?: 'input' | 'output' | 'settings'; bare?: boolean } = {}) {
  const hw = useHardware();
  const [tab0, setTab] = useRememberedTab<'input' | 'output' | 'settings'>('st2110', 'input', ['input', 'output', 'settings'] as const);
  const tab: Dir | 'settings' = only ?? tab0;
  useDestsPoll();
  const [editing, setEditing] = useState<{ dir: Dir; group: string | null; add?: Flow['essence'] } | null>(null);
  const [opened, setOpened] = useState<string | null>(null);
  const [adding, setAdding] = useState<Dir | null>(null);
  const [sdpOf, setSdpOf] = useState<Flow[] | null>(null);
  const [diagOf, setDiagOf] = useState<Flow[] | null>(null);
  // Entrées / Sorties : la fenêtre d'un flux, ou celle de création, demandée par la liste.
  const askDir: Dir = only === 'output' ? 'output' : 'input';
  useAsked('2110', askDir === 'input' ? 'in' : 'out', (a) => (a.add ? setAdding(askDir) : a.id && setOpened(a.id)));
  const io = usePoll<FlowsState>('/api/hardware/flows');
  const nmos = usePoll<NmosStatus>('/api/hardware/nmos', 5000);
  // La fenêtre de diagnostic les lit d'ici : plus souvent tant qu'elle est ouverte.
  const clock = usePoll<ClockState>('/api/hardware/clock', diagOf || tab === 'settings' ? 2000 : 5000);
  const cap = usePoll<Capacity>('/api/hardware/ports', tab === 'settings' || diagOf ? 1000 : 5000);
  // Le débit de chaque essence, d'une lecture à l'autre.
  const live = io?.io?.active ? io : null;
  const draftFlows = hw?.[1].flows ?? [];
  const shown = tab === 'input' || tab === 'output' ? groupsOf(draftFlows, tab) : [];
  // Les crêtes du son : pour les vignettes des flux sans image, et la fenêtre d'un flux.
  const wantLevels = !!live && (opened !== null || shown.some((g) => !g.flows.some((f) => f.essence === 'video') && g.flows.some((f) => f.essence === 'audio')));
  const lv = usePoll<{ levels: Levels }>(wantLevels ? '/api/hardware/flows/levels' : null, 200);
  if (!hw) return null;
  const [snap, draft] = hw;
  const redundant = draft.network.mediaMode !== 'separate';
  const ins = groupsOf(draft.flows, 'input');
  const outs = groupsOf(draft.flows, 'output');
  const ioOf = (id: string) => (io?.io?.active ? io.flows.find((x) => x.id === id)?.io ?? null : null);
  const rowOf = (id: string) => io?.flows.find((x) => x.id === id);
  const levels = lv?.levels ?? {};
  // Un flux sans format est en 1080i50.
  const house = '1080i50';
  // Supprimé en attente (le récapitulatif le confirme) ; Rétablir le remet comme sur le serveur.
  const remove = (group: string) => {
    setOpened(null);
    editHw((x) => void (x.flows = x.flows.filter((f) => groupOf(f) !== group)));
  };
  const restore = (group: string) =>
    editHw((x) => void x.flows.push(...snap.config.flows.filter((f) => groupOf(f) === group && !x.flows.some((y) => y.id === f.id))));
  // Recevoir / envoyer : aussitôt (un flux pas encore enregistré suit la barre).
  const toggle = (group: string, on: boolean) => {
    const set = (x: HwConfig) => void x.flows.forEach((f) => groupOf(f) === group && (f.enabled = on));
    if (hw?.[0].config.flows.some((f) => groupOf(f) === group)) void switchHw('flow', group, on, set);
    else editHw(set);
  };
  const statusOf = (g: { flows: Flow[] }, dir: Dir) =>
    groupState(
      g.flows,
      g.flows.map((f) => ioOf(f.id)),
      dir === 'input',
      redundant,
    );
  const list = tab === 'input' ? ins : outs;
  // Les flux supprimés en attente restent, barrés.
  const rows = tab === 'input' || tab === 'output' ? withGone(groupsOf(snap.config.flows, tab), list, (g) => g.id) : [];
  const visible = rows;
  const openGroup = opened ? (tab === 'input' ? ins : outs).find((g) => g.id === opened) : undefined;
  const newButton = (dir: Dir) => (
    <button type="button" className="st-btn primary" onClick={() => setAdding(dir)}>
      <Plus size={14} /> {t('New flow')}
    </button>
  );
  return (
    <>
      {bare ? null : only === 'input' || only === 'output' ? (
        <FlowHead kind="st2110" tab={only === 'input' ? 'receivers' : 'senders'} counts={{ receivers: ins.length, senders: outs.length }}>
          <Badges clock={clock} redundant={redundant} flows={draft.flows} ioOf={ioOf} />
          {newButton(only)}
        </FlowHead>
      ) : only === 'settings' ? (
        <FlowHead kind="st2110" tab="reglages" counts={{ receivers: ins.length, senders: outs.length }} />
      ) : (
        <PageHead title="ST 2110" />
      )}
      {!bare && io?.io?.problem && <p className="core-warn">{friendly(io.io.problem)}</p>}
      {!bare && (tab === 'input' || tab === 'output') && room(io?.io?.capacity ?? [], tab) && <p className="core-warn">{room(io?.io?.capacity ?? [], tab)}</p>}
      {!only && (
        <SubTabs<'input' | 'output' | 'settings'>
          items={[
            { id: 'input', label: t('Inputs · receivers'), count: ins.length },
            { id: 'output', label: t('Outputs · senders'), count: outs.length },
            { id: 'settings', label: t('Settings') },
          ]}
          value={tab0}
          onChange={setTab}
        >
          {(tab === 'input' || tab === 'output') && (
            <>
              <Badges clock={clock} redundant={redundant} flows={draft.flows} ioOf={ioOf} />
              {newButton(tab)}
            </>
          )}
        </SubTabs>
      )}
      {tab === 'settings' && (
        <>
          <div className="core-bento">
            <RolesCard nics={snap.nics} cfg={draft} keys={['media1', 'media2', 'ptp']} ptpLocked={!!clock?.ptp.locked} />
          </div>
          <St2110Settings snap={snap} draft={draft} cap={cap} nmos={nmos} />
          <Bento>
            <PtpTiles />
          </Bento>
        </>
      )}
      {!bare && (tab === 'input' || tab === 'output') &&
        (rows.length === 0 ? (
          <NoFlow icon={Waves} />
        ) : (
          <>
            {visible.length > 0 && (
              <div className="core-bands">
                {visible.map(({ x: g, gone }) => (
                  <FlowBand
                    key={g.id}
                    gone={gone}
                    dir={tab}
                    flows={g.flows}
                    conv={draft.convention}
                    redundant={redundant}
                    house={house}
                    status={statusOf(g, tab)}
                    ioOf={ioOf}
                    rowOf={rowOf}
                    sources={io?.sources ?? []}
                    levels={levels}
                    onOpen={() => setOpened(g.id)}
                    onToggle={(on) => toggle(g.id, on)}
                    onDelete={() => remove(g.id)}
                    onRestore={() => restore(g.id)}
                  />
                ))}
              </div>
            )}
          </>
        ))}
      {openGroup && tab === 'input' && (
        <ReceiverWindow
          key={openGroup.id}
          flows={openGroup.flows}
          draft={draft}
          nics={snap.nics}
          conv={draft.convention}
          redundant={redundant}
          house={house}
          status={statusOf(openGroup, tab)}
          ioOf={ioOf}
          levels={levels}
          clock={clock}
          nmosOn={draft.nmos?.enabled ?? false}
          onDelete={() => editHw((x) => void (x.flows = x.flows.filter((f) => groupOf(f) !== openGroup.id)))}
          onDiag={() => setDiagOf(openGroup.flows)}
          onClose={() => setOpened(null)}
        />
      )}
      {openGroup && tab === 'output' && !editing && !sdpOf && (
        <FlowModal
          flows={openGroup.flows}
          conv={draft.convention}
          redundant={redundant}
          house={house}
          status={statusOf(openGroup, tab)}
          ioOf={ioOf}
          sources={io?.sources ?? []}
          levels={levels}
          clock={clock}
          softPacing={snap.config.network.mediaIo === 'kernel' || snap.config.network.mediaIo === 'afXdp'}
          onClose={() => setOpened(null)}
          onToggle={(on) => toggle(openGroup.id, on)}
          onEdit={() => setEditing({ dir: tab, group: openGroup.id })}
          onDelete={() => remove(openGroup.id)}
          onSdp={() => setSdpOf(openGroup.flows)}
        />
      )}
      {editing && (
        <FlowEditor
          dir={editing.dir}
          draft={draft}
          nics={snap.nics}
          group={editing.group}
          add={editing.add}
          redundant={redundant}
          house={house}
          onClose={() => setEditing(null)}
        />
      )}
      {adding && <New2110 dir={adding} draft={draft} onClose={() => setAdding(null)} />}
      {sdpOf && <SdpModal flows={sdpOf} onClose={() => setSdpOf(null)} />}
      {diagOf && <RxDiag name={diagOf[0].name} items={diagOf.map((f) => ({ flow: f, label: essenceName(f, diagOf) }))} redundant={redundant} house={house} flows={io} clock={clock} cap={cap} onClose={() => setDiagOf(null)} />}
    </>
  );
}

/** Les files de la carte (une par patte de flux) : manquantes, ou toutes prises ; en réception
 *  (receivers) ou en émission (senders). */
function room(ports: PortQueues[], dir: Dir): string | null {
  const rx = dir === 'input';
  const i = ports.findIndex((q) => q.restart);
  if (i >= 0)
    return rx
      ? t('Media port {n}: not enough card queues for these receivers, restart Strata Core to open more.', { n: i + 1 })
      : t('Media port {n}: not enough card queues for these senders, restart Strata Core to open more.', { n: i + 1 });
  const k = ports.findIndex((q) => q.open && (rx ? q.receiversLeft : q.sendersLeft) === 0);
  if (k < 0) return null;
  const q = ports[k];
  const card = rx ? q.card?.rx : q.card?.tx;
  const open = (rx ? q.open?.rx : q.open?.tx) ?? 0;
  const used = rx ? q.needed.rx : q.needed.tx;
  if (card && card <= open)
    return rx
      ? t('Media port {n}: hardware limit, the card gives {open} receive queues ({k} full receivers).', { n: k + 1, open: card, k: Math.floor(card / 4) })
      : t('Media port {n}: hardware limit, the card gives {open} send queues ({k} full senders).', { n: k + 1, open: card, k: Math.floor(card / 4) });
  return rx
    ? t('Media port {n}: {used}/{open} card queues used, no room for another full receiver.', { n: k + 1, used, open })
    : t('Media port {n}: {used}/{open} send queues used, no room for another full sender.', { n: k + 1, used, open });
}

/** En tête : PTP (verrouillé ou non, son domaine) et 2022-7 (chaque flux reçu sur ses deux réseaux). */
function Badges({ clock, redundant, flows, ioOf }: { clock: ClockState | null; redundant: boolean; flows: Flow[]; ioOf: (id: string) => FlowIo | null }) {
  const ptp = clock?.ptp;
  const running = flows.filter((f) => f.direction === 'input' && f.blue && ioOf(f.id)?.state === 'running');
  const missing = running.filter((f) => (ioOf(f.id)?.legs ?? []).some((l) => l.packets === 0));
  return (
    <span className="core-2110-badges">
      {ptp && (
        <Badge title={ptp.locked ? t('PTP locked') : ptp.running ? t('PTP not locked · domain {n}', { n: ptp.domain }) : t('PTP stopped')}>
          <Dot tone={ptp.locked ? 'ok' : ptp.running ? 'warn' : 'bad'} /> PTP {ptp.domain}
        </Badge>
      )}
      {redundant && (
        <Badge title={missing.length ? tn(missing.length, '2022-7: {n} flow on one network only', '2022-7: {n} flows on one network only') : undefined}>
          <Dot tone={missing.length ? 'warn' : 'ok'} /> 2022-7
        </Badge>
      )}
    </span>
  );
}

// ---------- L'état d'un flux ----------

/** Les compteurs vus (par flux) : leur valeur et l'instant de leur dernière hausse. */
const seen = new Map<string, { v: number; at: number }>();

/** Un compteur qui a monté dans les 10 dernières secondes. Les compteurs comptent depuis le départ
 * du flux : une perte ancienne ne reste pas affichée, ni celles d'avant l'ouverture de la page. */
function rising(key: string, v: number, ms = 10000): boolean {
  const now = Date.now();
  const s = seen.get(key);
  if (!s || v < s.v) {
    seen.set(key, { v, at: 0 });
    return false;
  }
  if (v > s.v) {
    seen.set(key, { v, at: now });
    return true;
  }
  return now - s.at < ms;
}

interface GroupStatus {
  tone?: Tone;
  text: string;
  /** Reçu ou envoyé (allumé, branché). */
  on: boolean;
  /** Reçu sans adresse : en attente d'une connexion. */
  waiting: boolean;
  /** Débranché par le contrôleur NMOS. */
  unplugged: boolean;
}

function groupState(flows: Flow[], states: (FlowIo | null)[], input: boolean, redundant: boolean): GroupStatus {
  const waiting = input && flows.every(unset);
  const on = flows.some((f) => f.enabled !== false && !(input && unset(f)));
  // Débranché par le contrôleur NMOS : gardé dans les sources, « Non connecté ».
  const unplugged = input && !on && !waiting && flows.some((f) => f.setBy === 'nmos' && !unset(f));
  const base = { on, waiting, unplugged };
  if (waiting || unplugged || (input && !on)) return { ...base, tone: 'warn', text: t('Not connected') };
  if (!on) return { ...base, text: t('Off') };
  const running = states.filter((s) => s?.state === 'running').length;
  const lostForGood = states.map((s, i) => rising(`${flows[i].id}/unrecovered`, s?.unrecovered ?? 0)).some(Boolean);
  const oneLeg = redundant && flows.some((f, i) => f.blue && states[i]?.state === 'running' && (states[i]?.legs ?? []).some((l) => l.packets === 0));
  // Des paquets arrivent, leur format est en cours de lecture.
  const reading = input && flows.some((f, i) => detects(f) && states[i]?.state === 'opening' && (states[i]?.packets ?? 0) > 0);
  if (states.some((s) => s?.state === 'error')) return { ...base, tone: 'bad', text: t('Error') };
  if (reading) return { ...base, tone: 'warn', text: t('Reading the format…') };
  if (running === 0) return { ...base, tone: 'warn', text: input ? t('Nothing received') : t('Black and silence') };
  if (lostForGood) return { ...base, tone: 'bad', text: t('Packets lost') };
  if (oneLeg) return { ...base, tone: 'warn', text: t('One network missing') };
  return { ...base, tone: 'ok', text: input ? (redundant ? t('Received · 2022-7 complete') : t('Received')) : t('Sent') };
}

/** L'état d'une patte d'une essence : la couleur de sa pastille (rien : coupée). */
function legTone(f: Flow, io: FlowIo | null, input: boolean, i: number): Tone | undefined {
  if (f.enabled === false || (input && unset(f)) || !io) return undefined;
  if (io.state === 'error') return 'bad';
  if (!input) return io.state === 'running' ? 'ok' : 'warn';
  const l = io.legs[i];
  if (!l || l.packets === 0) return io.state === 'running' ? 'warn' : 'bad';
  return rising(`${f.id}/lost/${i}`, l.lost ?? 0) ? 'warn' : 'ok';
}

/** Les pattes d'une essence : rouge et bleue (2022-7), ou la seule, par son port. Un flux envoyé
 *  sur un seul réseau : `off` pour l'autre. */
function legsOf(f: Flow, two: boolean): { color: 'r' | 'b'; addr?: string | null; off?: boolean }[] {
  const onlyB = f.direction === 'output' && f.port === 2 && !f.blue;
  const onlyA = f.direction === 'output' && !f.blue && !onlyB;
  return two
    ? [
        { color: 'r', addr: onlyB ? null : f.red, off: onlyB },
        { color: 'b', addr: onlyB ? f.red : f.blue, off: onlyA },
      ]
    : [{ color: f.port === 2 ? 'b' : 'r', addr: f.red }];
}

/** La lettre du réseau, en couleur pour une adresse multicast 239.x. */
function NetLetter({ color, ip }: { color: 'r' | 'b'; ip: string }) {
  return <em className={ip.startsWith('239.') ? `core-net-${color}` : undefined}>{color === 'r' ? 'A' : 'B'}</em>;
}

/** Une adresse saisie à la main, hors de la convention : un crayon discret (`want` : celle de la
 *  convention). */
function Hand({ want }: { want?: string }) {
  if (!want) return null;
  return (
    <span className="core-hand" title={t('Entered by hand · convention {addr}', { addr: want })} aria-label={t('Entered by hand')}>
      <Pencil size={10} />
    </span>
  );
}

/** L'écart d'une patte (son adresse `addr`) : celle de la convention, si elle diffère. */
const wantOf = (f: Flow, addr: string | null | undefined, man: { red?: string; blue?: string }) => (!addr ? undefined : addr === f.red ? man.red : addr === f.blue ? man.blue : undefined);

/** « A1 », « A2 »… ; « Vidéo », « ANC ». */
function shortName(f: Flow, all: Flow[]): string {
  if (f.essence === 'video') return t('Video');
  if (f.essence === 'data') return 'ANC';
  return `A${all.filter((x) => x.essence === 'audio').indexOf(f) + 1}`;
}

/** Ce qu'est une essence : « 1080i50 · 2110-20 », « 2 ch », « 2110-40 ». */
function whatOf(f: Flow, io: FlowIo | null, house: string): string {
  if (f.essence === 'video') return [io?.format || formatOf(f, house), f.codec === 'jpegxs' ? `JPEG XS ${f.bpp || 4} bpp` : '2110-20'].join(' · ');
  if (f.essence === 'audio') return [t('{n} ch', { n: f.channels ?? 2 }), (f.ptimeUs ?? 1000) === 1000 ? '' : `${(f.ptimeUs ?? 1000) / 1000} ms`].filter(Boolean).join(' · ');
  return '2110-40';
}

// ---------- Un flux : son bandeau ----------

type IoRow = FlowsState['flows'][number];

/** Les applis qui lisent un flux reçu. */
function UsedBy({ flows, rowOf }: { flows: Flow[]; rowOf: (id: string) => IoRow | undefined }) {
  const ids = [...new Set(flows.flatMap((f) => rowOf(f.id)?.usedBy ?? []))];
  if (!ids.length) return null;
  return <Plugins list={ids.map((id) => ({ id }))} />;
}

/** La vignette d'un flux sans image : le vumètre de son premier son. */
function SoundThumb({ flow, levels, on, big }: { flow?: Flow; levels: Levels; on: boolean; big?: boolean }) {
  const n = Math.min(big ? 16 : 8, flow?.channels ?? 2);
  const got = flow ? levels[flow.id] : undefined;
  const ls = Array.from({ length: n }, (_, i) => (on && got ? (got[i] ?? -120) : -120));
  return (
    <div className={big ? 'core-band-sound big' : 'core-band-sound'}>
      <Vu levels={ls} size={big ? 'full' : 'compact'} names={big ? true : undefined} />
    </div>
  );
}

function FlowBand({
  dir,
  flows,
  conv,
  redundant,
  house,
  status,
  ioOf,
  rowOf,
  sources,
  levels,
  gone,
  onOpen,
  onToggle,
  onDelete,
  onRestore,
}: {
  dir: Dir;
  flows: Flow[];
  conv?: Convention;
  redundant: boolean;
  house: string;
  status: GroupStatus;
  ioOf: (id: string) => FlowIo | null;
  rowOf: (id: string) => IoRow | undefined;
  sources: SourceChoice[];
  levels: Levels;
  gone: boolean;
  onOpen: () => void;
  onToggle: (on: boolean) => void;
  onDelete: () => void;
  onRestore: () => void;
}) {
  const head = flows[0];
  const input = dir === 'input';
  const video = flows.find((f) => f.essence === 'video');
  const vio = video ? ioOf(video.id) : null;
  // Deux colonnes, rouge et bleue : en 2022-7, ou un flux envoyé sur les deux réseaux.
  const two = redundant || flows.some((f) => !!f.blue);
  const { on, waiting, unplugged } = status;
  const busy = useSwitching(`flow:${groupOf(flows[0])}`);
  const edits = useHw((x) => x.edits);
  const dirty = flows.some((f) => changedIn(edits, 'flows', f.id));
  const fresh = flows.every((f) => freshIn(edits, 'flows', f.id));
  // Reçu : l'émetteur branché (son SDP) et le format lu dans les paquets.
  const from = input ? [flows.find((f) => f.sender)?.sender, vio?.state === 'running' ? vio.format : null].filter(Boolean).join(' · ') : '';
  const dest = `2110:${groupOf(head)}`;
  const title = on ? t('Sent') : t('Off');
  return (
    <Band
      dirty={dirty}
      fresh={fresh}
      gone={gone}
      onDelete={onDelete}
      onRestore={onRestore}
      pic={
        video ? (
          <Preview src={`/api/hardware/flows/${encodeURIComponent(video.id)}/preview.jpg`} on={!waiting && on && (vio ? vio.state === 'running' : true)} empty={waiting || unplugged ? '' : on ? t('No picture') : t('Off')} />
        ) : (
          <SoundThumb flow={flows.find((f) => f.essence === 'audio')} levels={levels} on={on} />
        )
      }
      src={input ? `2110in/${groupOf(head)}` : undefined}
      name={input ? <SourceName k={`2110in/${groupOf(head)}`} name={head.name} /> : head.name}
      from={from}
      tone={status.tone}
      state={status.text}
      use={input ? <UsedBy flows={flows} rowOf={rowOf} /> : <DestUse id={dest} sources={sources} />}
      on={on}
      lanes={
        <>
          {flows.map((f) => {
            const io = ioOf(f.id);
            const man = manualLegs(conv, flows, f);
            return (
              <Lane key={f.id} title={shortName(f, flows)} what={whatOf(f, io, house)}>
                {legsOf(f, two).map((l, i) => {
                  const [ip, port] = split(l.addr);
                  const set = ip && !ip.startsWith('0.0.0.0');
                  if (l.off) return null;
                  return (
                    <LaneAddr key={l.color} title={l.color === 'r' ? t('Red network') : t('Blue network')} letter={<NetLetter color={l.color} ip={ip} />} tone={set ? legTone(f, io, input, i) : undefined}>
                      {set ? `${ip}:${port}` : '—'}
                      <Hand want={wantOf(f, l.addr, man)} />
                    </LaneAddr>
                  );
                })}
              </Lane>
            );
          })}
        </>
      }
      sw={input ? undefined : <DestSwitch id={dest} name={head.name} on={on} title={title} onChange={onToggle} disabled={waiting || busy} />}
      onOpen={onOpen}
    />
  );
}

// ---------- Un flux reçu : sa fenêtre (une source) ----------

/** L'aperçu d'un flux (son image et le vumètre du son choisi, ou le vumètre seul) et le choix du
 *  son montré. */
function useFlowMedia({ flows, ioOf, levels, on, waiting, unplugged, house }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null; levels: Levels; on: boolean; waiting: boolean; unplugged: boolean; house: string }) {
  const video = flows.find((f) => f.essence === 'video');
  const vio = video ? ioOf(video.id) : null;
  const audios = flows.filter((f) => f.essence === 'audio');
  const [pick, setPick] = useState(0);
  const audio = audios[Math.min(pick, audios.length - 1)];
  const audioLevels = (f: Flow) => {
    const got = levels[f.id];
    return Array.from({ length: Math.min(16, f.channels ?? 2) }, (_, i) => (on && got ? (got[i] ?? -120) : -120));
  };
  return {
    media: (
      <>
        {video ? (
          <Preview src={`/api/hardware/flows/${encodeURIComponent(video.id)}/preview.jpg`} on={!waiting && on && (vio ? vio.state === 'running' : true)} empty={waiting || unplugged ? '' : on ? t('No picture') : t('Off')}>
            <span className="core-fm-fmt">{vio?.format || formatOf(video, house)}</span>
          </Preview>
        ) : (
          <SoundThumb flow={audio} levels={levels} on={on} big />
        )}
        {video && audio && (
          <div className="core-fm-vu">
            <Vu levels={audioLevels(audio)} size="compact" />
          </div>
        )}
      </>
    ),
    below: audios.length > 1 && (
      <Segmented<string>
        value={String(Math.min(pick, audios.length - 1))}
        onChange={(v) => setPick(Number(v))}
        options={audios.map((f, i) => ({ value: String(i), label: shortName(f, flows), title: f.label || undefined }))}
      />
    ),
  };
}

/** Les adresses d'un flux et l'état de chacune (paquets perdus en réception). */
function LegsTable({ flows, ioOf, conv, two, input, house }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null; conv?: Convention; two: boolean; input: boolean; house: string }) {
  return (
    <Table className="core-fm-t">
      <thead>
        <tr>
          <th>{t('Essence')}</th>
          {two ? (
            <>
              <th>{t('Red')}</th>
              <th>{t('Blue')}</th>
            </>
          ) : (
            <th>{t('Address')}</th>
          )}
        </tr>
      </thead>
      <tbody>
        {flows.map((f) => {
          const io = ioOf(f.id);
          return (
            <tr key={f.id}>
              <td>
                <b>{shortName(f, flows)}</b>
                <small>{f.essence === 'audio' ? formatOf(f, house) : whatOf(f, io, house)}</small>
              </td>
              {legsOf(f, two).map((l, i) => {
                const [ip, port] = split(l.addr);
                const set = ip && !ip.startsWith('0.0.0.0');
                const leg = io?.legs[i];
                return (
                  <td key={l.color}>
                    <span className="core-fm-ip">
                      <Dot tone={set ? legTone(f, io, input, i) : undefined} />
                      {set ? `${ip}:${port}` : '—'}
                      <Hand want={wantOf(f, l.addr, manualLegs(conv, flows, f))} />
                    </span>
                    {input && set && leg && <small>{tn(leg.lost ?? 0, '{n} packet lost', '{n} packets lost')}</small>}
                  </td>
                );
              })}
            </tr>
          );
        })}
      </tbody>
    </Table>
  );
}

/** Les erreurs des essences (du serveur, traduites), une fois chacune. */
function FlowErrors({ flows, ioOf }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null }) {
  const errors = [...new Set(flows.map((f) => ioOf(f.id)?.error).filter((e): e is string => !!e).map((e) => friendly(e)))];
  return (
    <>
      {errors.map((e) => (
        <p key={e} className="core-warn core-fm-err">
          {e}
        </p>
      ))}
    </>
  );
}

/** La fenêtre d'un flux reçu : ce qu'on en voit à gauche, ses réglages à droite, directement. */
function ReceiverWindow({
  flows,
  draft,
  nics,
  conv,
  redundant,
  house,
  status,
  ioOf,
  levels,
  clock,
  nmosOn,
  onDelete,
  onDiag,
  onClose,
}: {
  flows: Flow[];
  draft: HwConfig;
  nics: Nic[];
  conv?: Convention;
  redundant: boolean;
  house: string;
  status: GroupStatus;
  ioOf: (id: string) => FlowIo | null;
  levels: Levels;
  clock: ClockState | null;
  nmosOn: boolean;
  onDelete: () => void;
  onDiag: () => void;
  onClose: () => void;
}) {
  const head = flows[0];
  const group = groupOf(head);
  const form = useFlowForm({ dir: 'input', draft, nics, group, redundant, house });
  const two = redundant || flows.some((f) => !!f.blue);
  const { on, waiting, unplugged } = status;
  const ptp = clock?.ptp;
  const { media, below } = useFlowMedia({ flows, ioOf, levels, on, waiting, unplugged, house });
  const sender = flows.find((f) => f.sender)?.sender;
  const connection = waiting ? (nmosOn ? t('by NMOS or here') : t('to connect')) : unplugged ? t('cut by the NMOS controller') : head.setBy === 'nmos' ? 'NMOS' : nmosOn ? t('NMOS or here') : t('Here');
  return (
    <SourceWindow
      k={`2110in/${group}`}
      name={head.name}
      tag="2110"
      tone={status.tone}
      state={status.text}
      media={media}
      info={
        <>
          {below}
          {sender && <FlowLine label={t('Sender')}>{sender}</FlowLine>}
          <FlowLine label={t('Connection')}>{connection}</FlowLine>
          <FlowLine label={t('Media port')}>{redundant ? t('Port 1 and 2 · 2022-7') : t('Port {n}', { n: head.port ?? 1 })}</FlowLine>
          <FlowLine label="PTP">{!ptp ? '—' : ptp.locked ? t('Locked · domain {n}', { n: ptp.domain }) : ptp.running ? t('Not locked · domain {n}', { n: ptp.domain }) : t('Stopped')}</FlowLine>
          <LegsTable flows={flows} ioOf={ioOf} conv={conv} two={two} input house={house} />
          <FlowErrors flows={flows} ioOf={ioOf} />
        </>
      }
      valid={!!form.valid}
      actions={
        !waiting && (
          <button type="button" className="st-btn ghost" onClick={onDiag}>
            {t('Diagnostic')}
          </button>
        )
      }
      onSave={() => form.save()}
      onDelete={onDelete}
      onCancel={() => {
        form.cancel();
        onClose();
      }}
      onClose={onClose}
    >
      {form.fields(false)}
    </SourceWindow>
  );
}

// ---------- Un flux envoyé : sa fenêtre ----------

function FlowModal({
  flows,
  conv,
  redundant,
  house,
  status,
  ioOf,
  sources,
  levels,
  clock,
  softPacing,
  onClose,
  onToggle,
  onEdit,
  onDelete,
  onSdp,
}: {
  flows: Flow[];
  conv?: Convention;
  redundant: boolean;
  house: string;
  status: GroupStatus;
  ioOf: (id: string) => FlowIo | null;
  sources: SourceChoice[];
  levels: Levels;
  clock: ClockState | null;
  /** Envoyé en Noyau ou AF_XDP : cadencé par le logiciel. */
  softPacing: boolean;
  onClose: () => void;
  onToggle: (on: boolean) => void;
  onEdit: () => void;
  onDelete: () => void;
  onSdp: () => void;
}) {
  const head = flows[0];
  const video = flows.find((f) => f.essence === 'video');
  // Deux colonnes, rouge et bleue : en 2022-7, ou un flux envoyé sur les deux réseaux.
  const two = redundant || flows.some((f) => !!f.blue);
  const { on, waiting, unplugged } = status;
  const busy = useSwitching(`flow:${groupOf(flows[0])}`);
  const ptp = clock?.ptp;
  const dest = `2110:${groupOf(head)}`;
  const title = on ? t('Sent') : t('Off');
  // Un son seul envoie aussi un son seul reçu ; une image, jamais.
  const choices = sources.filter((x) => (video ? x.kind !== 'audio' : true) && !flows.some((f) => x.flow === `2110/${f.id}`));
  const { media, below } = useFlowMedia({ flows, ioOf, levels, on, waiting, unplugged, house });
  return (
    <BandModal
      name={head.name}
      dest={dest}
      tone={status.tone}
      state={status.text}
      sw={<DestSwitch id={dest} name={head.name} on={on} title={title} onChange={onToggle} disabled={waiting || busy} />}
      onClose={onClose}
      onDelete={onDelete}
      actions={
        <>
          <button type="button" className="st-btn" onClick={onSdp}>
            SDP
          </button>
          <button type="button" className="st-btn primary" onClick={onEdit}>
            {t('Edit')}
          </button>
        </>
      }
      media={media}
      below={below}
    >
      <FeedBlock id={dest} sources={choices} />
      <FlowLine label={t('Media port')}>{head.blue ? t('Networks A and B · 2022-7') : t('Network {n}', { n: head.port === 2 ? 'B' : 'A' })}</FlowLine>
      {softPacing && (
        <FlowLine label={t('Pacing')}>
          <span className="st-muted">{t('Software, less precise · DPDK recommended')}</span>
        </FlowLine>
      )}
      <FlowLine label="PTP">{!ptp ? '—' : ptp.locked ? t('Locked · domain {n}', { n: ptp.domain }) : ptp.running ? t('Not locked · domain {n}', { n: ptp.domain }) : t('Stopped')}</FlowLine>
      <LegsTable flows={flows} ioOf={ioOf} conv={conv} two={two} input={false} house={house} />
      {on && <SendCounters flows={flows} ioOf={ioOf} />}
      <FlowErrors flows={flows} ioOf={ioOf} />
    </BandModal>
  );
}

/** Envoyé : les compteurs de chaque essence, et ceux de MTL pour la vidéo (cadencement ST 2110-21). */
function SendCounters({ flows, ioOf }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null }) {
  const rows = flows.map((f) => ({ f, io: ioOf(f.id) })).filter((x) => x.io);
  if (!rows.length) return null;
  const mtl = rows.find((x) => x.f.essence === 'video')?.io?.mtlTx;
  const n = (v?: number) => (v ?? 0).toLocaleString();
  const us = (v: number) => `${v.toLocaleString(undefined, { maximumFractionDigits: 1 })} µs`;
  return (
    <>
      <Table className="core-fm-t">
        <thead>
          <tr>
            <th>{t('Essence')}</th>
            <th>{t('Sent')}</th>
            <th title={t('Source late: previous picture repeated')}>{t('Late source')}</th>
            <th title={t('Slots missed by the Core')}>{t('Missed slots')}</th>
            <th title={t('Time jumped: resynchronised')}>{t('Resyncs')}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ f, io }) => (
            <tr key={f.id}>
              <td>
                <b>{shortName(f, flows)}</b>
              </td>
              <td className="st-num">{n(f.essence === 'video' && io?.mtlTx ? io.mtlTx.sent : io?.frames)}</td>
              <td className="st-num">{n(io?.sourceLate)}</td>
              <td className="st-num">{n(io?.missedSlots)}</td>
              <td className="st-num">{n(io?.resyncs)}</td>
            </tr>
          ))}
        </tbody>
      </Table>
      {mtl && (
        <Table className="core-fm-t tight">
          <thead>
            <tr>
              <th>TRoffset</th>
              <th>TRS</th>
              <th>VRX</th>
              <th>{t('Dropped')}</th>
              <th title={t('Picture handed to MTL too late')}>{t('Late (epoch)')}</th>
              <th title={t('Timestamp refused, departure off the TRoffset')}>{t('Bad time')}</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td className="st-num">{us(mtl.troffsetUs)}</td>
              <td className="st-num">{us(mtl.trsUs)}</td>
              <td className="st-num">{n(mtl.vrx)}</td>
              <td className="st-num">{n(mtl.dropped)}</td>
              <td className="st-num">{n(mtl.epochDrop + mtl.epochOnward)}</td>
              <td className="st-num">{n(mtl.badTimestamp + mtl.troffsetMismatch)}</td>
            </tr>
          </tbody>
        </Table>
      )}
    </>
  );
}

// ---------- Le SDP des flux envoyés ----------

function SdpModal({ flows, onClose }: { flows: Flow[]; onClose: () => void }) {
  const [texts, setTexts] = useState<Record<string, string | null>>({});
  useEffect(() => {
    let gone = false;
    for (const f of flows) {
      fetch(`/api/hardware/flows/${encodeURIComponent(f.id)}/sdp`, { credentials: 'same-origin' })
        .then((r) => (r.ok ? r.text() : null))
        .catch(() => null)
        .then((x) => !gone && setTexts((m) => ({ ...m, [f.id]: x })));
    }
    return () => {
      gone = true;
    };
  }, [flows]);
  return (
    <Modal wide title={t('SDP of {name}', { name: flows[0].name })} icon={<FileText size={16} />} onClose={onClose}>
      {flows.map((f) => {
        const text = texts[f.id];
        return (
          <div key={f.id} className="core-sdp">
            <div className="core-sdp-head">
              <b>{essenceName(f, flows)}</b>
              <span className="core-grow" />
              {text && (
                <>
                  <button
                    type="button"
                    className="st-btn small"
                    onClick={() => {
                      void navigator.clipboard?.writeText(text);
                      toast(t('Copied'));
                    }}
                  >
                    <Copy size={13} /> {t('Copy')}
                  </button>
                  <a className="st-btn small" href={`/api/hardware/flows/${encodeURIComponent(f.id)}/sdp`} download={`${f.id}.sdp`}>
                    <Download size={13} /> {t('Download')}
                  </a>
                </>
              )}
            </div>
            {text === undefined ? <p className="st-muted">…</p> : text === null ? <p className="st-muted">{t('Save the settings first: the SDP is that of the saved flow.')}</p> : <pre className="core-sdp-text">{text}</pre>}
          </div>
        );
      })}
    </Modal>
  );
}

// ---------- Créer ou modifier un flux ----------

interface Leg {
  ip: string;
  port: string;
}

interface Ess {
  id: string;
  essence: Flow['essence'];
  label: string;
  red: Leg;
  blue: Leg;
  channels: number;
  bits: number;
  ptimeUs: number;
  payloadType: number;
  source: string;
  sourceBlue: string;
  /** Ce que le Core avait (le reste des réglages, gardé tel quel). */
  base?: Flow;
  /** Le nom de l'émetteur, lu dans un SDP importé. */
  sender?: string;
  /** Envoyé : l'ANC envoyée ou coupée. */
  on: boolean;
}

const legOf = (addr?: string | null): Leg => {
  const [ip, port] = split(addr);
  return ip && !ip.startsWith('0.0.0.0') ? { ip, port } : { ip: '', port: '' };
};

function essOf(f: Flow): Ess {
  return {
    id: f.id,
    essence: f.essence,
    label: f.label ?? '',
    red: legOf(f.red),
    blue: legOf(f.blue),
    channels: f.channels ?? 2,
    bits: f.bits ?? 24,
    ptimeUs: f.ptimeUs ?? 1000,
    payloadType: f.payloadType ?? 0,
    source: f.source ?? '',
    sourceBlue: f.sourceBlue ?? '',
    base: f,
    on: !f.unused,
  };
}

const blankEss = (essence: Flow['essence']): Ess => ({
  id: '',
  essence,
  label: '',
  red: { ip: '', port: '5004' },
  blue: { ip: '', port: '5004' },
  channels: essence === 'audio' ? 2 : 0,
  bits: 24,
  ptimeUs: 1000,
  payloadType: 0,
  source: '',
  sourceBlue: '',
  on: true,
});

/** Un nom de flux en identifiant : « CAM 1 — Plateau » → « cam-1-plateau ». */
function slug(name: string): string {
  return (
    name
      .normalize('NFD')
      .replace(/[̀-ͯ]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 40) || 'flux'
  );
}

/** La prochaine adresse multicast libre après `ip` (dernier octet +1). */
function nextFree(ip: string, taken: Set<string>): string {
  const p = ip.split('.').map(Number);
  if (p.length !== 4 || p.some((x) => !(x >= 0 && x <= 255))) return ip;
  for (let k = 0; k < 4096; k++) {
    p[3] += 1;
    if (p[3] > 254) {
      p[3] = 1;
      p[2] = (p[2] + 1) % 256;
    }
    const s = p.join('.');
    if (!taken.has(s)) return s;
  }
  return ip;
}

interface FormArgs {
  dir: Dir;
  draft: HwConfig;
  nics: Nic[];
  group: string | null;
  add?: Flow['essence'];
  redundant: boolean;
  house: string;
}

/** Les réglages d'un flux, mis dans les réglages de la page à mesure qu'on les change : `fields`
 *  (avec ou sans son nom), `save` (la barre d'enregistrement : vrai si enregistré), `cancel` (le
 *  flux remis comme à l'ouverture). */
function useFlowForm({ dir, draft, nics, group, add, redundant, house }: FormArgs) {
  const existing = group ? draft.flows.filter((f) => groupOf(f) === group).sort((a, b) => ORDER[a.essence] - ORDER[b.essence]) : [];
  const head = existing[0];
  const input = dir === 'input';
  // Le même flux sur le serveur (enregistré) : les champs qui n'y sont plus pareils le montrent.
  const saved = useHw((x) => x.snap?.config.flows);
  const was = group && saved ? saved.filter((f) => groupOf(f) === group).sort((a, b) => ORDER[a.essence] - ORDER[b.essence]) : [];
  const wasHead = was[0];
  const wasVideo = was.find((f) => f.essence === 'video');
  const [name, setName] = useState(head?.name ?? '');
  // Un émetteur : allumé ou coupé sur sa carte, pas ici (créé, il reste coupé). Un récepteur reçoit
  // dès qu'il a des adresses (le serveur le tient : NMOS peut le débrancher).
  const enabled = input || (head ? existing.some((f) => f.enabled !== false) : false);
  // Envoyé : sur le réseau A, B, ou les deux (2022-7).
  const media2 = !!draft.network.media2;
  const [net, setNet] = useState<'a' | 'b' | 'ab'>(head ? (head.blue && media2 ? 'ab' : head.port === 2 && media2 ? 'b' : 'a') : redundant && media2 ? 'ab' : 'a');
  const twoNets = input ? redundant : net === 'ab';
  // L'interface et l'adresse d'un réseau.
  const srcOf = (n: 1 | 2) => {
    const r = draft.network;
    const iface = n === 1 ? r.media1 : r.media2;
    const ip = ((n === 1 ? r.media1Address : r.media2Address) ?? '').split('/')[0] || nics.find((x) => x.name === iface)?.ipv4[0]?.split('/')[0] || '';
    return [iface, ip].filter(Boolean).join(' · ');
  };
  // Nouveau récepteur : par un SDP (collé, fichier ou adresse) ou à la main.
  const [mode, setMode] = useState<'sdp' | 'manual'>(input && !head ? 'sdp' : 'manual');
  const [format, setFormat] = useState(existing.find((f) => f.essence === 'video')?.format ?? head?.format ?? '');
  const [port, setPort] = useState(head?.port ?? 1);
  const [pacing, setPacing] = useState<NonNullable<Flow['pacing']>>(existing.find((f) => f.essence === 'video')?.pacing ?? '');
  const [codec, setCodec] = useState<NonNullable<Flow['codec']>>(existing.find((f) => f.essence === 'video')?.codec ?? '');
  const [bpp, setBpp] = useState(existing.find((f) => f.essence === 'video')?.bpp || 4);
  // JPEG XS proposé si la fonction est active (ou déjà choisi pour ce flux).
  const features = useFeatures((x) => x.list);
  useEffect(() => {
    if (!features) void loadFeatures();
  }, [features]);
  const jpegxsOffered = featureOn(features, 'jpegxs') && !!features || codec === 'jpegxs';
  const [nmosAddresses, setNmosAddresses] = useState(head?.nmosAddresses ?? false);
  // Le flux de cette fenêtre une fois dans les réglages (créé : au premier essai d'enregistrement).
  const made = useRef<string | null>(group);
  const others = draft.flows.filter((f) => !made.current || groupOf(f) !== made.current);
  // Envoyé : les adresses de la convention (le n° du flux, l'ID du Core).
  const conv = draft.convention ?? DEFAULT_CONVENTION;
  const num = head?.num || firstNum(draft.flows);
  /** Envoyé : les pattes vides, ou qui suivaient la convention, la suivent quand les réseaux ou le
   *  codec changent ; une adresse saisie à la main reste. */
  const follow = (l: Ess[], from: { net: 'a' | 'b' | 'ab'; codec: string }, to: { net: 'a' | 'b' | 'ab'; codec: string }): Ess[] => {
    if (input) return l;
    const seen: Record<string, number> = {};
    return l.map((e) => {
      const k = (seen[e.essence] = (seen[e.essence] ?? 0) + 1);
      const slot: Slot | null = e.essence === 'video' ? (k === 1 ? 'video' : null) : e.essence === 'data' ? (k === 1 ? 'anc' : null) : k === 1 ? 'audio1' : k === 2 ? 'audio2' : null;
      if (!slot) return e;
      const was = legsFor(conv, slot, partOf(e.essence, from.codec), from.net, num);
      const will = legsFor(conv, slot, partOf(e.essence, to.codec), to.net, num);
      const leg = (cur: Leg, a: string | null, b: string | null): Leg => {
        const now = cur.ip ? `${cur.ip}:${cur.port || '5004'}` : '';
        if (!b || (now && now !== a)) return cur;
        const [ip, port] = split(b);
        return { ip, port };
      };
      return { ...e, red: leg(e.red, was.red, will.red), blue: leg(e.blue, was.blue, will.blue) };
    });
  };
  const [list, setList] = useState<Ess[]>(() => {
    // Envoyé : toujours une vidéo, deux sons et une ANC (coupée au départ), aux adresses de la
    // convention.
    const l = head ? existing.map(essOf) : input ? [blankEss('video'), blankEss('audio')] : [blankEss('video'), blankEss('audio'), blankEss('audio'), { ...blankEss('data'), on: false }];
    if (add) l.push(blankEss(add));
    return !head && !input ? follow(l, { net, codec }, { net, codec }) : l;
  });
  // Envoyé : un réseau ajouté (ou changé) prend ses adresses dans la convention.
  const changeNet = (n: 'a' | 'b' | 'ab') => {
    setNet(n);
    setList(follow(list, { net, codec }, { net: n, codec }));
  };
  const changeCodec = (c: '' | 'jpegxs') => {
    setCodec(c);
    setList(follow(list, { net, codec }, { net, codec: c }));
  };
  const [sdp, setSdp] = useState<string | null>(null);
  // Contenu : image et son, ou son seul (ni vidéo ni ANC).
  const [content, setContent] = useState<'av' | 'audio'>(input && head && !existing.some((f) => f.essence !== 'audio') ? 'audio' : 'av');
  const audioOnly = content === 'audio';
  const changeContent = (c: 'av' | 'audio') => {
    setContent(c);
    if (c === 'audio') {
      const kept = list.filter((e) => e.essence === 'audio');
      setList(kept.length ? kept : [blankEss('audio')]);
    } else if (!list.some((e) => e.essence === 'video')) {
      setList([blankEss('video'), ...list]);
    }
  };
  // Les repères des champs changés (rien pour un flux nouveau).
  const wasNet: 'a' | 'b' | 'ab' | undefined = wasHead && (wasHead.blue && media2 ? 'ab' : wasHead.port === 2 && media2 ? 'b' : 'a');
  const wasContent: 'av' | 'audio' | undefined = wasHead && (input && !was.some((f) => f.essence !== 'audio') ? 'audio' : 'av');
  const mark = <T,>(cur: T, old: T | undefined, put: (v: T) => void, fmt?: (v: T) => string) => (wasHead ? differs<T>(cur, old, put, fmt) : undefined);
  const nameWas = mark(name, wasHead?.name, setName);
  const contentWas = mark(content, wasContent, (c) => changeContent(c), (c) => (c === 'audio' ? t('Audio only') : t('Video and audio')));
  const netWas = mark(net, wasNet, (n) => changeNet(n), (n) => (n === 'ab' ? 'A + B' : n.toUpperCase()));
  const formatWas = mark(format, wasVideo?.format ?? wasHead?.format ?? '', setFormat, (f) => f || (codec === 'jpegxs' ? t('Default format') : t('Automatic')));
  const portWas = mark(port, wasHead?.port ?? 1, setPort, (n) => t('Port {n}', { n }));
  const codecWas = mark<string>(codec, wasVideo?.codec ?? '', (c) => changeCodec(c as '' | 'jpegxs'), (c) => (c === 'jpegxs' ? 'JPEG XS (2110-22)' : t('Uncompressed (2110-20)')));
  const bppWas = mark(bpp, wasVideo?.bpp || 4, setBpp, (b) => bppLabel(b, format || house));
  const nmosWas = mark(nmosAddresses, wasHead?.nmosAddresses ?? false, setNmosAddresses);
  const pacingWas = mark<string>(pacing, wasVideo?.pacing ?? '', (v) => setPacing(v as NonNullable<Flow['pacing']>), (v) => v || 'N');
  /** L'essence du serveur, la même (son id). */
  const wasEss = (e: Ess) => {
    const f = e.id ? was.find((x) => x.id === e.id) : undefined;
    return f && essOf(f);
  };
  const leg = (l: Leg) => (l.ip ? `${l.ip}:${l.port || '5004'}` : '—');
  /** Une essence changée : ce qui l'était, en une ligne, et ↺ qui la remet comme sur le serveur. */
  const essWas = (e: Ess, i: number): FieldChange | undefined => {
    const w = wasEss(e);
    if (!w) return undefined;
    const parts: string[] = [];
    if (leg(w.red) !== leg(e.red)) parts.push(leg(w.red));
    if (twoNets && leg(w.blue) !== leg(e.blue)) parts.push(leg(w.blue));
    if (w.channels !== e.channels && e.essence === 'audio') parts.push(t('{n} ch', { n: w.channels }));
    if ((w.bits !== e.bits || w.ptimeUs !== e.ptimeUs) && e.essence === 'audio') parts.push(`L${w.bits} · ${w.ptimeUs === 125 ? '125 µs' : '1 ms'}`);
    if (w.label !== e.label) parts.push(w.label || '—');
    if (w.on !== e.on) parts.push(w.on ? t('Sent') : t('Off'));
    if (!parts.length) return undefined;
    return { old: parts.join(' · '), revert: () => setEss(i, { red: w.red, blue: w.blue, channels: w.channels, bits: w.bits, ptimeUs: w.ptimeUs, label: w.label, on: w.on }) };
  };
  const essField = <K extends 'payloadType' | 'source' | 'sourceBlue'>(e: Ess, i: number, k: K) => {
    const w = wasEss(e);
    return w ? differs<Ess[K]>(e[k], w[k], (v) => setEss(i, { [k]: v } as Partial<Ess>)) : undefined;
  };
  const setEss = (i: number, p: Partial<Ess>) => setList(list.map((e, k) => (k === i ? { ...e, ...p } : e)));
  const addEss = (e: Flow['essence']) => setList([...list, blankEss(e)].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]));
  const readSdp = async (text: string) => {
    try {
      const res = await fetch('/api/hardware/sdp', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/sdp' }, body: text });
      if (!res.ok) throw new ApiError(res.status, await res.text());
      const r = (await res.json()) as { media: { essence: Flow['essence']; format?: string | null; codec?: 'jpegxs'; bpp?: number; channels?: number; bits?: number; ptimeUs?: number }; legs: { group: string; port: number; source?: string | null }[]; payloadType: number; sender?: string | null };
      const e: Ess = {
        sender: r.sender ?? '',
        ...blankEss(r.media.essence),
        red: { ip: r.legs[0]?.group ?? '', port: String(r.legs[0]?.port ?? 5004) },
        blue: { ip: r.legs[1]?.group ?? '', port: String(r.legs[1]?.port ?? 5004) },
        source: r.legs[0]?.source ?? '',
        sourceBlue: r.legs[1]?.source ?? '',
        payloadType: r.payloadType,
        channels: r.media.channels ?? 2,
        bits: r.media.bits ?? 24,
        ptimeUs: r.media.ptimeUs ?? 1000,
      };
      if (r.media.essence !== 'audio') setContent('av');
      if (r.media.essence === 'video' && r.media.format) setFormat(r.media.format);
      if (r.media.essence === 'video') {
        setCodec(r.media.codec ?? '');
        if (r.media.bpp) setBpp(r.media.bpp);
      }
      // Remplace l'essence de même genre encore vide, sinon s'ajoute.
      const i = list.findIndex((x) => x.essence === r.media.essence && !x.red.ip);
      setList(i >= 0 ? list.map((x, k) => (k === i ? { ...e, id: x.id, base: x.base, label: x.label } : x)) : [...list, e].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]));
      setSdp(null);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const videos = list.filter((e) => e.essence === 'video').length;
  const okLeg = (l: Leg) => /^\d+\.\d+\.\d+\.\d+$/.test(l.ip) && Number(l.port) > 0 && Number(l.port) < 65536;
  const complete = (e: Ess) => okLeg(e.red) && (!twoNets || okLeg(e.blue));
  // Reçu : sans aucune adresse, le flux attend une connexion (NMOS) ; avec, toutes complètes.
  const anyAddr = list.some((e) => e.red.ip || e.blue.ip);
  const valid = name.trim() && list.length > 0 && videos <= 1 && (!audioOnly || list.every((e) => e.essence === 'audio')) && (input && !anyAddr ? true : list.every((e) => complete(e) || (!input && !e.on)));
  /** Met ce flux dans les réglages de la page (le brouillon de la barre d'enregistrement). */
  const commit = () => {
    const gid = (() => {
      if (made.current) return made.current;
      const taken = new Set(draft.flows.map(groupOf).concat(draft.flows.map((f) => f.id)));
      let g = slug(name);
      for (let n = 2; taken.has(g); n++) g = `${slug(name)}-${n}`;
      return g;
    })();
    made.current = gid;
    const ids = new Set(others.map((f) => f.id));
    const idFor = (e: Ess) => {
      if (e.id) return e.id;
      // Son seul : son premier son porte le nom du flux.
      const stem = e.essence === 'video' || (audioOnly && e === list[0]) ? gid : `${gid}-${e.essence === 'audio' ? 'audio' : 'anc'}`;
      let id = stem;
      for (let n = 2; ids.has(id); n++) id = `${stem}${n}`;
      ids.add(id);
      return id;
    };
    for (const e of list) if (e.id) ids.add(e.id);
    const addr = (l: Leg) => (l.ip ? `${l.ip}:${l.port || '5004'}` : null);
    // Une ANC coupée sans adresse : la prochaine libre (elle en garde une pour plus tard).
    const taken = new Set<string>();
    for (const f of draft.flows) for (const a of [f.red, f.blue]) if (a) taken.add(split(a)[0]);
    const spare = (l: Leg, from: string): Leg => {
      if (okLeg(l)) return l;
      const ip = nextFree(from, taken);
      taken.add(ip);
      return { ip, port: '5004' };
    };
    const fixed = list.map((e) => (input || e.on ? e : { ...e, red: spare(e.red, '239.30.0.0'), blue: twoNets ? spare(e.blue, '239.40.0.0') : e.blue }));
    const flows: Flow[] = fixed.map((e) => ({
      ...(e.base ?? {}),
      id: idFor(e),
      group: gid,
      name: name.trim(),
      label: e.label.trim(),
      direction: dir,
      essence: e.essence,
      red: addr(e.red) ?? '0.0.0.0:0',
      blue: twoNets ? addr(e.blue) : null,
      port: input ? (redundant ? 1 : port) : net === 'b' ? 2 : 1,
      unused: !input && e.essence === 'data' && !e.on,
      format: e.essence === 'audio' ? '' : format,
      channels: e.channels || 2,
      bits: e.bits,
      ptimeUs: e.ptimeUs,
      payloadType: e.payloadType,
      enabled,
      source: input ? e.source.trim() || null : null,
      sourceBlue: input ? e.sourceBlue.trim() || null : null,
      pacing: !input && e.essence === 'video' && codec !== 'jpegxs' ? pacing : '',
      codec: e.essence === 'video' ? codec : '',
      bpp: e.essence === 'video' && codec === 'jpegxs' ? bpp : 0,
      nmosAddresses: !input && nmosAddresses,
      ...(input && e.sender !== undefined ? { sender: e.sender } : {}),
      ...(input ? {} : { num }),
    }));
    editHw((x) => {
      const at = x.flows.findIndex((f) => groupOf(f) === gid);
      const rest = x.flows.filter((f) => groupOf(f) !== gid);
      rest.splice(at < 0 ? rest.length : at, 0, ...flows);
      x.flows = rest;
    });
  };
  // Modifier : chaque changement va directement dans les réglages de la page (s'il est complet) ;
  // une seule façon d'enregistrer, la barre (ou le bouton de cette fenêtre, le même).
  const key = JSON.stringify([name, list.map((e) => ({ ...e, base: undefined })), net, format, port, pacing, codec, bpp, nmosAddresses, content]);
  const atOpen = useRef(key);
  const touched = useRef(false);
  useEffect(() => {
    if (!head || (!touched.current && key === atOpen.current)) return;
    touched.current = true;
    if (valid) commit();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  // Annuler : le flux remis comme à l'ouverture de la fenêtre (créé : retiré).
  const [before] = useState(() => structuredClone(existing));
  const cancel = () => {
    if (!group && made.current) {
      const gone = made.current;
      editHw((x) => void (x.flows = x.flows.filter((f) => groupOf(f) !== gone)));
    } else if (head && touched.current) {
      editHw((x) => {
        const at = x.flows.findIndex((f) => groupOf(f) === group);
        const rest = x.flows.filter((f) => groupOf(f) !== group);
        rest.splice(at < 0 ? rest.length : at, 0, ...structuredClone(before));
        x.flows = rest;
      });
    }
  };
  // OK : le flux reste changé dans les réglages en attente (enregistrés en haut).
  const save = () => {
    if (!valid) return false;
    if (!head) commit();
    return true;
  };
  // Reçu : lu dans les paquets si on ne le règle pas (le JPEG XS ne s'y lit pas).
  const formats = [{ value: '', label: codec === 'jpegxs' ? t('Default format') : t('Automatic') }, ...FORMATS.map((x) => ({ value: x, label: x }))];
  const fields = (withName: boolean) => (
    <>
      <FieldGrid two>
        {withName && (
          <Field label={t('Name')} changed={nameWas}>
            <input value={name} onChange={(e) => setName(e.target.value)} placeholder={input ? 'CAM 3 — Plateau' : 'PGM 2'} />
          </Field>
        )}
        {input && (
          <Field label={t('Content')} group changed={contentWas}>
            <Segmented<'av' | 'audio'>
              value={content}
              onChange={changeContent}
              options={[
                { value: 'av', label: t('Video and audio') },
                { value: 'audio', label: t('Audio only') },
              ]}
            />
          </Field>
        )}
        {!input && media2 && (
          <Field label={t('Networks')} group changed={netWas}>
            <Segmented<'a' | 'b' | 'ab'>
              value={net}
              onChange={changeNet}
              options={[
                { value: 'a', label: 'A', title: srcOf(1) },
                { value: 'b', label: 'B', title: srcOf(2) },
                { value: 'ab', label: 'A + B', title: '2022-7' },
              ]}
            />
          </Field>
        )}
        {!withName && !audioOnly && input && (
          <Field label={t('Video format')} group changed={formatWas}>
            <Dropdown value={format} options={formats} onChange={setFormat} />
          </Field>
        )}
        {!withName && input && !redundant && (
          <Field label={t('Media port')} group changed={portWas}>
            <Segmented<'1' | '2'> value={String(port) as '1' | '2'} onChange={(v) => setPort(Number(v))} options={[{ value: '1', label: t('Port 1') }, { value: '2', label: t('Port 2') }]} />
          </Field>
        )}
      </FieldGrid>
      {input && !head && (
        <Segmented<'sdp' | 'manual'>
          value={mode}
          onChange={setMode}
          options={[
            { value: 'sdp', label: 'SDP' },
            { value: 'manual', label: t('Manual') },
          ]}
        />
      )}
      {withName && !audioOnly && <FieldGrid two>
        {input ? (
          <Field label={t('Video format')} group changed={formatWas}>
            <Dropdown value={format} options={formats} onChange={setFormat} />
          </Field>
        ) : (
          <Field label={t('Video format')}>
            <input value={format ? t('{format} · follows what is sent', { format }) : t('Follows what is sent')} readOnly disabled />
          </Field>
        )}
      </FieldGrid>}
      {!audioOnly && videos > 0 && jpegxsOffered && (
        <FieldGrid two>
          <Field label={t('Video')} group changed={codecWas}>
            <Segmented<'' | 'jpegxs'>
              value={codec}
              onChange={changeCodec}
              options={[
                { value: '', label: t('Uncompressed (2110-20)') },
                { value: 'jpegxs', label: 'JPEG XS (2110-22)' },
              ]}
            />
          </Field>
          {codec === 'jpegxs' && (
            <Field label={t('JPEG XS bit rate')} group changed={bppWas}>
              <Dropdown value={String(bpp)} options={BPPS.map((b) => ({ value: String(b), label: bppLabel(b, format || house) }))} onChange={(x) => setBpp(Number(x))} />
            </Field>
          )}
        </FieldGrid>
      )}
      {withName && input && !redundant && (
        <FieldGrid two>
          <Field label={t('Media port')} group changed={portWas}>
            <Segmented<'1' | '2'> value={String(port) as '1' | '2'} onChange={(v) => setPort(Number(v))} options={[{ value: '1', label: t('Port 1') }, { value: '2', label: t('Port 2') }]} />
          </Field>
        </FieldGrid>
      )}
      {input && head && sdp === null && (
        <div className="core-ess-tools">
          <button type="button" className="st-btn small" onClick={() => setSdp('')}>
            <FileText size={13} /> {t('Paste an SDP…')}
          </button>
        </div>
      )}
      {(sdp !== null || mode === 'sdp') && (
        <div className="core-sdp-paste">
          <textarea rows={8} className="st-mono" value={sdp ?? ''} onChange={(e) => setSdp(e.target.value)} placeholder={t('v=0… or http://…')} aria-label={t('SDP')} />
          <div className="core-ess-tools">
            <button type="button" className="st-btn small primary" disabled={!sdp?.trim()} onClick={() => void readSdp(sdp ?? '')}>
              {t('Read the SDP')}
            </button>
            <label className="st-btn small">
              <FileText size={13} /> {t('File…')}
              <input
                type="file"
                accept=".sdp,application/sdp,text/plain"
                hidden
                onChange={(x) => {
                  const file = x.target.files?.[0];
                  x.target.value = '';
                  if (file) void file.text().then(readSdp);
                }}
              />
            </label>
            {mode !== 'sdp' && (
              <button type="button" className="st-btn small" onClick={() => setSdp(null)}>
                {t('Cancel')}
              </button>
            )}
          </div>
        </div>
      )}
      <div className="core-ess">
        <div className={`core-ess-row head ${twoNets ? '' : 'one'}`}>
          <span>{t('Essence')}</span>
          <span>{t('Settings')}</span>
          {input ? <span>{redundant ? t('Red · IP · port') : t('IP · port')}</span> : <span>{t('Network {n}', { n: net === 'b' ? 'B' : 'A' })} · {srcOf(net === 'b' ? 2 : 1) || '—'}</span>}
          {twoNets && (input ? <span>{t('Blue (2022-7) · IP · port')}</span> : <span>{t('Network {n}', { n: 'B' })} · {srcOf(2) || '—'}</span>)}
          <span />
        </div>
        {list.map((e, i) => {
          const ch = essWas(e, i);
          return (
          <div key={i} className={`core-ess-row ${twoNets ? '' : 'one'}${ch ? ' core-dirty' : ''}`}>
            <span className="core-flux-kind">
              <b>{e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio')}</b>
              {wasHead && !wasEss(e) && <ChangeTag kind="new" />}
              <span className="st-muted">{e.essence === 'video' ? (codec === 'jpegxs' ? '2110-22' : '2110-20') : e.essence === 'data' ? '2110-40' : '2110-30'}</span>
            </span>
            <span className="core-ess-set">
              {e.essence === 'audio' && (
                <span className="core-ess-audio">
                  <Dropdown value={String(e.channels)} options={['1', '2', '4', '6', '8', '16'].map((x) => ({ value: x, label: t('{n} ch', { n: x }) }))} onChange={(v) => setEss(i, { channels: Number(v) })} />
                  <Dropdown
                    value={`${e.bits}/${e.ptimeUs}`}
                    options={[
                      { value: '24/1000', label: 'L24 · 1 ms' },
                      { value: '24/125', label: 'L24 · 125 µs' },
                      { value: '16/1000', label: 'L16 · 1 ms' },
                    ]}
                    onChange={(v) => {
                      const [b, p] = v.split('/').map(Number);
                      setEss(i, { bits: b, ptimeUs: p });
                    }}
                  />
                </span>
              )}
              {e.essence !== 'video' && <input className="core-ess-label" value={e.label} onChange={(x) => setEss(i, { label: x.target.value })} placeholder={t('name (optional)')} aria-label={t('Name of this essence')} />}
            </span>
            <span className="core-ess-ipp">
              <input className="st-mono" value={e.red.ip} onChange={(x) => setEss(i, { red: { ...e.red, ip: x.target.value.trim() } })} placeholder={t('IP')} aria-label={t('IP')} />
              <input className="st-mono" value={e.red.port} onChange={(x) => setEss(i, { red: { ...e.red, port: x.target.value.replace(/\D/g, '') } })} placeholder="5004" aria-label={t('Port')} />
            </span>
            {twoNets && (
              <span className="core-ess-ipp">
                <input className="st-mono" value={e.blue.ip} onChange={(x) => setEss(i, { blue: { ...e.blue, ip: x.target.value.trim() } })} placeholder={t('IP')} aria-label={t('IP')} />
                <input className="st-mono" value={e.blue.port} onChange={(x) => setEss(i, { blue: { ...e.blue, port: x.target.value.replace(/\D/g, '') } })} placeholder="5004" aria-label={t('Port')} />
              </span>
            )}
            {input ? (
              <button type="button" className="st-icon-btn ghost" title={t('Remove')} onClick={() => setList(list.filter((_, k) => k !== i))}>
                <X size={14} />
              </button>
            ) : e.essence === 'data' ? (
              <Switch checked={e.on} title={e.on ? t('Sent') : t('Off')} onChange={(on) => setEss(i, { on })} />
            ) : (
              <span />
            )}
            {ch && (
              <span className="core-ess-was">
                <Was {...ch} />
              </span>
            )}
          </div>
          );
        })}
        {input && <div className="core-ess-tools">
          {videos === 0 && !audioOnly && (
            <button type="button" className="st-btn small" onClick={() => addEss('video')}>
              <Plus size={13} /> {t('Video')}
            </button>
          )}
          <button type="button" className="st-btn small" onClick={() => addEss('audio')}>
            <Plus size={13} /> {t('Audio')}
          </button>
          {!audioOnly && (
            <button type="button" className="st-btn small" onClick={() => addEss('data')}>
              <Plus size={13} /> ANC
            </button>
          )}
        </div>}
      </div>
      {!input && (
        <Marked changed={nmosWas}>
          <Switch checked={nmosAddresses} onChange={setNmosAddresses} label={t('Let the NMOS controller choose the addresses (address plan of the orchestrator)')} />
        </Marked>
      )}
      <details className="core-adv">
        <summary>{t('Advanced')}</summary>
        <div className="core-adv-body">
          {!input && codec !== 'jpegxs' && list.some((e) => e.essence === 'video') && (
            <Field label={t('Video pacing (ST 2110-21)')} group changed={pacingWas}>
              <Segmented<'N' | 'NL' | 'W'> value={(pacing || 'N') as 'N' | 'NL' | 'W'} onChange={(v) => setPacing(v)} options={[{ value: 'N', label: 'N' }, { value: 'NL', label: 'NL' }, { value: 'W', label: 'W' }]} />
            </Field>
          )}
          {list.map((e, i) => (
            <FieldGrid key={i} two={!input || !redundant}>
              <Field label={t('{what} · RTP payload type', { what: e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio') })} changed={essField(e, i, 'payloadType')}>
                <input className="st-mono" inputMode="numeric" value={e.payloadType || ''} placeholder={e.essence === 'video' ? '96' : e.essence === 'audio' ? '97' : '100'} onChange={(x) => setEss(i, { payloadType: Math.min(127, Number(x.target.value.replace(/\D/g, '')) || 0) })} />
              </Field>
              {input && (
                <Field label={t('Source only (SSM), red')} changed={essField(e, i, 'source')}>
                  <input className="st-mono" value={e.source} placeholder={t('any source')} onChange={(x) => setEss(i, { source: x.target.value.trim() })} />
                </Field>
              )}
              {input && redundant && (
                <Field label={t('Source only (SSM), blue')} changed={essField(e, i, 'sourceBlue')}>
                  <input className="st-mono" value={e.sourceBlue} placeholder={t('any source')} onChange={(x) => setEss(i, { sourceBlue: x.target.value.trim() })} />
                </Field>
              )}
            </FieldGrid>
          ))}
        </div>
      </details>
    </>
  );
  return { head, input, valid, save, cancel, fields };
}

/** La fenêtre qui règle un flux envoyé (son nom compris). */
function FlowEditor({ onClose, ...args }: FormArgs & { onClose: () => void }) {
  const f = useFlowForm(args);
  const { head, input } = f;
  return (
    <Modal
      wide
      title={head ? t('Edit {name}', { name: head.name }) : input ? t('New received flow') : t('New sent flow')}
      icon={<Waves size={16} />}
      onClose={onClose}
      onSubmit={() => f.save() && onClose()}
      footer={
        <>
          <button
            type="button"
            className="st-btn"
            onClick={() => {
              f.cancel();
              onClose();
            }}
          >
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!f.valid}>
            {head ? t('OK') : t('Add the flow')}
          </button>
        </>
      }
    >
      {f.fields(true)}
    </Modal>
  );
}

// ---------- Nouveau flux (sender, receiver) ----------

type Net = 'ab' | 'a' | 'b';
/** Une ligne du tableau des adresses : l'essence, son genre, son rang parmi ce genre. */
interface AddrRow {
  key: string;
  essence: Flow['essence'];
  f: number;
}
const SLOT: Record<string, Slot> = { v: 'video', a1: 'audio1', a2: 'audio2', d: 'anc' };
const rowsOf = (anc: boolean): AddrRow[] => [
  { key: 'v', essence: 'video', f: 1 },
  { key: 'a1', essence: 'audio', f: 1 },
  { key: 'a2', essence: 'audio', f: 2 },
  ...(anc ? [{ key: 'd', essence: 'data' as const, f: 1 }] : []),
];
const rowName = (r: AddrRow) => (r.essence === 'video' ? t('Video') : r.essence === 'data' ? 'ANC' : t('Audio {n}', { n: r.f }));
/** L'adresse d'une essence du flux `n` du Core d'après la convention (`k` : 1 réseau A, 2 B). */
const planned = (c: Convention, r: AddrRow, k: 1 | 2, n: number) => address(c, SLOT[r.key], partOf(r.essence), k === 1 ? 'a' : 'b', c.core, n) ?? '';
/** Ce qu'on attend d'un récepteur : « 239.21.x.x:20000 ». */
const hint = (c: Convention, r: AddrRow, k: 1 | 2) => `${c.prefix}.${(r.essence === 'video' ? c.e.video : r.essence === 'data' ? c.e.data : c.e.audio) * 10 + (k === 1 ? c.r.a : c.r.b)}.x.x:${portOf(c, partOf(r.essence))}`;
const okAddr = (a: string) => /^\d+\.\d+\.\d+\.\d+:\d{1,5}$/.test(a.trim()) && Number(a.trim().split(':')[1]) > 0 && Number(a.trim().split(':')[1]) < 65536;

/** Le tableau des adresses : une ligne par essence, une colonne par réseau. */
function AddrTable({ rows, net, value, onChange, placeholder }: { rows: AddrRow[]; net: Net; value: Record<string, string>; onChange: (k: string, v: string) => void; placeholder?: (r: AddrRow, n: 1 | 2) => string }) {
  const cols = ([1, 2] as const).filter((n) => (n === 1 ? net !== 'b' : net !== 'a'));
  return (
    <Table className="fx-addr">
      <thead>
        <tr>
          <th />
          {cols.map((n) => (
            <th key={n}>
              <em className={n === 1 ? 'core-net-r' : 'core-net-b'}>{n === 1 ? 'A' : 'B'}</em>
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.key}>
            <td>{rowName(r)}</td>
            {cols.map((n) => (
              <td key={n}>
                <input className="st-mono" value={value[`${r.key}${n}`] ?? ''} placeholder={placeholder?.(r, n)} aria-invalid={!!value[`${r.key}${n}`] && !okAddr(value[`${r.key}${n}`])} onChange={(e) => onChange(`${r.key}${n}`, e.target.value.trim())} />
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </Table>
  );
}

/** Un nouveau sender (une vidéo, deux sons et une ANC, aux adresses de la convention) ou receiver
 * (son nom seul : sans adresse, il ne reçoit rien et attend d'être branché, par NMOS ou dans sa
 * fenêtre). */
export function New2110({ dir, draft, onClose }: { dir: Dir; draft: HwConfig; onClose: () => void }) {
  const input = dir === 'input';
  const media2 = !!draft.network.media2;
  const [name, setName] = useState('');
  const [format, setFormat] = useState('1080p50');
  const [channels, setChannels] = useState(8);
  const [net, setNet] = useState<Net>(media2 ? 'ab' : 'a');
  const conv = draft.convention ?? DEFAULT_CONVENTION;
  const [n] = useState(() => firstNum(draft.flows));
  // Les adresses d'un sender, par essence et réseau (`v1`, `a22`…) : celles de la convention.
  const [addr, setAddr] = useState<Record<string, string>>(() => {
    const m: Record<string, string> = {};
    for (const r of rowsOf(true)) for (const k of [1, 2] as const) m[`${r.key}${k}`] = planned(conv, r, k, n);
    return m;
  });
  const rows = rowsOf(true);
  const cols = ([1, 2] as const).filter((k) => (k === 1 ? net !== 'b' : net !== 'a'));
  const used = rows.flatMap((r) => cols.map((k) => addr[`${r.key}${k}`] ?? ''));
  const valid = !!name.trim() && (input || (used.every(okAddr) && rows.every((r) => cols.every((k) => !!addr[`${r.key}${k}`]))));
  const create = () => {
    const taken = new Set(draft.flows.map(groupOf).concat(draft.flows.map((f) => f.id)));
    let gid = slug(name);
    for (let k = 2; taken.has(gid); k++) gid = `${slug(name)}-${k}`;
    const ids = new Set(taken);
    const idFor = (stem: string) => {
      let id = stem;
      for (let k = 2; ids.has(id); k++) id = `${stem}${k}`;
      ids.add(id);
      return id;
    };
    const stemOf = (e: Flow['essence'], first: boolean) => (e === 'video' || first ? gid : `${gid}-${e === 'audio' ? 'audio' : 'anc'}`);
    const base = { group: gid, name: name.trim(), direction: dir, payloadType: 0, bits: 24, ptimeUs: 1000, label: '', pacing: '' as const, codec: '' as const, bpp: 0, nmosAddresses: false };
    // Reçu : une vidéo, deux sons et une ANC sans adresse ; chacun reçoit dès qu'il est branché.
    const legA = (r: AddrRow) => (input ? '0.0.0.0:0' : addr[`${r.key}${net === 'b' ? 2 : 1}`] || '0.0.0.0:0');
    const flows: Flow[] = rows.map((r, i) => ({
      ...base,
      id: idFor(stemOf(r.essence, i === 0)),
      essence: r.essence,
      red: legA(r),
      blue: !input && net === 'ab' ? addr[`${r.key}2`] || null : null,
      port: net === 'b' && !input ? 2 : 1,
      format: input || r.essence === 'audio' ? '' : format,
      channels: input ? 2 : r.essence === 'audio' ? channels : 2,
      ...(input ? {} : { num: n }),
      enabled: false,
      source: null,
      sourceBlue: null,
    }));
    editHw((x) => void (x.flows = [...x.flows, ...flows]));
    onClose();
  };
  return (
    <NewFlowModal title={t('New 2110 flow')} sub={input ? 'Receiver' : 'Sender'} icon={<Waves size={16} />} valid={valid} onClose={onClose} onCreate={create}>
      <Row label={t('Name')}>
        <input value={name} placeholder={t('Name of the flow')} onChange={(e) => setName(e.target.value)} autoFocus />
      </Row>
      {!input && (
        <>
          <Row label={t('Format')}>
            <Dropdown value={format} options={FORMATS.map((x) => ({ value: x, label: x }))} onChange={setFormat} />
          </Row>
          <Row label={t('Audio')}>
            <Dropdown value={String(channels)} options={[2, 4, 8, 16].map((c) => ({ value: String(c), label: t('2 × {n} channels', { n: c }) }))} onChange={(v) => setChannels(Number(v))} />
          </Row>
          {media2 && (
            <Row label={t('Networks')}>
              <Segmented<Net> value={net} onChange={setNet} options={[{ value: 'ab', label: 'A + B' }, { value: 'a', label: 'A' }, { value: 'b', label: 'B' }]} />
            </Row>
          )}
          <Sep />
          <div className="fx-full">
            <AddrTable rows={rows} net={net} value={addr} onChange={(k, v) => setAddr({ ...addr, [k]: v })} placeholder={(r, k) => hint(conv, r, k)} />
          </div>
        </>
      )}
    </NewFlowModal>
  );
}
