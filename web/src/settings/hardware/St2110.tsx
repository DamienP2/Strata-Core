// Flux › 2110 : les flux reçus (Receivers) et envoyés (Senders), chacun avec sa vidéo (2110-20),
// ses audios (2110-30) et ses données ANC (2110-40) ; les flux AES67 (Dante) annoncés en SAP.
// Matériel › Réseau média ST 2110 : les ports (SMPTE 2022-7) et NMOS.
//
// Dans les réglages, une essence est un `Flow` ; celles d'un même flux partagent son `group`.
import { useEffect, useRef, useState } from 'react';
import { Activity, Copy, Download, FileText, Pencil, Plus, Radio, Trash2, Waves, X } from 'lucide-react';
import { Badge, Dot, Dropdown, Empty, Field, FieldGrid, Modal, PageHead, Segmented, SubTabs, Switch, confirmDialog, t, tn, toast } from '@strata/ui';
import { api, ApiError } from '../../api';
import { friendly } from '../../errors';
import { usePoll } from '../../poll';
import { HwSaveBar, useHardware } from './common';
import { Preview } from './Inputs';
import { MediaPortsCard, NmosCard, PortsLoad, nicOptions } from './Hardware';
import { featureOn, loadFeatures, useFeatures } from '../Features';
import { editHw, loadHw, useHw, type Capacity, type Flow, type HwConfig, type NmosStatus } from './store';
import { useRememberedTab } from '../../remember';
import { FlowHead } from '../FlowHead';
import { FlowCard, FlowGrid, FlowLine, FlowState, Plugins } from '../FlowCard';
import { Tile } from '../Bento';
import { RxDiag } from './RxDiag';
import { DestUse, type Holder, type SourceChoice } from './Dest';
import { SourceSwitch, useSource } from '../SourceIdentity';

/** Un flux AES67 annoncé, comme source du Core (reçue par lui en permanence une fois active). */
function Aes67Switch({ k }: { k: string }) {
  const s = useSource(k);
  return s ? <SourceSwitch s={s} /> : null;
}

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
}

