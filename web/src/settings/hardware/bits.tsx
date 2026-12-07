// Les petites pièces des pages du matériel en bento : un état (pastille et texte), une jauge, une
// ligne libellé-valeur, une tuile de chiffre clé.
import type { ReactNode } from 'react';

export type Tone = 'ok' | 'warn' | 'bad' | 'accent' | undefined;

/** Un état : la pastille de couleur et son texte. */
export function State({ tone, children, title }: { tone?: Tone; children: ReactNode; title?: string }) {
  return (
    <span className="core-cstate" title={title}>
      <span className={`st-dot ${tone ?? ''}`} />
      {children}
    </span>
  );
}

/** Une jauge : le libellé, la valeur en grand (et un détail à droite), la barre (orange ou rouge
 *  passé un seuil). */
export function BigMeter({ label, value, right, pct, tone, title }: { label: ReactNode; value: ReactNode; right?: ReactNode; pct: number | null; tone?: 'warn' | 'bad'; title?: string }) {
  return (
    <div className="core-cgauge" title={title}>
      <span className="st-field-label">{label}</span>
      <div className="core-cgauge-v">
        <b>{value}</b>
        {right != null && <span className="st-mono st-muted">{right}</span>}
      </div>
      <span className={`core-cbar ${tone ?? ''}`}>{pct != null && <i style={{ width: `${Math.min(100, Math.max(0, pct))}%` }} />}</span>
    </div>
  );
}

/** Une ligne : le libellé à gauche, la valeur (en chasse fixe, grise) à droite. */
export function Kv({ label, children }: { label: ReactNode; children?: ReactNode }) {
  return (
    <div className="core-line">
      <span>{label}</span>
      <span className="st-muted st-mono">{children ?? '—'}</span>
    </div>
  );
}

/** Un chiffre clé en tête de page : le libellé, la valeur (avec sa pastille), le détail. */
export function KpiTile({ label, value, detail, tone, mono }: { label: ReactNode; value: ReactNode; detail?: ReactNode; tone?: Tone; mono?: boolean }) {
  return (
    <section className="st-card core-ckpi">
      <span className="st-field-label">{label}</span>
      <div className="core-ckpi-v">
        {tone && <span className={`st-dot ${tone}`} />}
        <span className={mono ? 'st-mono' : undefined}>{value}</span>
      </div>
      {detail && <div className="core-ckpi-d">{detail}</div>}
    </section>
  );
}
