// Les petites pièces des pages du matériel en bento : un état (pastille et texte), une jauge, une
// ligne libellé-valeur, une tuile de chiffre clé.
import type { ReactNode } from 'react';
import { KeyValue, Stat, Status } from '@strata/ui';

export type Tone = 'ok' | 'warn' | 'bad' | 'accent' | undefined;

/** Un état : la pastille de couleur et son texte. */
export function State({ tone, children, title }: { tone?: Tone; children: ReactNode; title?: string }) {
  return (
    <Status tone={tone === 'accent' ? 'ok' : tone} title={title}>
      {children}
    </Status>
  );
}

/** Une jauge : le libellé, la valeur en grand (et un détail à droite), la barre (orange ou rouge
 *  passé un seuil). */
export function BigMeter({ label, value, right, pct, tone, title }: { label: ReactNode; value: ReactNode; right?: ReactNode; pct: number | null; tone?: 'warn' | 'bad'; title?: string }) {
  return <Stat label={label} value={value} sub={right ?? undefined} pct={pct ?? 0} level={tone === 'bad' ? 'err' : (tone ?? '')} title={title} />;
}

/** Une ligne : le libellé à gauche, la valeur (en chasse fixe, grise) à droite. */
export function Kv({ label, children }: { label: ReactNode; children?: ReactNode }) {
  return <KeyValue k={label}>{children ?? '—'}</KeyValue>;
}

/** Un chiffre clé en tête de page : le libellé, la valeur (avec sa pastille), le détail. */
export function KpiTile({ label, value, detail, tone, mono }: { label: ReactNode; value: ReactNode; detail?: ReactNode; tone?: Tone; mono?: boolean }) {
  return (
    <Stat
      label={tone ? <Status tone={tone === 'accent' ? 'ok' : tone}>{label}</Status> : label}
      value={mono ? <span className="st-mono">{value}</span> : value}
      sub={detail}
    />
  );
}
