// Maquette : le Core après l'audit UX (scratchpad ux/audit-ux.md), navigable page à page.
// - Carte de navigation par tâche : Exploitation · Plugins · Surveillance · Accès · Système.
// - Un seul vocabulaire (Entrées / Sorties, Source, Plugin, Arrêtée / Coupée, A / B, « Carte · SDI n »).
// - Un seul état par flux (pastille, mot, cause), le même dans Entrées / Sorties, Routage et la fenêtre.
// - Immédiat : ce qui touche l'antenne (lien, marche / arrêt). En attente : la configuration
//   (« Enregistrer (n) », repères ambre).
// - Routage : version simple de la vue Liens (docs/maquettes/liens.html pour la vue complète).
// Vrais composants et vrai CSS du Core, données factices, sans serveur. Construite par
// docs/maquettes/build-ux.mjs : docs/maquettes/ux.html.
import { StrictMode, useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import '@strata/ui/styles.css';
import '../src/core.css';
import { ContextMenuHost, DialogHost, Toasts, addTranslations, installEscape, installTooltips, setLang, setTheme } from '@strata/ui';
import { fr } from '../src/fr';
import { Shell } from './ux-shell';
import { FLUX_PAGES } from './ux-flux';
import { SYS_PAGES } from './ux-systeme';
import { OTHER_PAGES } from './ux-autres';
import { useNav } from './ux-mock';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

const PAGES = { ...FLUX_PAGES, ...SYS_PAGES, ...OTHER_PAGES };

function App() {
  const g = useNav((s) => s.go);
  const nonce = useNav((s) => s.nonce);
  useEffect(() => {
    if (!g.field) document.querySelector('.st-page-main')?.scrollTo({ top: 0 });
  }, [g.page, nonce, g.field]);
  const page = PAGES[g.page];
  return (
    <>
      <Shell page={g.page}>
        {page ? (
          <div key={`${g.page}${g.tab ?? ''}`} style={{ display: 'contents' }}>
            {page()}
          </div>
        ) : null}
      </Shell>
      <ContextMenuHost />
      <DialogHost />
      <Toasts />
    </>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