interface FlowsState {
  flows: { id: string; io?: FlowIo | null; sending?: boolean; appName?: string | null; heldBy?: Holder[] }[];
  io?: { active: boolean; problem?: string | null };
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
  for (const f of flows.filter((x) => x.direction === dir)) {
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

/** ST 2110 : `only` montre une partie seule (flux reçus, flux envoyés, ou Matériel : ports média, NMOS). */
export function St2110Page({ only }: { only?: 'input' | 'output' | 'settings' } = {}) {
  const hw = useHardware();
  const [tab0, setTab] = useRememberedTab<'input' | 'output' | 'settings'>('st2110', 'input', ['input', 'output', 'settings'] as const);
  const tab: Dir | 'settings' = only ?? tab0;
  const [editing, setEditing] = useState<{ dir: Dir; group: string | null; add?: Flow['essence'] } | null>(null);
  const [sdpOf, setSdpOf] = useState<Flow[] | null>(null);
  const [diagOf, setDiagOf] = useState<Flow[] | null>(null);
  const io = usePoll<FlowsState>('/api/hardware/flows');
  const nmos = usePoll<NmosStatus>('/api/hardware/nmos', 5000);
  // La fenêtre de diagnostic les lit d'ici : plus souvent tant qu'elle est ouverte.
  const clock = usePoll<ClockState>('/api/hardware/clock', diagOf ? 2000 : 5000);
  const cap = usePoll<Capacity>('/api/hardware/ports', tab === 'settings' || diagOf ? 1000 : 5000);
  const features = useFeatures((s) => s.list);
  useEffect(() => {
    void loadFeatures();
  }, []);
  // Une route NMOS (ou un autre admin) a écrit les réglages : relus tout de suite, sans recharger.
  const rev = io?.revision;
  const read = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (!rev) return;
    if (read.current === undefined) read.current = useHw.getState().snap?.revision;
    if (read.current !== undefined && rev !== read.current) void loadHw();
    read.current = rev;
  }, [rev]);
  const dante = featureOn(features, 'dante');
  if (!hw) return null;
  const [snap, draft] = hw;
  const redundant = draft.network.mediaMode !== 'separate';
  const ins = groupsOf(draft.flows, 'input');
  const outs = groupsOf(draft.flows, 'output');
  const ioOf = (id: string) => (io?.io?.active ? io.flows.find((x) => x.id === id)?.io ?? null : null);
  // Un flux sans format est en 1080i50.
  const house = '1080i50';
  const remove = async (group: string, name: string) => {
    if (!(await confirmDialog({ title: t('Delete the flow {name}?', { name }), message: t('Its video, audios and ANC are removed.'), confirm: t('Delete'), danger: true }))) return;
    editHw((x) => void (x.flows = x.flows.filter((f) => groupOf(f) !== group)));
  };
  return (
    <>
      {only === 'input' || only === 'output' ? (
        <FlowHead kind="st2110" tab={only === 'input' ? 'receivers' : 'senders'} counts={{ receivers: ins.length, senders: outs.length }}>
          <button type="button" className="st-btn primary" onClick={() => setEditing({ dir: only, group: null })}>
            <Plus size={14} /> {only === 'input' ? t('New receiver') : t('New sender')}
          </button>
        </FlowHead>
      ) : (
        <PageHead title={only === 'settings' ? t('ST 2110 media network') : 'ST 2110'} />
      )}
      <Header clock={clock} redundant={redundant} flows={draft.flows} ioOf={ioOf} />
      {io?.io?.problem && <p className="core-warn">{friendly(io.io.problem)}</p>}
      {!only && <SubTabs<'input' | 'output' | 'settings'>
        items={[
          { id: 'input', label: t('Inputs · receivers'), count: ins.length },
          { id: 'output', label: t('Outputs · senders'), count: outs.length },
          { id: 'settings', label: t('Settings') },
        ]}
        value={tab0}
        onChange={setTab}
      >
        {(tab === 'input' || tab === 'output') && (
          <button type="button" className="st-btn primary" onClick={() => setEditing({ dir: tab, group: null })}>
            <Plus size={14} /> {tab === 'input' ? t('New received flow') : t('New sent flow')}
          </button>
        )}
      </SubTabs>}
      {tab === 'settings' && (
        <>
          <MediaPortsCard draft={draft} />
          <PortsLoad cap={cap} />
          <NmosCard draft={draft} opts={nicOptions(snap.nics)} status={nmos} />
        </>
      )}
      {(tab === 'input' || tab === 'output') &&
        ((tab === 'input' ? ins : outs).length === 0 ? (
          <div className="core-empty">
            <Empty icon={Waves} text={tab === 'input' ? t('No receiver') : t('No sender')} />
          </div>
        ) : (
          <FlowGrid wide>
          {(tab === 'input' ? ins : outs).map((g) => (
            <GroupCard
              key={g.id}
              dir={tab}
              flows={g.flows}
              redundant={redundant}
              house={house}
              ioOf={ioOf}
              senderOf={(id) => io?.flows.find((x) => x.id === id)}
              sources={io?.sources ?? []}
              nmosOn={draft.nmos?.enabled ?? false}
              onEdit={(add) => setEditing({ dir: tab, group: g.id, add })}
              onDelete={() => void remove(g.id, g.flows[0].name)}
              onSdp={() => setSdpOf(g.flows)}
              onDiag={() => setDiagOf(g.flows)}
              onToggle={(on) => editHw((x) => void x.flows.forEach((f) => groupOf(f) === g.id && (f.enabled = on)))}
            />
          ))}
          </FlowGrid>
        ))}
      {dante && tab === 'input' && <DanteHeard draft={draft} />}
      {dante && tab === 'output' && <DanteAnnounce draft={draft} />}
      {editing && (
        <FlowEditor
          dir={editing.dir}
          draft={draft}
          group={editing.group}
          add={editing.add}
          redundant={redundant}
          house={house}
          onClose={() => setEditing(null)}
        />
      )}
      {sdpOf && <SdpModal flows={sdpOf} onClose={() => setSdpOf(null)} />}
      {diagOf && <RxDiag name={diagOf[0].name} items={diagOf.map((f) => ({ flow: f, label: essenceName(f, diagOf) }))} redundant={redundant} house={house} flows={io} clock={clock} cap={cap} onClose={() => setDiagOf(null)} />}
      <HwSaveBar />
    </>
  );
}

