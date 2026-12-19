/* Messages courts en bas à droite (A : gris, icône d'état), partis après 4 s ou fermés par ✕. */
import { create } from 'zustand';
import { CircleAlert, CircleCheck, Info, X } from 'lucide-react';
import { t } from '../i18n';

export type ToastKind = 'info' | 'ok' | 'error';
interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
}

const useToasts = create<{ toasts: Toast[] }>(() => ({ toasts: [] }));
let nextId = 0;

const drop = (id: number) => useToasts.setState((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));

/** Affiche un message court ; `ok` avec une coche verte, `error` avec un rond rouge. */
export function toast(message: string, kind: ToastKind = 'info') {
  const id = ++nextId;
  useToasts.setState((s) => ({ toasts: [...s.toasts, { id, message, kind }] }));
  setTimeout(() => drop(id), kind === 'error' ? 6000 : 4000);
}

/** Monté une seule fois dans l'appli. */
export function Toasts() {
  const toasts = useToasts((s) => s.toasts);
  return (
    <div className="st-toasts" role="status" aria-live="polite">
      {toasts.map((x) => {
        const Icon = x.kind === 'error' ? CircleAlert : x.kind === 'ok' ? CircleCheck : Info;
        return (
          <div key={x.id} className={`st-toast ${x.kind}`}>
            <Icon size={16} />
            <span className="st-toast-text">{x.message}</span>
            <button type="button" className="st-icon-btn ghost" aria-label={t('Close')} onClick={() => drop(x.id)}>
              <X size={14} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
