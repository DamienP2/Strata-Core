// Flux › 2110 : la fenêtre d'un flux reçu (une source), celle d'un flux envoyé (une destination), et son SDP.
import { useEffect, useState } from 'react';
import { Copy, Download, FileText, Pencil, Stethoscope } from 'lucide-react';
import { Dot, locale, Modal, t, Table, tc, Vu } from '@strata/ui';
import { copyText } from '../../../copy';
import { friendly } from '../../../errors';
import { usePoll } from '../../../poll';
import { Preview } from '../Inputs';
import { useSwitching, type Flow, type HwConfig, type Nic } from '../store';
import { FlowLine } from '../../FlowCard';
import { DestSwitch, FeedBlock } from '../Dest';
import { BandModal } from '../../FlowBand';
import { SourceWindow } from '../../SourceWindow';
import { manualLegs, type Convention } from '../multicast';
import { essenceName, formatOf, groupOf, legsOf, legTone, shortName, split, wantOf, whatOf, type ClockState, type FlowIo, type GroupStatus } from './model';
import { useFlowForm } from './form';

/** Les crêtes du son des flux audio tenus par le Core (dBFS par canal, par flux). */
type Levels = Record<string, number[]>;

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

/** Le vumètre d'un son : lui seul est redessiné à chaque lecture des crêtes. */
function FlowVu({ flow, live, on, size, names }: { flow?: Flow; live: boolean; on: boolean; size: 'full' | 'compact'; names?: boolean }) {
  const r = usePoll<{ levels: Levels }>(live && flow ? '/api/hardware/flows/levels' : null, 200);
  const got = flow ? r?.levels[flow.id] : undefined;
  return <Vu levels={Array.from({ length: Math.min(16, flow?.channels ?? 2) }, (_, i) => (on && got ? (got[i] ?? -120) : -120))} size={size} names={names} />;
}

/** L'aperçu d'un flux sans image : le vumètre de son premier son. */
function SoundThumb({ flow, live, on }: { flow?: Flow; live: boolean; on: boolean }) {
  return (
    <div className="core-band-sound big">
      <FlowVu flow={flow} live={live} on={on} size="full" names />
    </div>
  );
}

/** L'aperçu d'un flux : son image et un vumètre par son, ou le vumètre seul. */
function useFlowMedia({ flows, ioOf, live, on, waiting, unplugged, house }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null; live: boolean; on: boolean; waiting: boolean; unplugged: boolean; house: string }) {
  const video = flows.find((f) => f.essence === 'video');
  const vio = video ? ioOf(video.id) : null;
  const audios = flows.filter((f) => f.essence === 'audio');
  return (
      <>
        {video ? (
          <Preview src={`/api/hardware/flows/${encodeURIComponent(video.id)}/preview.jpg`} on={!waiting && on && (vio ? vio.state === 'running' : true)} empty={waiting || unplugged ? '' : on ? t('No picture') : t('Cut')}>
            <span className="core-fm-fmt">{vio?.format || formatOf(video, house)}</span>
          </Preview>
        ) : (
          <SoundThumb flow={audios[0]} live={live} on={on} />
        )}
        {audios.length > (video ? 0 : 1) && (
          <div className="core-fm-vus">
            {audios.slice(video ? 0 : 1).map((f, i) => (
              <div key={f.id} title={[shortName(f, flows), f.label].filter(Boolean).join(' · ')}>
                <div className="core-fm-vu">
                  <FlowVu flow={f} live={live} on={on} size="compact" />
                </div>
                {audios.length > 1 && <small>{i + (video ? 1 : 2)}</small>}
              </div>
            ))}
          </div>
        )}
      </>
  );
}

