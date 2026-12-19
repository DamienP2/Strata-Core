// L'en-tête d'une page des réglages (et des plugins) : le PageHead de @strata/ui (C), le titre et les
// onglets sur la même ligne, les chiffres puis les actions à droite. Pas d'icône : le menu la montre.
// Une entrée du menu à onglets (Personnes, Serveur) donne les siens par `HeroTabs` : la page les
// affiche sans avoir à les connaître.
import { createContext, useContext, type ReactNode } from 'react';
import { PageHead, type PageFig } from '@strata/ui';

export interface HeroTab {
  id: string;
  label: ReactNode;
  /** Un nombre gris après le libellé. */
  count?: number;
  /** Les changements pas encore enregistrés de l'onglet (une pastille ambre). */
  pending?: number;
}

/** Les onglets d'une entrée du menu, donnés à la page qu'elle affiche. */
export const HeroTabs = createContext<{ tabs: HeroTab[]; value: string; onTab: (id: string) => void; label?: string; title?: string } | null>(null);

export function PageHero({ title, crumb, side, sub, actions, narrow, figs, tabs, value, onTab, tabsLabel }: {
  /** Gardés pour les appels existants : l'en-tête n'a plus d'icône. */
  icon?: ReactNode;
  app?: boolean;
  off?: boolean;
  title: ReactNode;
  /** La section du menu, avant le titre. */
  crumb?: ReactNode;
  /** Juste à droite du titre (l'activation d'un plugin, un état). */
  side?: ReactNode;
  /** Un fait court (une version), gris, avant les actions. */
  sub?: ReactNode;
  actions?: ReactNode;
  /** Sur téléphone, à la place des boutons marqués `wide`. */
  narrow?: ReactNode;
  figs?: PageFig[];
  tabs?: HeroTab[];
  value?: string;
  onTab?: (id: string) => void;
  tabsLabel?: string;
}) {
  const group = useContext(HeroTabs);
  if (!tabs && group) {
    tabs = group.tabs;
    value = group.value;
    onTab = group.onTab;
    tabsLabel = group.label;
    // Le titre de l'entrée du menu (Stockage, Notifications), pas celui de l'onglet.
    if (group.title) title = group.title;
  }
  return (
    <PageHead title={title} crumb={crumb} side={side} sub={sub} figs={figs} tabs={tabs} value={value} onTab={onTab} tabsLabel={tabsLabel} narrow={narrow}>
      {actions}
    </PageHead>
  );
}
