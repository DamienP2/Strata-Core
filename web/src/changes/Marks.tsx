// Les repères de ce qui n'est pas encore enregistré, sur une ligne ou une carte (le champ : `Field`
// et `Was` de @strata/ui, d'après `Pending.mark`).
import type { ReactNode } from 'react';
import { ChangeTag, Was, t, type FieldChange } from '@strata/ui';
import { same, type Edit } from '../edits';
import { show } from './describe';

/** « Modifié » si un objet a des changements en attente (rien s'il est supprimé : la ligne le dit). */
export function RowTag({ edits, fresh }: { edits?: Edit[]; fresh?: boolean }) {
  if (fresh) return <ChangeTag kind="new" />;
  if (!edits?.length || edits.some((e) => e.path[e.path.length - 1] === '$delete')) return null;
  return <ChangeTag kind="changed" />;
}

/**
 * Un champ d'une fenêtre (qui garde sa copie jusqu'à OK) : changé s'il n'est plus comme sur le
 * serveur (`base`) ; ↺ y remet la copie.
 */
export function differs<T>(cur: T, base: T | undefined, revert: (v: T) => void, fmt: (v: T) => string = (v) => show(v, t)): FieldChange | undefined {
  if (base === undefined || same(empty(cur), empty(base))) return undefined;
  return { old: fmt(base), revert: () => revert(base) };
}

/** Rien, zéro, faux, vide : la même absence de réglage. */
const empty = (v: unknown) => (v === '' || v === 0 || v === false || v === null ? undefined : v);

/**
 * Les champs d'une copie (`cur`, d'une fenêtre) comparés à l'objet du serveur (`base`, absent pour
 * un objet nouveau : aucun repère) : `ch('clé')` donne le `changed` d'un `Field`.
 */
export function windowMarks<T extends object>(cur: T, base: T | undefined, put: <K extends keyof T>(k: K, v: T[K]) => void) {
  return <K extends keyof T>(k: K, fmt?: (v: T[K]) => string) => (base ? differs<T[K]>(cur[k], base[k], (v) => put(k, v), fmt) : undefined);
}

/** Un réglage sans `Field` (un `NumberField` à libellé, un bloc) : le même repère autour. */
export function Marked({ changed, children, className }: { changed?: FieldChange; children: ReactNode; className?: string }) {
  return (
    <div className={['core-marked', className, changed && 'core-dirty'].filter(Boolean).join(' ')}>
      {children}
      {changed && <Was {...changed} />}
    </div>
  );
}

/** La valeur d'avant d'un secret (mot de passe, communauté) : jamais montrée. */
export const hidden = (v: unknown) => (v ? '••••••' : '—');

/** Le libellé d'une ligne (libellé à gauche, réglage à droite) : changé, un point ambre devant, et
 * dessous sa valeur d'avant et ↺. */
export function ChLabel({ label, changed }: { label: ReactNode; changed?: FieldChange }) {
  return (
    <span className="core-chl">
      <span className="core-chl-t">{label}</span>
      {changed && <Was {...changed} />}
    </span>
  );
}
