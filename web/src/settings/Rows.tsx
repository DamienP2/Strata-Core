// Petites pièces des pages Système en bento : une ligne libellé / valeur, un état (pastille et texte).
import type { ReactNode } from 'react';

/** Une ligne d'une carte : le libellé à gauche, la valeur à droite. */
export function Row({ label, children, className, title }: { label: ReactNode; children?: ReactNode; className?: string; title?: string }) {
  return (
    <div className={`core-sys-row${className ? ` ${className}` : ''}`}>
      <span>{label}</span>
      <span className="r" title={title}>
        {children}
      </span>
    </div>
  );
}

/** Un état : la pastille (gris sans `tone`) et son texte. */
export function State({ tone, children, title }: { tone?: 'ok' | 'warn' | 'bad' | 'accent'; children: ReactNode; title?: string }) {
  return (
    <span className="core-sys-state" title={title}>
      <span className={tone ? `st-dot ${tone}` : 'st-dot'} />
      {children}
    </span>
  );
}
