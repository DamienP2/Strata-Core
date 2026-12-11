// Ce que partagent les pages du matériel : le chargement, la barre d'enregistrement.
import { useEffect } from 'react';
import { SaveBar } from '@strata/ui';
import { useRevs } from '../../resource';
import { discardHw, followHw, loadHw, reloadHw, saveHw, useHw, useHwConflict, useHwDirty, type HwConfig, type Snapshot } from './store';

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

/** Les pages qui partagent ces réglages : on passe de l'une à l'autre sans perdre les changements. */
const HW_PAGES = [
  '/reglages/sdi',
  '/reglages/ndi',
  '/reglages/st2110',
  '/reglages/reseau',
  '/reglages/horloge',
  ...['st2110/senders', 'st2110/receivers', 'st2110/settings', 'sdi/in', 'sdi/out', 'ndi/sources', 'ndi/destinations'].map((k) => `/reglages/flux/${k}`),
];
const leave = { keeps: (to: string) => HW_PAGES.includes(to.split(/[?#]/)[0]), onDiscard: discardHw };

export function HwSaveBar() {
  const dirty = useHwDirty();
  const saving = useHw((s) => s.saving);
  const error = useHw((s) => s.error);
  const conflict = useHwConflict();
  return <SaveBar dirty={dirty} saving={saving} error={error} conflict={conflict} onSave={() => void saveHw()} onDiscard={discardHw} onReload={() => void reloadHw()} leave={leave} />;
}

