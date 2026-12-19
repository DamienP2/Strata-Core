/*
 * Les composants du système (audit UI §7.5), un par fonction, dans la variante choisie. Leurs classes
 * sont dans styles/components.css ; ici, seulement le balisage et les petits comportements.
 */
import { forwardRef, useId, type ButtonHTMLAttributes, type ComponentType, type CSSProperties, type ReactElement, type ReactNode } from 'react';
import { Check, CircleAlert, Info, Minus, TriangleAlert } from 'lucide-react';

// ---------------------------------------------------------------- boutons

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'save' | 'confirm';

export interface ButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'type'> {
  variant?: ButtonVariant;
  /** 28 px (dans un tableau, un en-tête de carte) ; 32 px sinon. */
  size?: 'sm' | 'md';
  icon?: ReactNode;
  type?: 'button' | 'submit';
}

/** Un bouton : principal (accent, un par vue), secondaire, discret, danger (texte rouge), Enregistrer (ambre), confirmation (rouge plein). */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button({ variant = 'secondary', size = 'md', icon, type = 'button', className, children, ...rest }, ref) {
  const cls = ['st-btn', variant !== 'secondary' && variant, size === 'sm' && 'sm', className].filter(Boolean).join(' ');
  return (
    <button ref={ref} type={type} className={cls} {...rest}>
      {icon}
      {children}
    </button>
  );
});

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'type' | 'title'> {
  /** L'infobulle, obligatoire : c'est aussi le nom du bouton. */
  tip: string;
  icon: ReactNode;
  ghost?: boolean;
  primary?: boolean;
  size?: 'sm' | 'md';
  /** Un raccourci affiché dans l'infobulle. */
  keys?: string;
  type?: 'button' | 'submit';
}

/** Un bouton carré avec une icône ; son nom s'affiche en infobulle. */
export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(function IconButton({ tip, icon, ghost, primary, size = 'sm', keys, type = 'button', className, ...rest }, ref) {
  const cls = ['st-icon-btn', ghost && 'ghost', primary && 'primary', size === 'md' && 'md', className].filter(Boolean).join(' ');
  return (
    <button ref={ref} type={type} className={cls} aria-label={tip} data-tip={tip} data-keys={keys} {...rest}>
      {icon}
    </button>
  );
});

/** Une infobulle dessinée sur n'importe quel élément (installTooltips l'affiche). */
export function Tooltip({ tip, keys, children }: { tip: string; keys?: string; children: ReactElement<Record<string, unknown>> }) {
  return (
    <span className="st-tip-anchor" data-tip={tip} data-keys={keys} style={{ display: 'inline-flex' }}>
      {children}
    </span>
  );
}

// ---------------------------------------------------------------- états, étiquettes

export type StatusTone = 'ok' | 'warn' | 'err' | 'pending' | 'off' | 'wait';

/** Un état : un point coloré et un mot gris. La couleur ne va jamais sur le mot. */
export function Status({ tone = 'off', children, title, className }: { tone?: StatusTone | 'bad' | null; children: ReactNode; title?: string; className?: string }) {
  const t = tone === 'bad' ? 'err' : (tone ?? 'off');
  return (
    <span className={`st-state ${t}${className ? ` ${className}` : ''}`} title={title}>
      <span>{children}</span>
    </span>
  );
}

/** Une étiquette courte et neutre (un format, un type, une version). */
export function Tag({ children, title, className, icon }: { children: ReactNode; title?: string; className?: string; icon?: ReactNode }) {
  return (
    <span className={className ? `st-tag ${className}` : 'st-tag'} title={title}>
      {icon}
      {children}
    </span>
  );
}

// ---------------------------------------------------------------- cases, radios, curseur

/** Une case à cocher (pour un choix dans une liste ; un réglage marche / arrêt prend un Switch). */
export function Checkbox({ checked, onChange, label, disabled, mixed, className }: { checked: boolean; onChange: (v: boolean) => void; label?: ReactNode; disabled?: boolean; mixed?: boolean; className?: string }) {
  return (
    <label className={['st-check', mixed && 'mix', className].filter(Boolean).join(' ')}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} aria-checked={mixed ? 'mixed' : checked} />
      <span className="st-box" aria-hidden="true">
        {mixed ? <Minus /> : <Check />}
      </span>
      {label && <span>{label}</span>}
    </label>
  );
}

