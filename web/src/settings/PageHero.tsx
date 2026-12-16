// L'en-tête d'une page des réglages, celui des plugins : la tuile de l'icône, le titre, les actions à
// droite, puis les onglets soulignés sur leur bande. Sans sous-titre : le titre suffit.
// Une entrée du menu à onglets (Réseau, Alertes, Personnes, Serveur) donne les siens par `HeroTabs` :
// la page les affiche sous son en-tête sans avoir à les connaître.
import { createContext, useContext, type ReactNode } from 'react';

export interface HeroTab {
  id: string;
  label: ReactNode;
  /** Un nombre gris après le libellé. */
  count?: number;
  /** Les changements pas encore enregistrés de l'onglet (une pastille ambre). */
  pending?: number;
}

/** Les onglets d'une entrée du menu, donnés à la page qu'elle affiche. */
export const HeroTabs = createContext<{ tabs: HeroTab[]; value: string; onTab: (id: string) => void; label?: string } | null>(null);

export function PageHero({ icon, app, off, title, side, sub, actions, tabs, value, onTab, tabsLabel }: {
  /** L'icône de la page (celle du menu), ou le logo d'un plugin (`app`). */
  icon: ReactNode;
  app?: boolean;
  off?: boolean;
  title: ReactNode;
  /** Juste à droite du titre (l'activation d'un plugin). */
  side?: ReactNode;
  sub?: ReactNode;
  actions?: ReactNode;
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
  }
  return (
    <>
      <div className="core-apphead">
        <span className={`core-app-icon big${app ? '' : ' page'}${off ? ' off' : ''}`}>{icon}</span>
        <div>
          {side ? (
            <div className="core-apphead-title">
              <h1>{title}</h1>
              {side}
            </div>
          ) : (
            <h1>{title}</h1>
          )}
          {sub && <p className="st-muted st-mono">{sub}</p>}
        </div>
        <div className="st-spacer" />
        {actions}
      </div>
      {tabs && (
        <div className="core-ptabs" role="tablist" aria-label={tabsLabel}>
          {tabs.map((x) => (
            <button key={x.id || '-'} type="button" role="tab" aria-selected={value === x.id} className={value === x.id ? 'on' : ''} onClick={() => onTab?.(x.id)}>
              {x.label}
              {x.count !== undefined && <small>{x.count}</small>}
              {!!x.pending && <span className="st-pending">{x.pending}</span>}
            </button>
          ))}
        </div>
      )}
    </>
  );
}