/** Les adresses d'un flux envoyé et l'état de chacune. */
function LegsTable({ flows, ioOf, conv, two, house }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null; conv?: Convention; two: boolean; house: string }) {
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
                return (
                  <td key={l.color}>
                    <span className="core-fm-ip">
                      <Dot tone={set ? legTone(f, io, false, i) : undefined} />
                      {set ? `${ip}:${port}` : '—'}
                      <Hand want={wantOf(f, l.addr, manualLegs(conv, flows, f))} />
                    </span>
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
export function ReceiverWindow({
  flows,
  draft,
  nics,
  redundant,
  house,
  status,
  ioOf,
  live,
  clock,
  nmosOn,
  onDelete,
  onDiag,
  onClose,
}: {
  flows: Flow[];
  draft: HwConfig;
  nics: Nic[];
  redundant: boolean;
  house: string;
  status: GroupStatus;
  ioOf: (id: string) => FlowIo | null;
  live: boolean;
  clock: ClockState | null;
  nmosOn: boolean;
  onDelete: () => Promise<unknown> | void;
  onDiag: () => void;
  onClose: () => void;
}) {
  const head = flows[0];
  const group = groupOf(head);
  const form = useFlowForm({ dir: 'input', draft, nics, group, redundant, house });
  const { on, waiting, unplugged } = status;
  const ptp = clock?.ptp;
  const media = useFlowMedia({ flows, ioOf, live, on, waiting, unplugged, house });
  const sender = flows.find((f) => f.sender)?.sender;
  const connection = waiting ? (nmosOn ? t('by NMOS or here') : t('to connect')) : unplugged ? t('cut by the NMOS controller') : head.setBy === 'nmos' ? 'NMOS' : nmosOn ? t('NMOS or here') : t('Here');
  return (
    <SourceWindow
      k={`2110in/${group}`}
      name={head.name}
      tag="2110"
      tone={status.tone}
      state={status.text}
      sw={waiting ? <></> : undefined}
      media={media}
      info={
        <>
          {sender && <FlowLine label={tc('flux', 'Sender')}>{sender}</FlowLine>}
          <FlowLine label={t('Connection')}>{connection}</FlowLine>
          <FlowLine label={t('Media port')}>{redundant && draft.network.media2 ? t('Ports A and B · 2022-7') : t('Port {n}', { n: head.port === 2 ? 'B' : 'A' })}</FlowLine>
          <FlowLine label="PTP">{!ptp ? '—' : ptp.locked ? t('Locked · domain {n}', { n: ptp.domain }) : ptp.running ? t('Not locked · domain {n}', { n: ptp.domain }) : t('Not running')}</FlowLine>
          <FlowErrors flows={flows} ioOf={ioOf} />
        </>
      }
      valid={!!form.valid}
      more={waiting ? undefined : [{ label: t('Diagnostic'), icon: <Stethoscope size={14} />, onClick: onDiag }]}
      onSave={() => form.save()}
      onDelete={onDelete}
      onCancel={() => {
        form.cancel();
        onClose();
      }}
      onClose={onClose}
    >
      {form.essences(flows, ioOf)}
    </SourceWindow>
  );
}

export function FlowModal({
  flows,
  draft,
  nics,
  conv,
  redundant,
  house,
  status,
  ioOf,
  live,
  clock,
  softPacing,
  onClose,
  onToggle,
  onDelete,
  onSdp,
}: {
  flows: Flow[];
  draft: HwConfig;
  nics: Nic[];
  conv?: Convention;
  redundant: boolean;
  house: string;
  status: GroupStatus;
  ioOf: (id: string) => FlowIo | null;
  live: boolean;
  clock: ClockState | null;
  /** Envoyé en Noyau ou AF_XDP : cadencé par le logiciel. */
  softPacing: boolean;
  onClose: () => void;
  onToggle: (on: boolean) => void;
  onDelete: () => Promise<unknown> | void;
  onSdp: () => void;
}) {
  const head = flows[0];
  const group = groupOf(head);
  const form = useFlowForm({ dir: 'output', draft, nics, group, redundant, house });
  // Deux colonnes, A et B : en 2022-7, ou un flux envoyé sur les deux réseaux.
  const two = redundant || flows.some((f) => !!f.blue);
  const { on, waiting, unplugged } = status;
  const busy = useSwitching(`flow:${group}`);
  const ptp = clock?.ptp;
  const dest = `2110:${group}`;
  const title = on ? t('Sent') : t('Cut');
  const media = useFlowMedia({ flows, ioOf, live, on, waiting, unplugged, house });
  return (
    <BandModal
      name={head.name}
      dest={dest}
      tone={status.tone}
      state={status.text}
      sw={<DestSwitch id={dest} name={head.name} on={on} title={title} onChange={onToggle} disabled={waiting || busy} />}
      onClose={onClose}
      onCancel={() => {
        form.cancel();
        onClose();
      }}
      onDelete={onDelete}
      more={[{ label: 'SDP', icon: <FileText size={14} />, onClick: onSdp }]}
      onSave={() => form.save()}
      valid={!!form.valid}
      media={media}
      below={
        <>
          <FlowLine label={t('Media port')}>{head.blue ? t('Ports A and B · 2022-7') : t('Port {n}', { n: head.port === 2 ? 'B' : 'A' })}</FlowLine>
          {softPacing && (
            <FlowLine label={t('Pacing')}>
              <span className="st-muted">{t('Software, less precise · DPDK recommended')}</span>
            </FlowLine>
          )}
          <FlowLine label="PTP">{!ptp ? '—' : ptp.locked ? t('Locked · domain {n}', { n: ptp.domain }) : ptp.running ? t('Not locked · domain {n}', { n: ptp.domain }) : t('Not running')}</FlowLine>
          <LegsTable flows={flows} ioOf={ioOf} conv={conv} two={two} house={house} />
          {on && <SendCounters flows={flows} ioOf={ioOf} />}
          <FlowErrors flows={flows} ioOf={ioOf} />
        </>
      }
    >
      <FeedBlock id={dest} />
      {form.fields()}
    </BandModal>
  );
}

/** Envoyé : les compteurs de chaque essence, et ceux de MTL pour la vidéo (cadencement ST 2110-21). */
function SendCounters({ flows, ioOf }: { flows: Flow[]; ioOf: (id: string) => FlowIo | null }) {
  const rows = flows.map((f) => ({ f, io: ioOf(f.id) })).filter((x) => x.io);
  if (!rows.length) return null;
  const mtl = rows.find((x) => x.f.essence === 'video')?.io?.mtlTx;
  const n = (v?: number) => (v ?? 0).toLocaleString(locale());
  const us = (v: number) => `${v.toLocaleString(locale(), { maximumFractionDigits: 1 })} µs`;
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

export function SdpModal({ flows, onClose }: { flows: Flow[]; onClose: () => void }) {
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
                    onClick={() => void copyText(text)}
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
