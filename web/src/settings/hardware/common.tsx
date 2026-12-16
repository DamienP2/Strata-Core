// Ce que partagent les pages du matériel : le chargement (les changements attendent
// l'enregistrement, en haut : store.ts).
import { useEffect } from 'react';
import { useRevs } from '../../resource';
import { followHw, loadHw, useHw, type HwConfig, type Snapshot } from './store';

/** Charge le matériel à la première page qui en a besoin ; rend l'instantané et les réglages. */
export function useHardware(): [Snapshot, HwConfig] | null {
  const snap = useHw((s) => s.snap);
  const draft = useHw((s) => s.draft);
  useEffect(() => {
    if (!useHw.getState().snap) void loadHw();
  }, []);
  // Écrit ailleurs (une autre page, un autre administrateur, NMOS) : relu aussitôt.
  const rev = useRevs('hardware');
  useEffect(() => followHw(rev), [rev]);
  return snap && draft ? [snap, draft] : null;
}
