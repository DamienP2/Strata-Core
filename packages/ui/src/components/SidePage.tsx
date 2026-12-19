/*
 * La mise en page des pages : une liste à gauche, la page à droite, avec son en-tête (titre, sous-titre
 * factuel, action principale) et d'éventuels sous-onglets. Repris de LiveCut (classes renommées st-) ;
 * NavSection accepte des actions comme dans CG.
 */
import { useEffect, type ComponentType, type ReactNode } from 'react';
import { ChevronRight, Menu, X } from 'lucide-react';
import { create } from 'zustand';
import { t } from '../i18n';
import { Tabs, type TabItem } from './system';

/** Le menu de gauche en tiroir (sous 900 px) : ouvert ou non, et s'il y en a un sur la page. */
export const useNavDrawer = create<{ open: boolean; present: number }>(() => ({ open: false, present: 0 }));
const setDrawer = (open: boolean) => useNavDrawer.setState({ open });

/** Le bouton ☰ de la barre du haut : n'apparaît que sous 900 px, quand la page a un menu. */
export function NavToggle() {
  const { open, present } = useNavDrawer();
  if (!present) return null;
  return (
    <button type="button" className="st-help st-burger" aria-label={t('Menu')} aria-expanded={open} onClick={() => setDrawer(!open)}>
      {open ? <X size={18} /> : <Menu size={18} />}
    </button>
  );
}

export function SidePage({ nav, children, className, wide = true }: { nav: ReactNode; children: ReactNode; className?: string; wide?: boolean }) {
  const open = useNavDrawer((s) => s.open);
  useEffect(() => {
    useNavDrawer.setState((s) => ({ present: s.present + 1 }));
    return () => useNavDrawer.setState((s) => ({ present: s.present - 1, open: false }));
  }, []);
  return (
    <div className={`st-side-page st-page ${open ? 'nav-open' : ''} ${className ?? ''}`}>
      <aside
        className="st-side-nav"
        onClick={(e) => {
          // Une page choisie dans le tiroir le referme.
          if ((e.target as HTMLElement).closest('.st-side-item')) setDrawer(false);
        }}
      >
        {nav}
      </aside>
      {open && <div className="st-side-scrim" onClick={() => setDrawer(false)} />}
      <main className="st-page-main">
        <div className={`st-page-inner ${wide ? 'wide' : ''}`}>{children}</div>
      </main>
    </div>
  );
}

/** Une page sans liste à gauche (le cockpit, une appli). */
export function Page({ children, className, wide = true }: { children: ReactNode; className?: string; wide?: boolean }) {
  return (
    <main className={`st-page-main st-page ${className ?? ''}`}>
      <div className={`st-page-inner ${wide ? 'wide' : ''}`}>{children}</div>
    </main>
  );
}

/** Un titre de section de la liste de gauche, avec des actions à droite si besoin. */
export function NavSection({ title, actions, pending }: { title: string; actions?: ReactNode; pending?: number }) {
  return (
    <div className="st-side-section">
      <span className="st-grow">{title}</span>
      {!!pending && <span className="st-pending">{pending}</span>}
      {actions}
    </div>
  );
}

export interface NavItemProps {
  icon: ComponentType<{ size?: number }>;
  label: string;
  on?: boolean;
  onClick: () => void;
  /** Un point : `ok` (vert), `warn` (orange), `bad` (rouge). */
  status?: 'ok' | 'warn' | 'bad' | null;
  count?: number;
  /** Les changements pas encore enregistrés de cette page (une pastille ambre). */
  pending?: number;
}

export function NavItem({ icon: Icon, label, on, onClick, status, count, pending }: NavItemProps) {
  return (
    <div
      className={`st-side-item ${on ? 'on' : ''}`}
      role="link"
      tabIndex={0}
      aria-current={on ? 'page' : undefined}
      onClick={onClick}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          onClick();
        }
      }}
    >
      <Icon size={15} />
      <span className="st-grow">{label}</span>
      {count !== undefined && <span className="st-count">{count}</span>}
      {!!pending && <span className="st-pending">{pending}</span>}
      {status && <span className={`st-dot ${status}`} />}
    </div>
  );
}

/** Un chiffre de l'en-tête : la valeur en gras, son mot en gris. */
export interface PageFig {
  value: ReactNode;
  label: ReactNode;
  title?: string;
}

/**
 * L'en-tête d'une page (C) : le titre et les onglets sur la même ligne, onglets alignés en bas ;
 * à droite, les chiffres puis les actions (au plus un bouton principal). Sur téléphone : le titre et
 * les actions sur une ligne (`narrow` remplace les boutons à libellé), les onglets dessous.
 * `sub` : un fait court (une version), affiché comme un chiffre.
 */
export function PageHead<T extends string = string>({ title, crumb, side, sub, tabs, value, onTab, tabsLabel, figs, children, narrow }: {
  title: ReactNode;
  /** La section du menu, avant le titre (« Flux › »). */
  crumb?: ReactNode;
  /** Juste après le titre : un état, un interrupteur. */
  side?: ReactNode;
  sub?: ReactNode;
  tabs?: TabItem<T>[];
  value?: T;
  onTab?: (id: T) => void;
  tabsLabel?: string;
  figs?: PageFig[];
  /** Les actions, à droite. */
  children?: ReactNode;
  /** Sur téléphone, à la place des boutons marqués `wide` : des boutons icône. */
  narrow?: ReactNode;
}) {
  return (
    <div className="st-head">
      <div className="st-head-t">
        {crumb && (
          <span className="st-crumb">
            {crumb}
            <ChevronRight size={14} />
          </span>
        )}
        <h1>{title}</h1>
        {side}
      </div>
      {tabs && value !== undefined && <Tabs pos="top" items={tabs} value={value} onChange={(v) => onTab?.(v)} label={tabsLabel} />}
      <div className="st-head-fill" />
      {(figs?.length || sub) && (
        <div className="st-head-figs">
          {figs?.map((f, i) => (
            <span key={i} className="st-fig" title={f.title}>
              <b>{f.value}</b>
              {f.label}
            </span>
          ))}
          {sub && <span className="st-fig">{sub}</span>}
        </div>
      )}
      {(children || narrow) && (
        <div className="st-head-acts">
          {children}
          {narrow && <span className="narrow">{narrow}</span>}
        </div>
      )}
    </div>
  );
}

export interface SubTab<T extends string> {
  id: T;
  label: string;
  icon?: ReactNode;
  count?: number;
  /** Les changements pas encore enregistrés (une pastille ambre). */
  pending?: number;
}

/** Les pages d'une section, sous son titre ; `children` : les actions de la page ouverte. */
export function SubTabs<T extends string>({ items, value, onChange, children }: { items: SubTab<T>[]; value: T; onChange: (v: T) => void; children?: ReactNode }) {
  return (
    <div className="st-subtabrow">
      <div className="st-tabs st-subtabs" role="tablist">
        {items.map((i) => (
          <button key={i.id} type="button" role="tab" aria-selected={i.id === value} className={i.id === value ? 'on' : ''} onClick={() => onChange(i.id)}>
            {i.icon}
            <span>{i.label}</span>
            {i.count !== undefined && <span className="st-subtab-n">{i.count}</span>}
            {!!i.pending && <span className="st-pending">{i.pending}</span>}
          </button>
        ))}
      </div>
      {children}
    </div>
  );
}
