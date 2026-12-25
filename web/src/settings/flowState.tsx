// L'état d'un flux, un seul calcul : celui du graphe du Routage (`GET /api/flows/graph`, `state` et
// `cause`). La liste d'Entrées et Sorties, le Routage, les fenêtres et les bandeaux le lisent ici, et
// le disent pareil : un point et un mot, puis la cause.
import { useEffect } from 'react';
import { create } from 'zustand';
import { Status, Tooltip, t, type StatusTone } from '@strata/ui';
import { api } from '../api';
import type { Graph, St } from './routing/model';

/** Un seul mot par état : une entrée ou une sortie coupée, « Coupée ». */
export function stateWord(s: St): string {
  return { active: t('Active'), standby: t('In standby'), warming: t('Starting'), fault: t('In fault'), off: t('Cut') }[s];
}

export const STATE_TONE: Record<St, StatusTone> = { active: 'ok', standby: 'off', warming: 'wait', fault: 'err', off: 'off' };

/** L'état et sa cause (sauf quand elle redit l'état). */
export function FlowState({ s, cause }: { s: St; cause: string }) {
  const word = stateWord(s);
  const same = (a: string) => a.toLowerCase().replace(/[.…]/g, '').trim();
  return (
    <span className="core-fl-state">
      <Status tone={STATE_TONE[s]}>{word}</Status>
      {cause && same(cause) !== same(word) && <small title={cause}>{cause}</small>}
    </span>
  );
}

/** Le mot d'une pastille : la cause quand elle dit mieux ce qui se passe, sinon l'état. */
export function pillWord(s: St, cause: string): string {
  if (s === 'active') return cause === 'noir' ? t('Black') : t('Ok');
  if (s === 'off' && (!cause || cause === 'coupée')) return stateWord(s);
  return cause ? cause[0].toUpperCase() + cause.slice(1) : stateWord(s);
}

/** L'état en pastille de couleur, son mot écrit (comme sur un mélangeur) ; la cause en infobulle. */
export function FlowPill({ s, cause }: { s: St; cause: string }) {
  const word = pillWord(s, cause);
  const tip = cause && cause.toLowerCase() !== word.toLowerCase() ? `${stateWord(s)} · ${cause}` : stateWord(s);
  return (
    <Tooltip tip={tip}>
      <span className={`core-fl-pill ${STATE_TONE[s]}`}>{word}</span>
    </Tooltip>
  );
}

// ---------- Le graphe, partagé ----------

const useGraph = create<{ g: Graph | null; at: number; users: number }>(() => ({ g: null, at: 0, users: 0 }));

function publishGraph(g: Graph | null) {
  if (g) useGraph.setState({ g, at: Date.now() });
}

/** Les pages ouvertes qui lisent déjà le graphe. */
let feeders = 0;

/** La liste ou le Routage, qui le lisent déjà : leur lecture sert aussi aux fenêtres. */
export function useGraphFrom(g: Graph | null) {
  useEffect(() => {
    feeders++;
    return () => void feeders--;
  }, []);
  useEffect(() => publishGraph(g), [g]);
}

/** Le graphe lu en dernier. */
export const graphNow = () => useGraph.getState().g;

let timer: ReturnType<typeof setInterval> | undefined;
async function read() {
  if (document.hidden || feeders > 0 || Date.now() - useGraph.getState().at < 1500) return;
  try {
    publishGraph(await api<Graph>('GET', '/api/flows/graph'));
  } catch {
    // Le serveur redémarre : relu au prochain tour.
  }
}

/** Relit le graphe toutes les 2 s tant qu'un état est affiché. */
function useGraphPoll() {
  useEffect(() => {
    const n = useGraph.getState().users + 1;
    useGraph.setState({ users: n });
    if (n === 1) {
      void read();
      timer = setInterval(() => void read(), 2000);
    }
    return () => {
      const m = useGraph.getState().users - 1;
      useGraph.setState({ users: m });
      if (m === 0) clearInterval(timer);
    };
  }, []);
}

/** Un flux du graphe : une source par sa clé (`sdi/<carte>/<n>`, `stream-in/<id>`…), une
 * destination par son identifiant (`2110:<groupe>`, `sdi:<carte>/<n>`, `ndi:<id>`, `<id>`). */
export type FlowRef = { key: string } | { dest: string };

export function useFlowNode(ref: FlowRef | null | undefined): { state: St; cause: string } | null {
  useGraphPoll();
  return useGraph((s) => {
    if (!ref || !s.g) return null;
    const n = s.g.nodes.find((x) => ('key' in ref ? x.type === 'source' && x.key === ref.key : x.type === 'destination' && x.dest === ref.dest));
    return n && n.type !== 'plugin' ? n : null;
  });
}
