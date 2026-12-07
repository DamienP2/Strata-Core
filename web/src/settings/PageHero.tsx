// L'en-tête d'une page des réglages, celui des plugins : la tuile de l'icône, le titre, les actions à
// droite, puis les onglets soulignés sur leur bande.
import type { ReactNode } from 'react';

export interface HeroTab {
  id: string;
  label: ReactNode;
}

export function PageHero({ icon, app, off, title, sub, actions, tabs, value, onTab, tabsLabel }: {
  /** L'icône de la page (celle du menu), ou le logo d'un plugin (`app`). */
  icon: ReactNode;
  app?: boolean;
  off?: boolean;
  title: ReactNode;
  sub?: ReactNode;
  actions?: ReactNode;
  tabs?: HeroTab[];
  value?: string;
  onTab?: (id: string) => void;
  tabsLabel?: string;
}) {
  return (
    <>
      <div className="core-apphead">
        <span className={`core-app-icon big${app ? '' : ' page'}${off ? ' off' : ''}`}>{icon}</span>
        <div>
          <h1>{title}</h1>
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
            </button>
          ))}
        </div>
      )}
    </>
  );
}
