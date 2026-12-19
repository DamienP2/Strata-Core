// Le contenu d'une page des réglages en bento : une grille de 4 colonnes, des cartes de 1 à 4 de
// large ; la dernière d'une rangée s'allonge pour la finir (pas de trou).
import { Children, cloneElement, isValidElement, type ReactElement, type ReactNode } from 'react';

/** Les largeurs des cartes d'une grille de `cols` colonnes, dans l'ordre : la dernière d'une rangée
 * s'allonge pour la finir. */
export function fill(spans: number[], cols = 4): number[] {
  const out: number[] = [];
  let used = 0;
  for (const s of spans) {
    const w = Math.min(Math.max(1, s), cols);
    if (used + w > cols) {
      out[out.length - 1] += cols - used;
      used = 0;
    }
    out.push(w);
    used = (used + w) % cols;
  }
  if (used) out[out.length - 1] += cols - used;
  return out;
}

/** La grille : ses cartes (`Tile`) gardent leur largeur, la dernière de chaque rangée la finit. */
export function Bento({ children, className }: { children: ReactNode; className?: string }) {
  const tiles = Children.toArray(children).filter(isValidElement) as ReactElement<{ span?: number }>[];
  const spans = fill(tiles.map((x) => x.props.span ?? 1));
  return <div className={`core-bento${className ? ` ${className}` : ''}`}>{tiles.map((x, i) => cloneElement(x, { span: spans[i] }))}</div>;
}

/** Une carte : l'icône et le titre, les éléments à droite (actions, interrupteur, pastille), le contenu. */
export function Tile({ id, icon, title, right, span = 1, className, flush, children }: {
  /** Une ancre (une alerte y mène : `#seuils`). */
  id?: string;
  icon?: ReactNode;
  title: ReactNode;
  right?: ReactNode;
  /** Sa largeur, de 1 à 4 colonnes. */
  span?: number;
  className?: string;
  /** Sans marge intérieure (un tableau, une liste). */
  flush?: boolean;
  children?: ReactNode;
}) {
  return (
    <section id={id} className={`st-card core-tile${className ? ` ${className}` : ''}`} style={{ gridColumn: `span ${span}` }}>
      <header>
        {icon}
        <h2>{title}</h2>
        <div className="st-spacer" />
        {right}
      </header>
      {children !== undefined && <div className={`core-tile-body${flush ? ' flush' : ''}`}>{children}</div>}
    </section>
  );
}

/** Une valeur sous son libellé (en petites capitales grises). */
export function Field({ label, children, mono }: { label: ReactNode; children: ReactNode; mono?: boolean }) {
  return (
    <div className="core-field">
      <span className="st-field-label">{label}</span>
      <div className={mono ? 'st-mono' : undefined}>{children}</div>
    </div>
  );
}
