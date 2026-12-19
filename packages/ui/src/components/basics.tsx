/* Petits composants : état vide, « i », interrupteur, contrôle segmenté, petit choix, badge, point. */
import type { ComponentType, ReactNode } from 'react';
import { Info } from 'lucide-react';

/** Une zone vide, dans son conteneur (carte, tableau) : l'icône dans un rond, une phrase, l'action de création. */
export function Empty({ icon: Icon, text, children }: { icon?: ComponentType<{ size?: number }>; text: string; children?: ReactNode }) {
  return (
    <div className="st-empty">
      {Icon && (
        <span className="st-empty-icon">
          <Icon size={20} />
        </span>
      )}
      <span className="st-empty-text">{text}</span>
      {children}
    </div>
  );
}

/** Le « i » après un libellé : son texte s'affiche en infobulle dessinée. À utiliser avec parcimonie. */
export function InfoTip({ text }: { text: string }) {
  return (
    <span className="st-info" title={text} aria-label={text} role="img" tabIndex={0}>
      <Info size={13} />
    </span>
  );
}

/** Un interrupteur marche / arrêt (jamais de case à cocher visible) : son libellé à gauche, la piste
 * à droite, sans texte d'état. */
export function Switch({ checked, onChange, label, disabled, title }: { checked: boolean; onChange: (v: boolean) => void; label?: ReactNode; disabled?: boolean; title?: string }) {
  return (
    <label className={label ? 'st-switch labelled' : 'st-switch'} title={title}>
      {label && <span className="st-switch-l">{label}</span>}
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
    </label>
  );
}

export interface SegOption<T extends string> {
  value: T;
  label: ReactNode;
  title?: string;
  disabled?: boolean;
}

/** La valeur d'un réglage, 4 options au plus (C : accent léger). Plus d'options : RadioGroup ou Dropdown. */
export function Segmented<T extends string>({ value, options, onChange, className }: { value: T; options: SegOption<T>[]; onChange: (v: T) => void; className?: string }) {
  return (
    <div className={className ? `st-segmented ${className}` : 'st-segmented'} role="group">
      {options.map((o) => (
        <button key={o.value} type="button" title={o.title} disabled={o.disabled} aria-pressed={o.value === value} className={o.value === value ? 'on' : ''} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** Le petit choix des menus (langue FR | EN, thème Sombre | Clair | Système). */
export function Choice<T extends string>({ value, options, onChange }: { value: T; options: SegOption<T>[]; onChange: (v: T) => void }) {
  return (
    <div className="st-choice" role="group">
      {options.map((o) => (
        <button key={o.value} type="button" title={o.title} aria-pressed={o.value === value} className={o.value === value ? 'on' : ''} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export type Tone = 'ok' | 'warn' | 'bad' | 'accent';

/** Une étiquette courte (A : carré gris) ; avec un état, un point coloré devant. Préférer Tag et Status. */
export function Badge({ tone, children, title }: { tone?: Tone; children: ReactNode; title?: string }) {
  return (
    <span className={tone ? `st-badge ${tone}` : 'st-badge'} title={title}>
      {children}
    </span>
  );
}

/** Un point d'état seul : vert ok, orange attention, rouge perdu ; gris sans état. Avec un mot : Status. */
export function Dot({ tone, title }: { tone?: Exclude<Tone, 'accent'>; title?: string }) {
  return <span className={tone ? `st-dot ${tone}` : 'st-dot'} title={title} />;
}
