// Le diagnostic d'un receiver 2110 : ce qui arrive vraiment, patte par patte, relu chaque seconde,
// et ce qui cloche quand l'image a du mal à passer (rien sur une patte, format différent, pertes,
// paquets d'un autre émetteur, Core qui ne suit pas, horloge).
import { useRef } from 'react';
import { Activity, CircleAlert, CircleCheck, TriangleAlert } from 'lucide-react';
import { Modal, t, tn } from '@strata/ui';
import { friendly } from '../../errors';
import type { Capacity, Flow } from './store';

interface RxIo {
  state: string;
  format?: string | null;
  frames: number;
  packets: number;
  lost: number;
  unrecovered: number;
  legs: { packets: number; lost: number }[];
  rtpLateUs?: number | null;
  rtpLateMinUs?: number | null;
  rtpLateMaxUs?: number | null;
  mbps?: number | null;
  pps?: number | null;
  wrongSsrc?: number;
  wrongPt?: number;
  incomplete?: number;
  dropped?: number;
  skipped?: number;
  partial?: number[];
  wrongLen?: number;
  wrongInterlace?: number;
  overflow?: number;
  outOfFrame?: number;
  error?: string | null;
}

interface FlowsState {
  flows: { id: string; io?: RxIo | null }[];
  io?: { active: boolean; problem?: string | null };
}

interface ClockState {
  ptp: { running: boolean; locked: boolean; domain: number; offsetNs?: number | null };
}

/** Les compteurs, à un instant. */
interface Sample {
  at: number;
  io: Record<string, RxIo>;
}

type Tone = 'ok' | 'warn' | 'bad';

interface Finding {
  tone: Tone;
  text: string;
  hint?: string;
}

export interface DiagItem {
  flow: Flow;
  label: string;
}

const num = (x: number | undefined | null) => x ?? 0;

/** Le débit d'une vidéo YCbCr 4:2:2 10 bits (en-têtes compris, ≈ 4,5 %), d'après son nom (« 1080i50 »). */
export function videoMbps(format: string): number | null {
  const m = /^(\d+)([ip])([\d.]+)$/.exec(format.trim());
  if (!m) return null;
  const h = Number(m[1]);
  const w = ({ 480: 720, 486: 720, 576: 720, 720: 1280, 1080: 1920, 2160: 3840 } as Record<number, number>)[h];
  if (!w) return null;
  const fps = m[2] === 'i' ? Number(m[3]) / 2 : Number(m[3]);
  return (w * h * 2.5 * 8 * fps * 1.045) / 1e6;
}

