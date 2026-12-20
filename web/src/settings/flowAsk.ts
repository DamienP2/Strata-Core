// Entrées, Sorties et le Générateur demandent à la page d'un type (2110, SDI, NDI, IP, Mires), montée sans sa liste
// (`bare`), d'ouvrir la fenêtre d'un flux, sa fenêtre de création ou ses réglages YouTube : la fenêtre
// d'édition reste celle du type, la liste est la même pour tous.
import { useEffect } from 'react';
import { create } from 'zustand';
import type { FlowFilterId, Side } from './nav';

export interface FlowAsk {
  filter: FlowFilterId;
  side: Side;
  /** Le flux à ouvrir (son id dans la page du type). */
  id?: string;
  /** La fenêtre de création. */
  add?: boolean;
  /** Les réglages YouTube (IP). */
  yt?: boolean;
  n: number;
}

export const useFlowAsk = create<{ ask: FlowAsk | null }>(() => ({ ask: null }));

let count = 0;
export function askFlow(a: Omit<FlowAsk, 'n'>) {
  useFlowAsk.setState({ ask: { ...a, n: ++count } });
}

/** Dans la page d'un type : `fn` pour chaque demande qui la vise (et que `when` accepte), une fois. */
export function useAsked(filter: FlowFilterId, side: Side, fn: (a: FlowAsk) => void, when: (a: FlowAsk) => boolean = () => true) {
  const a = useFlowAsk((s) => s.ask);
  useEffect(() => {
    if (!a || a.filter !== filter || a.side !== side || !when(a)) return;
    fn(a);
    useFlowAsk.setState((s) => (s.ask?.n === a.n ? { ask: null } : s));
  }, [a?.n]); // eslint-disable-line react-hooks/exhaustive-deps
}