/** Sous le titre : seulement ce qui ne va pas (PTP pas verrouillé, 2022-7 sur un seul réseau). */
function Header({ clock, redundant, flows, ioOf }: { clock: ClockState | null; redundant: boolean; flows: Flow[]; ioOf: (id: string) => FlowIo | null }) {
  const ptp = clock?.ptp;
  // 2022-7 : chaque flux reçu en marche a-t-il ses deux pattes ?
  const running = flows.filter((f) => f.direction === 'input' && f.blue && ioOf(f.id)?.state === 'running');
  const missing = running.filter((f) => (ioOf(f.id)?.legs ?? []).some((l) => l.packets === 0));
  if (!(ptp && !ptp.locked) && !(redundant && missing.length > 0)) return null;
  return (
    <div className="core-2110-status">
      {ptp && !ptp.locked && <Badge tone={ptp.running ? 'warn' : 'bad'}>{ptp.running ? t('PTP not locked · domain {n}', { n: ptp.domain }) : t('PTP stopped')}</Badge>}
      {redundant && missing.length > 0 && <Badge tone="warn">{tn(missing.length, '2022-7: {n} flow on one network only', '2022-7: {n} flows on one network only')}</Badge>}
    </div>
  );
}

// ---------- Un flux ----------

function GroupCard({
  dir,
  flows,
  redundant,
  house,
  ioOf,
  senderOf,
  sources,
  nmosOn,
  onEdit,
  onDelete,
  onSdp,
  onDiag,
  onToggle,
}: {
  dir: Dir;
  flows: Flow[];
  redundant: boolean;
  house: string;
  ioOf: (id: string) => FlowIo | null;
  /** Un flux envoyé : l'appli qui écrit son flux MXL. */
  senderOf: (id: string) => { sending?: boolean; appName?: string | null; heldBy?: Holder[] } | undefined;
  /** Un flux envoyé : les flux du serveur qu'il peut envoyer à la place de celui d'une appli. */
  sources: SourceChoice[];
  nmosOn: boolean;
  onEdit: (add?: Flow['essence']) => void;
  onDelete: () => void;
  onSdp: () => void;
  onDiag: () => void;
  onToggle: (on: boolean) => void;
}) {
  const head = flows[0];
  const input = dir === 'input';
  const waiting = input && flows.every(unset);
  const on = flows.some((f) => f.enabled !== false && !(input && unset(f)));
  // Débranché par le contrôleur NMOS : gardé dans les sources, « Non connecté ».
  const unplugged = input && !on && !waiting && flows.some((f) => f.setBy === 'nmos' && !unset(f));
  const states = flows.map((f) => ioOf(f.id));
  const running = states.filter((s) => s?.state === 'running').length;
  const lostForGood = states.map((s, i) => rising(`${flows[i].id}/unrecovered`, s?.unrecovered ?? 0)).some(Boolean);
  const oneLeg = redundant && flows.some((f, i) => f.blue && states[i]?.state === 'running' && (states[i]?.legs ?? []).some((l) => l.packets === 0));
  const errors = states.filter((s) => s?.state === 'error');
  // Des paquets arrivent, leur format est en cours de lecture.
  const reading = input && flows.some((f, i) => detects(f) && states[i]?.state === 'opening' && (states[i]?.packets ?? 0) > 0);
  const state = waiting || unplugged ? (
    <FlowState tone="warn">{t('Not connected')}</FlowState>
  ) : !on ? null : errors.length ? (
    <FlowState tone="bad">{t('Error')}</FlowState>
  ) : reading ? (
    <FlowState tone="warn">{t('Reading the format…')}</FlowState>
  ) : running === 0 ? (
    <FlowState tone="warn">{input ? t('Nothing received') : t('Black and silence')}</FlowState>
  ) : lostForGood ? (
    <FlowState tone="bad">{t('Packets lost')}</FlowState>
  ) : oneLeg ? (
    <FlowState tone="warn">{t('One network missing · picture intact')}</FlowState>
  ) : (
    <FlowState tone="ok">{input ? (redundant ? t('Received · 2022-7 complete') : t('Received')) : t('Sent')}</FlowState>
  );
  const has = (e: Flow['essence']) => flows.some((f) => f.essence === e);
  const video = flows.find((f) => f.essence === 'video');
  const vio = video ? ioOf(video.id) : null;
  const audios = flows.filter((f) => f.essence === 'audio').length;
  const meta = [video ? (vio?.format || formatOf(video, house)) : t('no video'), audios ? tn(audios, '{n} audio', '{n} audios') : t('no audio'), has('data') ? 'ANC' : null].filter(Boolean).join(' · ');
  const sender = input ? undefined : senderOf(video?.id ?? head.id);
  // Envoyé : le flux d'une appli, ou un flux du serveur choisi ici (comme une sortie SDI).
  const feed = flows.find((f) => f.feed)?.feed ?? '';
  // Réservé par les Accès d'une appli : elle seule le lance et l'arrête.
  const held = sender?.heldBy ?? [];
  const [picking, setPicking] = useState(false);
  const setFeed = async (source: string) => {
    try {
      await api('PUT', `/api/hardware/flows/${encodeURIComponent(head.id)}/feed`, { source });
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <FlowCard
      out={!input}
      pic={
        video ? (
          <Preview src={`/api/hardware/flows/${encodeURIComponent(video.id)}/preview.jpg`} on={!waiting && on && (vio ? vio.state === 'running' : true)} empty={waiting || unplugged ? '' : on ? t('No picture') : t('Off')} />
        ) : (
          <div className="core-input-pic">
            <span>{t('No video')}</span>
          </div>
        )
      }
      state={state}
      name={head.name}
      aside={meta}
      dim={!on}
      toggle={<Switch checked={on} title={on ? (input ? t('Received') : t('Sent')) : t('Off')} onChange={onToggle} />}
      table={<EssenceTable flows={flows} states={states} input={input} redundant={redundant} house={house} />}
      actions={
        <>
          {waiting ? (
            <button type="button" className="st-btn" onClick={() => onEdit()}>
              {t('Connect…')}
            </button>
          ) : input ? (
            <button type="button" className="st-icon-btn ghost" title={t('Diagnostic')} aria-label={t('Diagnostic')} onClick={onDiag}>
              <Activity size={14} />
            </button>
          ) : (
            <button type="button" className="st-icon-btn ghost" title="SDP" aria-label="SDP" onClick={onSdp}>
              <FileText size={14} />
            </button>
          )}
          <button type="button" className="st-icon-btn ghost" title={t('Edit')} aria-label={t('Edit')} onClick={() => onEdit()}>
            <Pencil size={14} />
          </button>
          <button type="button" className="st-icon-btn ghost" title={t('Delete')} aria-label={t('Delete')} onClick={onDelete}>
            <Trash2 size={14} />
          </button>
        </>
      }
    >
      {input ? (
        waiting ? (
          <FlowLine label={t('Connection')} stack>
            {nmosOn ? t('by NMOS or here') : t('to connect')}
          </FlowLine>
        ) : (
          unplugged && (
            <FlowLine label={t('Connection')} stack>
              {t('cut by the NMOS controller')}
            </FlowLine>
          )
        )
      ) : (
        <>
          <DestUse
            mode={feed || picking ? 'source' : 'app'}
            held={held}
            onMode={(m) => {
              setPicking(m === 'source');
              if (m === 'app' && feed) void setFeed('');
            }}
            source={feed}
            sources={sources.filter((x) => !flows.some((f) => x.flow === `2110/${f.id}`))}
            onSource={(v) => {
              setPicking(false);
              void setFeed(v);
            }}
          />
          {!feed && !picking && !held.length && (
            <FlowLine label={t('Sends')} stack>
              {sender?.sending ? <Plugins list={[{ id: '', name: sender.appName || t('a plugin') }]} /> : t('Black and silence')}
            </FlowLine>
          )}
        </>
      )}
    </FlowCard>
  );
}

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

/** Les essences d'un flux : une ligne chacune, son adresse rouge et bleue (ou la seule) et leur état. */
function EssenceTable({ flows, states, input, redundant, house }: { flows: Flow[]; states: (FlowIo | null)[]; input: boolean; redundant: boolean; house: string }) {
  return (
    <table className="core-ess-t">
      <thead>
        <tr>
          <th style={{ width: 104 }}>{t('Essence')}</th>
          {redundant ? (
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
        {flows.map((f, i) => (
          <EssenceRow key={f.id} f={f} all={flows} io={states[i]} input={input} redundant={redundant} house={house} />
        ))}
      </tbody>
    </table>
  );
}

function EssenceRow({ f, all, io, input, redundant, house }: { f: Flow; all: Flow[]; io: FlowIo | null; input: boolean; redundant: boolean; house: string }) {
  const off = f.enabled === false || (input && unset(f));
  const legs: { color: 'r' | 'b'; addr?: string | null }[] = redundant ? [{ color: 'r', addr: f.red }, { color: 'b', addr: f.blue }] : [{ color: f.port === 2 ? 'b' : 'r', addr: f.red }];
  const legState = (i: number): { text: string; tone?: 'ok' | 'warn' | 'bad' } => {
    if (off) return { text: input && unset(f) ? t('not connected') : t('off') };
    if (!io) return { text: t('opening…') };
    if (io.state === 'error') return { text: t('error'), tone: 'bad' };
    if (!input) return io.state === 'running' ? { text: t('sent'), tone: 'ok' } : { text: f.essence === 'audio' ? t('silence sent') : f.essence === 'data' ? t('nothing to send') : t('black sent'), tone: 'warn' };
    const l = io.legs[i];
    if (!l || l.packets === 0) return { text: t('nothing received'), tone: io.state === 'running' ? 'warn' : 'bad' };
    const losing = rising(`${f.id}/lost/${i}`, l.lost ?? 0);
    return { text: losing ? t('received · packets lost') : t('received'), tone: losing ? 'warn' : 'ok' };
  };
  const what =
    f.essence === 'video'
      ? [f.codec === 'jpegxs' ? '2110-22' : '2110-20', io?.format || formatOf(f, house), f.codec === 'jpegxs' ? `${f.bpp || 4} bpp` : ''].filter(Boolean).join(' · ')
      : f.essence === 'audio'
        ? formatOf(f, house)
        : '2110-40';
  return (
    <tr className={off ? 'off' : undefined}>
      <td>
        <b>{essenceName(f, all)}</b>
        <small>{what}</small>
      </td>
      {legs.map((l, i) => {
        const [ip, port] = split(l.addr);
        const st = legState(i);
        const set = ip && !ip.startsWith('0.0.0.0');
        return (
          <td key={l.color}>
            <div className={set ? 'core-ess-leg' : 'core-ess-leg no'} title={`${l.color === 'r' ? t('Red network') : t('Blue network')} · ${st.text}`}>
              <Dot tone={set ? st.tone : undefined} />
              {set ? `${ip}:${port}` : '—'}
            </div>
          </td>
        );
      })}
    </tr>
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

function FlowEditor({ dir, draft, group, add, redundant, house, onClose }: { dir: Dir; draft: HwConfig; group: string | null; add?: Flow['essence']; redundant: boolean; house: string; onClose: () => void }) {
  const existing = group ? draft.flows.filter((f) => groupOf(f) === group).sort((a, b) => ORDER[a.essence] - ORDER[b.essence]) : [];
  const head = existing[0];
  const input = dir === 'input';
  const [name, setName] = useState(head?.name ?? '');
  // Allumé ou coupé sur la carte du flux, pas ici : un flux créé reste coupé.
  const enabled = head ? existing.some((f) => f.enabled !== false) || existing.every(unset) : false;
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
  const [list, setList] = useState<Ess[]>(() => {
    const l = head ? existing.map(essOf) : input ? [blankEss('video'), blankEss('audio')] : [blankEss('video'), blankEss('audio')];
    if (add) l.push(blankEss(add));
    return l;
  });
  const [sdp, setSdp] = useState<string | null>(null);
  const setEss = (i: number, p: Partial<Ess>) => setList(list.map((e, k) => (k === i ? { ...e, ...p } : e)));
  const addEss = (e: Flow['essence']) => setList([...list, blankEss(e)].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]));
  const others = draft.flows.filter((f) => !group || groupOf(f) !== group);
  const fillNext = () => {
    const taken = new Set<string>();
    for (const f of draft.flows) for (const a of [f.red, f.blue]) if (a) taken.add(split(a)[0]);
    const lastOut = [...others].reverse().find((f) => f.direction === dir && !unset(f));
    let red = lastOut ? split(lastOut.red)[0] : input ? '239.10.0.0' : '239.30.0.0';
    let blue = lastOut?.blue ? split(lastOut.blue)[0] : input ? '239.20.0.0' : '239.40.0.0';
    setList(
      list.map((e) => {
        red = nextFree(red, taken);
        taken.add(red);
        const b = redundant ? nextFree(blue, taken) : '';
        if (b) {
          taken.add(b);
          blue = b;
        }
        return { ...e, red: { ip: red, port: e.red.port || '5004' }, blue: { ip: b, port: e.blue.port || '5004' } };
      }),
    );
  };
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
      if (r.media.essence === 'video' && r.media.format) setFormat(r.media.format);
      if (r.media.essence === 'video') {
        setCodec(r.media.codec ?? '');
        if (r.media.bpp) setBpp(r.media.bpp);
      }
      // Remplace l'essence de même genre encore vide, sinon s'ajoute.
      const i = list.findIndex((x) => x.essence === r.media.essence && !x.red.ip);
      setList(i >= 0 ? list.map((x, k) => (k === i ? { ...e, id: x.id, base: x.base, label: x.label } : x)) : [...list, e].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]));
      setSdp(null);
      toast(t('SDP read'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const videos = list.filter((e) => e.essence === 'video').length;
  const okLeg = (l: Leg) => /^\d+\.\d+\.\d+\.\d+$/.test(l.ip) && Number(l.port) > 0 && Number(l.port) < 65536;
  const complete = (e: Ess) => okLeg(e.red) && (!redundant || okLeg(e.blue));
  // Reçu : sans aucune adresse, le flux attend une connexion (NMOS) ; avec, toutes complètes.
  const anyAddr = list.some((e) => e.red.ip || e.blue.ip);
  const valid = name.trim() && list.length > 0 && videos <= 1 && (input && !anyAddr ? true : list.every(complete));
  const save = () => {
    const gid = (() => {
      if (group) return group;
      const taken = new Set(draft.flows.map(groupOf).concat(draft.flows.map((f) => f.id)));
      let g = slug(name);
      for (let n = 2; taken.has(g); n++) g = `${slug(name)}-${n}`;
      return g;
    })();
    const ids = new Set(others.map((f) => f.id));
    const idFor = (e: Ess) => {
      if (e.id) return e.id;
      const stem = e.essence === 'video' ? gid : `${gid}-${e.essence === 'audio' ? 'audio' : 'anc'}`;
      let id = stem;
      for (let n = 2; ids.has(id); n++) id = `${stem}${n}`;
      ids.add(id);
      return id;
    };
    for (const e of list) if (e.id) ids.add(e.id);
    const addr = (l: Leg) => (l.ip ? `${l.ip}:${l.port || '5004'}` : null);
    const flows: Flow[] = list.map((e) => ({
      ...(e.base ?? {}),
      id: idFor(e),
      group: gid,
      name: name.trim(),
      label: e.label.trim(),
      direction: dir,
      essence: e.essence,
      red: addr(e.red) ?? '0.0.0.0:0',
      blue: redundant ? addr(e.blue) : null,
      port: redundant ? 1 : port,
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
    }));
    editHw((x) => {
      const at = x.flows.findIndex((f) => groupOf(f) === gid);
      const rest = x.flows.filter((f) => groupOf(f) !== gid);
      rest.splice(at < 0 ? rest.length : at, 0, ...flows);
      x.flows = rest;
    });
    onClose();
  };
  // Reçu : lu dans les paquets si on ne le règle pas (le JPEG XS ne s'y lit pas).
  const formats = [{ value: '', label: codec === 'jpegxs' ? t('Default format') : t('Automatic') }, ...FORMATS.map((x) => ({ value: x, label: x }))];
  return (
    <Modal
      wide
      title={head ? t('Edit {name}', { name: head.name }) : input ? t('New received flow') : t('New sent flow')}
      icon={<Waves size={16} />}
      onClose={onClose}
      onSubmit={save}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!valid}>
            {head ? t('OK') : t('Add the flow')}
          </button>
        </>
      }
    >
      <FieldGrid two>
        <Field label={t('Name')}>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder={input ? 'CAM 3 — Plateau' : 'PGM 2'} />
        </Field>
        {input ? (
          <Field label={t('Video format')} group>
            <Dropdown value={format} options={formats} onChange={setFormat} />
          </Field>
        ) : (
          <Field label={t('Video format')}>
            <input value={format ? t('{format} · follows what is sent', { format }) : t('Follows what is sent')} readOnly disabled />
          </Field>
        )}
      </FieldGrid>
      {videos > 0 && jpegxsOffered && (
        <FieldGrid two>
          <Field label={t('Video')} group>
            <Segmented<'' | 'jpegxs'>
              value={codec}
              onChange={setCodec}
              options={[
                { value: '', label: t('Uncompressed (2110-20)') },
                { value: 'jpegxs', label: 'JPEG XS (2110-22)' },
              ]}
            />
          </Field>
          {codec === 'jpegxs' && (
            <Field label={t('JPEG XS bit rate')} group>
              <Dropdown value={String(bpp)} options={BPPS.map((b) => ({ value: String(b), label: bppLabel(b, format || house) }))} onChange={(x) => setBpp(Number(x))} />
            </Field>
          )}
        </FieldGrid>
      )}
      {!redundant && (
        <FieldGrid two>
          <Field label={t('Media port')} group>
            <Segmented<'1' | '2'> value={String(port) as '1' | '2'} onChange={(v) => setPort(Number(v))} options={[{ value: '1', label: t('Port 1') }, { value: '2', label: t('Port 2') }]} />
          </Field>
        </FieldGrid>
      )}
      <div className="core-ess-tools">
        {input && (
          <button type="button" className="st-btn small" onClick={() => setSdp('')}>
            <FileText size={13} /> {t('Paste an SDP…')}
          </button>
        )}
        {!input && (
          <button type="button" className="st-btn small" onClick={fillNext}>
            {t('Next free addresses')}
          </button>
        )}
      </div>
      {sdp !== null && (
        <div className="core-sdp-paste">
          <textarea rows={8} className="st-mono" value={sdp} onChange={(e) => setSdp(e.target.value)} placeholder="v=0…" aria-label={t('SDP')} />
          <div className="core-ess-tools">
            <button type="button" className="st-btn small primary" disabled={!sdp.trim()} onClick={() => void readSdp(sdp)}>
              {t('Read the SDP')}
            </button>
            <button type="button" className="st-btn small" onClick={() => setSdp(null)}>
              {t('Cancel')}
            </button>
          </div>
        </div>
      )}
      <div className="core-ess">
        <div className={`core-ess-row head ${redundant ? '' : 'one'}`}>
          <span>{t('Essence')}</span>
          <span>{t('Settings')}</span>
          <span>{redundant ? t('Red · IP · port') : t('IP · port')}</span>
          {redundant && <span>{t('Blue (2022-7) · IP · port')}</span>}
          <span />
        </div>
        {list.map((e, i) => (
          <div key={i} className={`core-ess-row ${redundant ? '' : 'one'}`}>
            <span className="core-flux-kind">
              <b>{e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio')}</b>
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
            {redundant && (
              <span className="core-ess-ipp">
                <input className="st-mono" value={e.blue.ip} onChange={(x) => setEss(i, { blue: { ...e.blue, ip: x.target.value.trim() } })} placeholder={t('IP')} aria-label={t('IP')} />
                <input className="st-mono" value={e.blue.port} onChange={(x) => setEss(i, { blue: { ...e.blue, port: x.target.value.replace(/\D/g, '') } })} placeholder="5004" aria-label={t('Port')} />
              </span>
            )}
            <button type="button" className="st-icon-btn ghost" title={t('Remove')} onClick={() => setList(list.filter((_, k) => k !== i))}>
              <X size={14} />
            </button>
          </div>
        ))}
        <div className="core-ess-tools">
          {videos === 0 && (
            <button type="button" className="st-btn small" onClick={() => addEss('video')}>
              <Plus size={13} /> {t('Video')}
            </button>
          )}
          <button type="button" className="st-btn small" onClick={() => addEss('audio')}>
            <Plus size={13} /> {t('Audio')}
          </button>
          <button type="button" className="st-btn small" onClick={() => addEss('data')}>
            <Plus size={13} /> ANC
          </button>
        </div>
      </div>
      {!input && <Switch checked={nmosAddresses} onChange={setNmosAddresses} label={t('Let the NMOS controller choose the addresses (address plan of the orchestrator)')} />}
      <details className="core-adv">
        <summary>{t('Advanced')}</summary>
        <div className="core-adv-body">
          {!input && codec !== 'jpegxs' && list.some((e) => e.essence === 'video') && (
            <Field label={t('Video pacing (ST 2110-21)')} group>
              <Segmented<'N' | 'NL' | 'W'> value={(pacing || 'N') as 'N' | 'NL' | 'W'} onChange={(v) => setPacing(v)} options={[{ value: 'N', label: 'N' }, { value: 'NL', label: 'NL' }, { value: 'W', label: 'W' }]} />
            </Field>
          )}
          {list.map((e, i) => (
            <FieldGrid key={i} two={!input || !redundant}>
              <Field label={t('{what} · RTP payload type', { what: e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio') })}>
                <input className="st-mono" inputMode="numeric" value={e.payloadType || ''} placeholder={e.essence === 'video' ? '96' : e.essence === 'audio' ? '97' : '100'} onChange={(x) => setEss(i, { payloadType: Math.min(127, Number(x.target.value.replace(/\D/g, '')) || 0) })} />
              </Field>
              {input && (
                <Field label={t('Source only (SSM), red')}>
                  <input className="st-mono" value={e.source} placeholder={t('any source')} onChange={(x) => setEss(i, { source: x.target.value.trim() })} />
                </Field>
              )}
              {input && redundant && (
                <Field label={t('Source only (SSM), blue')}>
                  <input className="st-mono" value={e.sourceBlue} placeholder={t('any source')} onChange={(x) => setEss(i, { sourceBlue: x.target.value.trim() })} />
                </Field>
              )}
            </FieldGrid>
          ))}
        </div>
      </details>
    </Modal>
  );
}

// ---------- Dante (AES67, SAP) ----------

interface SapHeard {
  name: string;
  origin: string;
  group: string;
  port: number;
  source?: string | null;
  channels?: number | null;
  bits?: number | null;
  ptimeUs?: number | null;
  clock?: string | null;
  seenSecs: number;
}

function useSap() {
  return usePoll<{ heard: SapHeard[]; announced: string[]; listening: string[]; error?: string | null }>('/api/hardware/sap', 2000);
}

/** Senders : nos flux audio annoncés en SAP (vus de Dante Controller). */
function DanteAnnounce({ draft }: { draft: HwConfig }) {
  const sap = useSap();
  const announce = draft.sap?.announce ?? false;
  return (
    <Tile icon={<Radio size={15} />} title={t('AES67 announce (SAP)')} right={<Switch checked={announce} onChange={(v) => editHw((x) => void (x.sap = { ...(x.sap ?? {}), announce: v }))} />}>
      {sap?.error && <p className="core-warn">{friendly(sap.error)}</p>}
      {announce && sap && sap.announced.length ? (
        <div className="core-fchips">
          {sap.announced.map((x) => (
            <span key={x}>{x}</span>
          ))}
        </div>
      ) : (
        <span className="st-muted">{announce ? t('No audio flow sent') : t('Off')}</span>
      )}
    </Tile>
  );
}

/** Receivers : les flux AES67 (Dante, consoles) annoncés sur le réseau, à recevoir d'un clic. */
function DanteHeard({ draft }: { draft: HwConfig }) {
  const sap = useSap();
  const taken = (h: SapHeard) => draft.flows.some((f) => f.direction === 'input' && f.red === `${h.group}:${h.port}`);
  const receive = (h: SapHeard) => {
    editHw((x) => {
      const base = slug(h.name || `dante-${h.group}`);
      let id = base;
      for (let n = 2; x.flows.some((f) => f.id === id || groupOf(f) === id); n++) id = `${base}-${n}`;
      x.flows.push({
        id,
        group: id,
        name: h.name || `${h.origin} ${h.group}`,
        direction: 'input',
        essence: 'audio',
        red: `${h.group}:${h.port}`,
        blue: null,
        port: 1,
        channels: h.channels ?? 2,
        bits: h.bits ?? 24,
        ptimeUs: h.ptimeUs ?? 1000,
        source: h.source ?? null,
        enabled: true,
      } as Flow);
    });
    toast(t('Receiver added: save to receive it'));
  };
  return (
    <Tile icon={<Radio size={15} />} title={t('AES67 on the network')} right={sap?.heard.length ? <Badge>{sap.heard.length}</Badge> : undefined}>
      {sap?.error && <p className="core-warn">{friendly(sap.error)}</p>}
      {!sap ? null : sap.heard.length === 0 ? (
        <span className="st-muted">{t('Nothing announced')}</span>
      ) : (
        <div className="core-ftable-wrap">
        <table className="core-ftable">
          <thead>
            <tr>
              <th>{t('Source')}</th>
              <th>{t('Flow')}</th>
              <th>IP</th>
              <th>{t('Port')}</th>
              <th>{t('Format')}</th>
              <th>{t('Clock')}</th>
              <th className="r" />
            </tr>
          </thead>
          <tbody>
            {sap.heard.map((h) => (
              <tr key={`${h.origin}-${h.group}-${h.port}`}>
                <td style={{ width: 44 }}>{h.channels ? <Aes67Switch k={`aes67/${h.group}:${h.port}`} /> : null}</td>
                <td>
                  {h.name || '—'}
                  <small className="st-mono">{h.origin}</small>
                </td>
                <td className="st-mono">{h.group}</td>
                <td className="st-mono">{h.port}</td>
                <td>{h.channels ? t('{n} ch · L{b} · {p} ms', { n: h.channels, b: h.bits ?? 24, p: (h.ptimeUs ?? 1000) / 1000 }) : <span className="st-muted">{t('not audio')}</span>}</td>
                <td className="st-mono st-muted core-ftable-clock" title={h.clock ?? undefined}>
                  {h.clock?.replace('ptp=IEEE1588-2008:', 'PTP ') ?? '—'}
                </td>
                <td className="r">
                  {taken(h) ? (
                    <FlowState tone="ok">{t('Received')}</FlowState>
                  ) : h.channels ? (
                    <button type="button" className="st-btn small" onClick={() => receive(h)}>
                      {t('Receive')}
                    </button>
                  ) : null}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        </div>
      )}
    </Tile>
  );
}
