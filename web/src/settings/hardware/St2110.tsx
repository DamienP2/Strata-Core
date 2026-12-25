// Flux › 2110 : les flux reçus (Receivers) et envoyés (Senders), chacun avec sa vidéo (2110-20),
// ses audios (2110-30, compatibles AES67 : leur annonce SAP est automatique, sans rien à montrer)
// et ses données ANC (2110-40).
// Leurs réglages (ports, MTL, NMOS) sont dans Système › Réseau (Network.tsx).
//
// Dans les réglages, une essence est un `Flow` ; celles d'un même flux partagent son `group`.
// Un flux envoyé est une destination : un plugin (à qui il est réservé) ou une source l'alimente
// (Dest.tsx).
//
// Ici, la page ; dans st2110/ : l'état d'un flux (model.ts), son formulaire (form.tsx), ses fenêtres
// (windows.tsx) et « Nouvelle entrée » ou « Nouvelle sortie » (New2110.tsx).
import { useState } from 'react';
import { usePoll } from '../../poll';
import { useHardware } from './common';
import { editHw, switchHw, type Capacity, type Flow, type HwConfig } from './store';
import { useAsked } from '../flowAsk';
import { RxDiag } from './RxDiag';
import { useDestsPoll } from './Dest';
import { deleteFlow } from '../deleteFlow';
import { essenceName, groupOf, groupsOf, groupState, type ClockState, type Dir, type FlowIo } from './st2110/model';
import { FlowModal, ReceiverWindow, SdpModal } from './st2110/windows';
import { New2110 } from './st2110/New2110';

interface FlowsState {
  flows: { id: string; io?: FlowIo | null }[];
  io?: { active: boolean };
}

/** ST 2110 : les fenêtres des flux reçus ou envoyés (`only`), demandées par la liste. */
export function St2110Page({ only: dir }: { only: Dir }) {
  const hw = useHardware();
  const [opened, setOpened] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [sdpOf, setSdpOf] = useState<Flow[] | null>(null);
  const [diagOf, setDiagOf] = useState<Flow[] | null>(null);
  useAsked('2110', dir === 'input' ? 'in' : 'out', (a) => (a.add ? setAdding(true) : a.id && setOpened(a.id)));
  // Aucune fenêtre ouverte : rien à lire.
  const idle = opened === null && diagOf === null;
  useDestsPoll(!idle);
  const io = usePoll<FlowsState>(idle ? null : '/api/hardware/flows');
  // La fenêtre de diagnostic les lit d'ici : plus souvent tant qu'elle est ouverte.
  const clock = usePoll<ClockState>(idle ? null : '/api/hardware/clock', diagOf ? 2000 : 5000);
  const cap = usePoll<Capacity>(idle ? null : '/api/hardware/ports', diagOf ? 1000 : 5000);
  // Les flux tournent : les vumètres lisent leurs crêtes.
  const live = !!io?.io?.active;
  if (!hw) return null;
  const [snap, draft] = hw;
  const redundant = draft.network.mediaMode !== 'separate';
  const ioOf = (id: string) => (live ? io?.flows.find((x) => x.id === id)?.io ?? null : null);
  // Un flux sans format est en 1080i50.
  const house = '1080i50';
  const remove = async (group: string) => {
    const ok = await deleteFlow(dir === 'input' ? `s:2110in/${group}` : `d:2110:${group}`);
    if (ok) setOpened(null);
    return ok;
  };
  // Envoyer : aussitôt (un flux pas encore enregistré suit la barre).
  const toggle = (group: string, on: boolean) => {
    const set = (x: HwConfig) => void x.flows.forEach((f) => groupOf(f) === group && (f.enabled = on));
    if (snap.config.flows.some((f) => groupOf(f) === group)) void switchHw('flow', group, on, set);
    else editHw(set);
  };
  const g = opened ? groupsOf(draft.flows, dir).find((x) => x.id === opened) : undefined;
  const status = g && groupState(g.flows, g.flows.map((f) => ioOf(f.id)), dir === 'input', redundant);
  return (
    <>
      {g && status && dir === 'input' && (
        <ReceiverWindow
          key={g.id}
          flows={g.flows}
          draft={draft}
          nics={snap.nics}
          redundant={redundant}
          house={house}
          status={status}
          ioOf={ioOf}
          live={live}
          clock={clock}
          nmosOn={draft.nmos?.enabled ?? false}
          onDelete={() => remove(g.id)}
          onDiag={() => setDiagOf(g.flows)}
          onClose={() => setOpened(null)}
        />
      )}
      {g && status && dir === 'output' && !sdpOf && (
        <FlowModal
          key={g.id}
          flows={g.flows}
          draft={draft}
          nics={snap.nics}
          conv={draft.convention}
          redundant={redundant}
          house={house}
          status={status}
          ioOf={ioOf}
          live={live}
          clock={clock}
          softPacing={snap.config.network.mediaIo === 'kernel' || snap.config.network.mediaIo === 'afXdp'}
          onClose={() => setOpened(null)}
          onToggle={(on) => toggle(g.id, on)}
          onDelete={() => remove(g.id)}
          onSdp={() => setSdpOf(g.flows)}
        />
      )}
      {adding && <New2110 dir={dir} draft={draft} onClose={() => setAdding(false)} />}
      {sdpOf && <SdpModal flows={sdpOf} onClose={() => setSdpOf(null)} />}
      {diagOf && <RxDiag name={diagOf[0].name} items={diagOf.map((f) => ({ flow: f, label: essenceName(f, diagOf) }))} redundant={redundant} house={house} flows={io} clock={clock} cap={cap} onClose={() => setDiagOf(null)} />}
    </>
  );
}