export interface RadioOption<T extends string> {
  value: T;
  label: ReactNode;
  /** Une ligne grise sous le libellé. */
  sub?: ReactNode;
  disabled?: boolean;
}

/** Un choix exclusif en tuiles (plus de 4 options, ou des options qui s'expliquent). */
export function RadioGroup<T extends string>({ value, options, onChange, label, className }: { value: T; options: RadioOption<T>[]; onChange: (v: T) => void; label?: string; className?: string }) {
  const name = useId();
  return (
    <div className={className ? `st-radios ${className}` : 'st-radios'} role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <label key={o.value} className="st-check st-radio">
          <input type="radio" name={name} checked={o.value === value} disabled={o.disabled} onChange={() => onChange(o.value)} />
          <span className="st-box" aria-hidden="true" />
          <span>
            {o.label}
            {o.sub && <small>{o.sub}</small>}
          </span>
        </label>
      ))}
    </div>
  );
}

/** Un curseur et son champ, liés ; `ticks` : des repères sous la piste. */
export function Slider({ value, onChange, min, max, step = 1, unit, label, disabled, ticks }: { value: number; onChange: (v: number) => void; min: number; max: number; step?: number; unit?: string; label: string; disabled?: boolean; ticks?: number[] }) {
  const p = `${((Math.min(max, Math.max(min, value)) - min) / (max - min || 1)) * 100}%`;
  const clamp = (n: number) => Math.max(min, Math.min(max, n));
  return (
    <div className="st-slider-wrap">
      <div className="st-slider">
        <input type="range" className="st-range" min={min} max={max} step={step} value={value} disabled={disabled} aria-label={label} style={{ '--p': p } as CSSProperties} onChange={(e) => onChange(Number(e.target.value))} />
        <span className="st-input">
          <input
            value={String(value).replace('.', ',')}
            disabled={disabled}
            inputMode="decimal"
            aria-label={label}
            onChange={(e) => {
              const n = Number(e.target.value.replace(',', '.').replace('−', '-'));
              if (Number.isFinite(n)) onChange(clamp(n));
            }}
          />
          {unit && <span className="unit">{unit}</span>}
        </span>
      </div>
      {ticks && (
        <div className="st-ticks" aria-hidden="true">
          {ticks.map((x) => (
            <span key={x}>{x}</span>
          ))}
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- chiffres clés

/** Le niveau d'une jauge : accent, puis orange dès 75 %, rouge dès 90 % (les seuils des alertes). */
export function meterLevel(pct: number, warn = 75, err = 90): '' | 'warn' | 'err' {
  return pct >= err ? 'err' : pct >= warn ? 'warn' : '';
}

/** Une jauge de 4 px (8 px avec `big`). */
export function Meter({ pct, level, big, title }: { pct: number; level?: '' | 'warn' | 'err'; big?: boolean; title?: string }) {
  const l = level ?? meterLevel(pct);
  return (
    <div className={['st-meter', l, big && 'big'].filter(Boolean).join(' ')} title={title} role="meter" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
      <i style={{ width: `${Math.max(0, Math.min(100, pct))}%` }} />
    </div>
  );
}

/** Un chiffre clé en tuile : le libellé, la valeur et son unité, une jauge ou une ligne grise si besoin. */
export function Stat({ label, value, unit, pct, level, sub, title }: { label: ReactNode; value: ReactNode; unit?: ReactNode; pct?: number; level?: '' | 'warn' | 'err'; sub?: ReactNode; title?: string }) {
  return (
    <div className="st-stat" title={title}>
      <span className="st-stat-l">{label}</span>
      <span className="st-stat-v">
        {value}
        {unit && <small>{unit}</small>}
      </span>
      {sub && <span className="st-stat-s">{sub}</span>}
      {pct !== undefined && <Meter pct={pct} level={level} />}
    </div>
  );
}

export function Stats({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={className ? `st-stats ${className}` : 'st-stats'}>{children}</div>;
}

// ---------------------------------------------------------------- lecture, sections, tableau

/** Une ligne de lecture : la clé à gauche, la valeur à droite (jamais un champ grisé). */
export function KeyValue({ k, children, mono, title }: { k: ReactNode; children: ReactNode; mono?: boolean; title?: string }) {
  return (
    <div className="st-kv">
      <span>{k}</span>
      <span className={mono ? 'st-mono' : undefined} title={title}>
        {children}
      </span>
    </div>
  );
}

/** Une partie d'une carte, sous un filet (jamais une carte dans une carte). */
export function Section({ title, children, className }: { title?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <div className={className ? `st-section ${className}` : 'st-section'}>
      {title && <h3>{title}</h3>}
      {children}
    </div>
  );
}

/**
 * Un tableau : en-tête teinté, lignes de 40 px (56 px avec `media`, pour une vignette), actions dans la
 * dernière colonne (`<td className="act">`). Il défile en largeur dans son cadre.
 */
export function Table({ children, media, className, flat, style }: { children: ReactNode; media?: boolean | 'preview'; className?: string; flat?: boolean; style?: CSSProperties }) {
  return (
    <div className={flat ? 'st-table-wrap flat' : 'st-table-wrap'}>
      <table className={['st-table', media === 'preview' ? 'preview' : media && 'media', className].filter(Boolean).join(' ')} style={style}>
        {children}
      </table>
    </div>
  );
}

/** Les actions d'une ligne : [interrupteur] [⋯], alignées à droite. */
export function TableActions({ children }: { children: ReactNode }) {
  return <span className="st-acts">{children}</span>;
}

/**
 * Une vignette 16:9 de 64 × 36 ; sans image, l'icône du type. `big` : 128 × 72 (88 × 50 sur
 * téléphone), toujours sombre, pour une ligne `Table media="preview"` ; `on` : l'icône pleine.
 */
export function Thumb({ src, icon: Icon, label, className, big, on }: { src?: string | null; icon?: ComponentType<{ size?: number }>; label?: string; className?: string; big?: boolean; on?: boolean }) {
  return (
    <span className={['st-thumb', big && 'big', on && 'on', className].filter(Boolean).join(' ')}>
      {src ? <img src={src} alt="" /> : Icon ? <Icon size={big ? 22 : 14} /> : label}
    </span>
  );
}

// ---------------------------------------------------------------- bandeau

/** Un bandeau dans la page : fond teinté, icône colorée, texte neutre, une action à droite. Sans bordure. */
export function Banner({ tone = 'warn', children, detail, action }: { tone?: 'warn' | 'err' | 'info'; children: ReactNode; detail?: ReactNode; action?: ReactNode }) {
  const Icon = tone === 'err' ? CircleAlert : tone === 'info' ? Info : TriangleAlert;
  return (
    <div className={`st-banner ${tone}`} role={tone === 'info' ? undefined : 'alert'}>
      <Icon size={16} />
      <span className="st-banner-text">
        <span>{children}</span>
        {detail && <small>{detail}</small>}
      </span>
      {action}
    </div>
  );
}

// ---------------------------------------------------------------- onglets

export interface TabItem<T extends string = string> {
  id: T;
  label: ReactNode;
  /** Un nombre gris après le libellé. */
  count?: number;
  /** Les changements pas encore enregistrés (une pastille ambre). */
  pending?: number;
}

/**
 * Les onglets à liseré : `top` pour les sections d'une page, `bottom` pour les filtres d'une liste
 * (avec `bar`, collés en bas de page). Mêmes mesures dans les deux cas.
 */
export function Tabs<T extends string>({ pos = 'top', items, value, onChange, label, bar, className }: { pos?: 'top' | 'bottom'; items: TabItem<T>[]; value: T; onChange: (v: T) => void; label?: string; bar?: boolean; className?: string }) {
  return (
    <div className={['st-ltabs', pos, bar && 'bar', className].filter(Boolean).join(' ')} role="tablist" aria-label={label}>
      {items.map((x) => (
        <button key={x.id || '-'} type="button" role="tab" aria-selected={x.id === value} className={x.id === value ? 'on' : ''} onClick={() => onChange(x.id)}>
          {x.label}
          {x.count !== undefined && <small>{x.count}</small>}
          {!!x.pending && <span className="st-pending">{x.pending}</span>}
        </button>
      ))}
    </div>
  );
}