/** `flows`, `clock`, `cap` : relus par la page (plus souvent tant que la fenêtre est ouverte). */
export function RxDiag({ name, items, redundant, house, flows, clock, cap, onClose }: { name: string; items: DiagItem[]; redundant: boolean; house: string; flows: FlowsState | null; clock: ClockState | null; cap: Capacity | null; onClose: () => void }) {
  // Le premier relevé (depuis l'ouverture de la fenêtre) et le précédent (la dernière seconde).
  const first = useRef<Sample | null>(null);
  const prev = useRef<Sample | null>(null);
  const last = useRef<Sample | null>(null);
  const now: Sample | null = flows ? { at: Date.now(), io: Object.fromEntries(flows.flows.filter((f) => f.io).map((f) => [f.id, f.io as RxIo])) } : null;
  if (now && (!last.current || JSON.stringify(last.current.io) !== JSON.stringify(now.io))) {
    if (!first.current) first.current = now;
    prev.current = last.current;
    last.current = now;
  }
  const cur = last.current;
  const base = first.current;
  const before = prev.current;
  const since = cur && base ? Math.round((cur.at - base.at) / 1000) : 0;
  // L'écart d'un compteur depuis l'ouverture, et son débit sur la dernière seconde.
  const delta = (id: string, pick: (x: RxIo) => number) => (cur?.io[id] && base?.io[id] ? Math.max(0, pick(cur.io[id]) - pick(base.io[id])) : 0);
  const rate = (id: string, pick: (x: RxIo) => number) => {
    if (!cur?.io[id] || !before?.io[id]) return null;
    const dt = (cur.at - before.at) / 1000;
    return dt > 0.2 ? Math.max(0, (pick(cur.io[id]) - pick(before.io[id])) / dt) : null;
  };
  const nLegs = redundant ? 2 : 1;
  const legName = (i: number) => (!redundant ? t('the network') : i === 0 ? t('the red network') : t('the blue network'));
  const findings: Finding[] = [];
  // Un flux de cette fenêtre a perdu des paquets depuis son ouverture.
  let lossy = false;
  if (flows?.io && !flows.io.active) findings.push({ tone: 'bad', text: t('2110 reception is not running on this server'), hint: flows.io.problem ?? undefined });
  if (clock && !clock.ptp.locked) findings.push({ tone: 'warn', text: t('PTP not locked (domain {d})', { d: String(clock.ptp.domain) }), hint: t('The pictures are placed at their arrival instead of their timestamp: possible jerks.') });
  const running = !flows?.io || flows.io.active;
  for (const { flow, label } of items) {
    const io = cur?.io[flow.id];
    if (!flow.enabled || !running) continue;
    if (!io) {
      findings.push({ tone: 'bad', text: t('{what}: not opened', { what: label }) });
      continue;
    }
    if (io.error) findings.push({ tone: 'bad', text: `${label} : ${friendly(io.error)}` });
    for (let i = 0; i < nLegs; i++) {
      const pps = rate(flow.id, (x) => num(x.legs[i]?.packets));
      if (pps === 0 || (pps == null && num(io.legs[i]?.packets) === 0))
        findings.push({ tone: i === 0 || !redundant ? 'bad' : 'warn', text: t('{what}: nothing arrives on {leg}', { what: label, leg: legName(i) }), hint: t('Check the multicast address and port, the IGMP of the switch (querier), the VLAN, the SSM source and that the sender sends.') });
    }
    const fmt = io.format || flow.format || house;
    const wrongLen = flow.essence === 'audio' ? 0 : delta(flow.id, (x) => num(x.wrongLen));
    const wrongScan = flow.essence === 'audio' ? 0 : delta(flow.id, (x) => num(x.wrongInterlace));
    const exp = videoMbps(fmt);
    const ratio = flow.essence === 'video' && exp && io.mbps ? io.mbps / (exp * nLegs) : null;
    const ratioText = ratio != null && Math.abs(ratio - 1) > 0.1 ? t('It arrives at {got} Mb/s where {f} in 4:2:2 10 bits makes {exp} Mb/s.', { got: (io.mbps ?? 0).toFixed(0), f: fmt, exp: (exp! * nLegs).toFixed(0) }) + ' ' : '';
    if (wrongScan > 0)
      findings.push({ tone: 'bad', text: t('{what}: {n} packets rejected, interlaced and progressive mixed up', { what: label, n: String(wrongScan) }), hint: t('The sender sends interlaced where {f} is set here (or the reverse): take its format from its SDP.', { f: fmt }) });
    if (wrongLen > 0)
      findings.push({ tone: 'bad', text: t('{what}: {n} packets of another size rejected', { what: label, n: String(wrongLen) }), hint: ratioText + t('The sender does not send {f} in YCbCr 4:2:2 10 bits (the only format received): check its picture size, rate, sampling and bit depth in its SDP.', { f: fmt }) });
    // Des paquets rejetés manquent aussi à la suite : pas des pertes du réseau.
    const rejected = wrongLen + wrongScan > 0;
    const foreign = delta(flow.id, (x) => num(x.wrongSsrc)) + delta(flow.id, (x) => num(x.wrongPt));
    if (foreign > 0) findings.push({ tone: 'warn', text: t('{what}: packets of another sender or payload type rejected ({n})', { what: label, n: String(foreign) }), hint: t('Two senders on the same multicast, or a payload type different from the SDP.') });
    const unrec = delta(flow.id, (x) => x.unrecovered);
    const lostLegs = Array.from({ length: nLegs }, (_, i) => delta(flow.id, (x) => num(x.legs[i]?.lost)));
    if (rejected) {
      // Les pertes et les images incomplètes viennent des paquets rejetés.
    } else if (unrec > 0) findings.push({ tone: 'bad', text: t('{what}: {n} packets lost for good', { what: label, n: String(unrec) }), hint: redundant ? t('Lost on both networks at the same time: switch overloaded or network card dropping.') : t('Losses on the network: switch, cabling, or network card dropping.') });
    else lostLegs.forEach((n, i) => n > 0 && findings.push({ tone: 'warn', text: t('{what}: {n} packets missing on {leg}, made up by the other', { what: label, n: String(n), leg: legName(i) }) }));
    const inc = delta(flow.id, (x) => num(x.incomplete));
    if (!rejected && (unrec > 0 || inc > 0 || lostLegs.some((n) => n > 0))) lossy = true;
    if (inc > 0 && !rejected) findings.push({ tone: 'bad', text: tn(inc, '{what}: {n} incomplete picture', '{what}: {n} incomplete pictures', { what: label }), hint: t('Pictures with missing packets are not used: the previous picture stays.') });
    const slow = delta(flow.id, (x) => num(x.dropped)) + delta(flow.id, (x) => num(x.overflow));
    if (slow > 0) findings.push({ tone: 'bad', text: t('{what}: the Core does not keep up ({n} dropped)', { what: label, n: String(slow) }), hint: t('Processor too loaded or not enough MTL cores for the flows received.') });
    const late = delta(flow.id, (x) => num(x.skipped));
    if (late > 0) findings.push({ tone: 'warn', text: tn(late, '{what}: {n} picture arrived too late, skipped', '{what}: {n} pictures arrived too late, skipped', { what: label }) });
    if (io.state === 'running' && io.rtpLateUs == null && clock?.ptp.locked)
      findings.push({ tone: 'warn', text: t('{what}: the sender is not on the same clock', { what: label }), hint: t('Its RTP timestamps do not follow our PTP: check its PTP domain and grandmaster.') });
  }
  // Le compteur de la carte compte tout ce qui arrive sur le port, pas seulement ces flux : quelques
  // paquets jetés par seconde alors qu'il ne manque rien à ces flux ne les concernent pas (du trafic
  // du réseau que personne ne lit). Dit quand ces flux perdent des paquets, ou au-delà de 10 par seconde.
  const drops = cap?.ports.filter((p) => (p.dropped ?? 0) >= 10 || (lossy && (p.dropped ?? 0) >= 0.5)) ?? [];
  for (const p of drops) findings.push({ tone: (p.dropped ?? 0) < 10 ? 'warn' : 'bad', text: tn(Math.round(p.dropped ?? 0), 'Port {iface}: {n} packet dropped/s by the card', 'Port {iface}: {n} packets dropped/s by the card', { iface: p.iface }), hint: t('The card receives more than it can hand over: MTL cores, queue size, or link saturated.') });
  const ok = cur != null && findings.every((f) => f.tone === 'ok');
  const expected = (f: Flow, io?: RxIo) => {
    if (f.essence !== 'video') return null;
    const name = io?.format || f.format || house;
    const fmt = cap?.formats.find((x) => x.name === name);
    return fmt ? fmt.mbps : videoMbps(name);
  };
  const fmt1 = (x: number | null | undefined, d = 0) => (x == null ? '—' : x.toLocaleString(undefined, { maximumFractionDigits: d }));
  return (
    <Modal wide title={t('Reception of {name}', { name })} icon={<Activity size={16} />} onClose={onClose}>
      <div className="core-diag">
        <p className="st-muted">{cur ? tn(since, 'Read every second · counted since this window opened ({n} s)', 'Read every second · counted since this window opened ({n} s)') : t('Reading…')}</p>
        <ul className="core-diag-list">
          {ok && (
            <li className="ok">
              <CircleCheck size={16} />
              <div>
                <strong>{t('Clean reception')}</strong>
                <span>{t('Everything arrives on each network, in the expected format, without loss.')}</span>
              </div>
            </li>
          )}
          {findings.map((f, i) => (
            <li key={i} className={f.tone}>
              {f.tone === 'bad' ? <CircleAlert size={16} /> : <TriangleAlert size={16} />}
              <div>
                <strong>{f.text}</strong>
                {f.hint && <span>{f.hint}</span>}
              </div>
            </li>
          ))}
        </ul>
        <div className="core-diag-scroll">
        <table className="st-table core-diag-table">
          <thead>
            <tr>
              <th>{t('Essence')}</th>
              <th>{t('State')}</th>
              <th>{t('Rate')}</th>
              {Array.from({ length: nLegs }, (_, i) => (
                <th key={i}>
                  {redundant && <span className={`core-flux-dot ${i ? 'b' : 'r'}`}>● </span>}
                  {t('Packets/s')}
                </th>
              ))}
              <th>{t('Missing')}</th>
              <th>{t('Pictures/s')}</th>
              <th>{t('Incomplete')}</th>
              <th>{t('Rejected')}</th>
              <th>{t('RTP latency')}</th>
            </tr>
          </thead>
          <tbody>
            {items.map(({ flow, label }) => {
              const io = cur?.io[flow.id];
              const exp = expected(flow, io);
              return (
                <tr key={flow.id}>
                  <td>
                    <strong>{label}</strong>
                  </td>
                  <td>{!flow.enabled ? t('Off') : io ? (io.state === 'running' ? t('received') : num(io.wrongLen) + num(io.wrongInterlace) > 0 && delta(flow.id, (x) => num(x.wrongLen) + num(x.wrongInterlace)) > 0 ? t('rejected') : io.state === 'idle' ? t('nothing received') : io.state) : '—'}</td>
                  <td className="st-mono">
                    {fmt1(io?.mbps, 1)} Mb/s{exp ? <span className="st-muted"> / {fmt1(exp * nLegs)}</span> : null}
                  </td>
                  {Array.from({ length: nLegs }, (_, i) => (
                    <td key={i} className="st-mono">
                      {fmt1(rate(flow.id, (x) => num(x.legs[i]?.packets)))}
                    </td>
                  ))}
                  <td className="st-mono">{Array.from({ length: nLegs }, (_, i) => delta(flow.id, (x) => num(x.legs[i]?.lost))).join(' / ')}{delta(flow.id, (x) => x.unrecovered) ? ` · ${delta(flow.id, (x) => x.unrecovered)} ${t('for good')}` : ''}</td>
                  <td className="st-mono">{flow.essence === 'audio' ? '—' : fmt1(rate(flow.id, (x) => x.frames), 1)}</td>
                  <td className="st-mono">{flow.essence === 'audio' ? '—' : delta(flow.id, (x) => num(x.incomplete))}</td>
                  <td className="st-mono">{delta(flow.id, (x) => num(x.wrongSsrc) + num(x.wrongPt) + num(x.wrongLen) + num(x.wrongInterlace))}</td>
                  <td className="st-mono">{io?.rtpLateUs == null ? '—' : `${fmt1(io.rtpLateUs)} µs (${fmt1(io.rtpLateMinUs)} … ${fmt1(io.rtpLateMaxUs)})`}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
        </div>
      </div>
    </Modal>
  );
}
