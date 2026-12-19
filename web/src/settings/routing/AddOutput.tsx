// « Nouveau flux » du Routage : une destination à créer (2110, NDI, IP), dans la fenêtre de création
// de la page de son type ; en attente jusqu'à « Enregistrer », comme là-bas.
import { Suspense, lazy, useState } from 'react';
import { ChevronDown, Plus } from 'lucide-react';
import { Button, IconButton, openContextMenu, t } from '@strata/ui';
import { KIND_LABEL, loadDests, type DestInfo } from '../hardware/Dest';
import { useHardware } from '../hardware/common';

const New2110 = lazy(() => import('../hardware/St2110').then((m) => ({ default: m.New2110 })));
const NewNdiOutput = lazy(() => import('../hardware/Ndi').then((m) => ({ default: m.NewNdiOutput })));
const NewStreamOutput = lazy(() => import('../Streams').then((m) => ({ default: m.NewStreamOutput })));

/** Les destinations qu'on crée ; une sortie SDI est un connecteur. */
const MADE: DestInfo['kind'][] = ['2110', 'ndi', 'stream'];

/** Le bouton (`narrow` : en icône, sur téléphone), le type choisi dans un menu. */
export function AddOutput({ narrow }: { narrow?: boolean }) {
  const hw = useHardware();
  const [open, setOpen] = useState<DestInfo['kind'] | null>(null);
  const close = () => {
    setOpen(null);
    void loadDests();
  };
  const choose = (e: React.MouseEvent) =>
    openContextMenu(
      e,
      MADE.filter((k) => k === 'stream' || hw).map((k) => ({ label: KIND_LABEL[k] ?? k, onClick: () => setOpen(k) })),
    );
  return (
    <>
      {narrow ? (
        <IconButton primary size="md" tip={t('New flow')} icon={<Plus size={16} />} onClick={choose} />
      ) : (
        <Button variant="primary" icon={<Plus size={14} />} onClick={choose}>
          {t('New flow')}
          <ChevronDown size={14} />
        </Button>
      )}
      <Suspense fallback={null}>
        {open === '2110' && hw && <New2110 dir="output" draft={hw[1]} onClose={close} />}
        {open === 'ndi' && hw && <NewNdiOutput taken={(hw[1].ndiOutputs ?? []).map((o) => o.id)} onClose={close} />}
        {open === 'stream' && <NewStreamOutput onClose={close} />}
      </Suspense>
    </>
  );
}
