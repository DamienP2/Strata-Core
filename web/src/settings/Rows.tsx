// Petites pièces des pages Système en bento : une ligne libellé / valeur, un état (pastille et texte).
import type { ReactNode } from 'react';
import type { FieldChange } from '@strata/ui';
import { ChLabel } from '../changes/Marks';

/** Une ligne d'une carte : le libellé à gauche, la valeur à droite. */
export function Row({ label, children, className, title, changed }: { label: ReactNode; children?: ReactNode; className?: string; title?: string; changed?: FieldChange }) {
  return (
    <div className={['core-sys-row', className, changed && 'core-dirty'].filter(Boolean).join(' ')}>
      <ChLabel label={label} changed={changed} />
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
