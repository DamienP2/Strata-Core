/*
 * Une fenêtre au-dessus de la page (C : en-tête et pied teintés). Quatre largeurs : S 440 (1 à 3
 * champs, confirmation), M 640 (formulaire), L 1 040 (un objet avec son aperçu), XL 1 320 et haute
 * (un flux et son grand aperçu) ; plein écran sur téléphone. En-tête : le titre, `side` (un état, un interrupteur), ✕. Pied : `start` à gauche
 * (Supprimer, actions secondaires), `footer` à droite (Annuler puis le verbe de l'action).
 * Se ferme par la croix, un clic sur le fond ou Échap (installEscape). Avec `onSubmit`, c'est un
 * formulaire : Entrée l'envoie.
 */
import { useEffect, useRef, type ReactNode } from 'react';
import { X } from 'lucide-react';
import { t } from '../i18n';

export type ModalSize = 's' | 'm' | 'l' | 'xl';

export function Modal({ title, children, footer, start, side, onClose, onSubmit, wide, size, className }: {
  title: ReactNode;
  /** Ignorée : les fenêtres n'ont pas d'icône. Gardée pour les applis qui la donnent encore. */
  icon?: ReactNode;
  children: ReactNode;
  /** Les boutons, à droite. */
  footer?: ReactNode;
  /** Les actions secondaires et Supprimer, à gauche du pied. */
  start?: ReactNode;
  /** Après le titre : un état, un interrupteur. */
  side?: ReactNode;
  onClose: () => void;
  onSubmit?: () => void;
  /** Ancien nom de `size="l"`. */
  wide?: boolean;
  size?: ModalSize;
  className?: string;
}) {
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    // Le premier champ prend la main.
    form.current?.querySelector<HTMLElement>('.st-modal-body input:not([type="checkbox"]):not([type="radio"]), .st-modal-body textarea, .st-modal-body button.st-dd-btn')?.focus();
  }, []);
  const s = size ?? (wide ? 'l' : 's');
  return (
    <div className="st-modal-back" onPointerDown={onClose}>
      <form
        ref={form}
        className={['st-modal', s !== 's' && s, className].filter(Boolean).join(' ')}
        role="dialog"
        aria-modal="true"
        onPointerDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          onSubmit?.();
        }}
      >
        <header>
          <h2>{title}</h2>
          {side}
          <button type="button" className="st-icon-btn ghost" aria-label={t('Close')} data-tip={t('Close')} onClick={onClose}>
            <X size={16} />
          </button>
        </header>
        <div className="st-modal-body">{children}</div>
        {(footer || start) && (
          <footer>
            {start}
            {start && <span className="st-spacer" />}
            {footer}
          </footer>
        )}
      </form>
    </div>
  );
}
