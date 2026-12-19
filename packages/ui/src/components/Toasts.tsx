/* Messages courts en bas à droite (A : gris, icône d'état), partis après 4 s ou fermés par ✕ ; avec
 * `action`, un bouton (« Annuler ») et le temps qui reste, en trait sous le message. */
import type { CSSProperties, ReactNode } from 'react';
import { create } from 'zustand';
import { CircleAlert, CircleCheck, Info, X } from 'lucide-react';
import { t } from '../i18n';

export type ToastKind = 'info' | 'ok' | 'error';
export interface ToastAction {
  label: string;
  icon?: ReactNode;
  run: () => void;
}
interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
  icon?: ReactNode;
  action?: ToastAction;
  ms: number;
}

const useToasts = create<{ toasts: Toast[] }>(() => ({ toasts: [] }));
let nextId = 0;

const drop = (id: number) => useToasts.setState((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));

/** Affiche un message court ; `ok` avec une coche verte, `error` avec un rond rouge. `action` : un
 * bouton, le message part après `ms` (5 s) ; `icon` : à la place de celle de l'état. Rend son numéro. */
export function toast(message: string, kind: ToastKind = 'info', opts?: { action?: ToastAction; ms?: number; icon?: ReactNode }): number {
  const id = ++nextId;
  const ms = opts?.ms ?? (opts?.action ? 5000 : kind === 'error' ? 6000 : 4000);
  useToasts.setState((s) => ({ toasts: [...s.toasts, { id, message, kind, icon: opts?.icon, action: opts?.action, ms }] }));
  setTimeout(() => drop(id), ms);
  return id;
}

/** Retire un message tout de suite. */
export const dropToast = drop;

/** Monté une seule fois dans l'appli. */
export function Toasts() {
  const toasts = useToasts((s) => s.toasts);
  return (
    <div className="st-toasts" role="status" aria-live="polite">
      {toasts.map((x) => {
        const Icon = x.kind === 'error' ? CircleAlert : x.kind === 'ok' ? CircleCheck : Info;
        return (
          <div key={x.id} className={`st-toast ${x.kind}${x.action ? ' act' : ''}`} style={x.action ? ({ '--toast-ms': `${x.ms}ms` } as CSSProperties) : undefined}>
            {x.icon ?? <Icon size={16} />}
            <span className="st-toast-text">{x.message}</span>
            {x.action && (
              <button
                type="button"
                className="st-btn sm"
                onClick={() => {
                  drop(x.id);
                  x.action!.run();
                }}
              >
                {x.action.icon}
                {x.action.label}
              </button>
            )}
            <button type="button" className="st-icon-btn ghost" aria-label={t('Close')} onClick={() => drop(x.id)}>
              <X size={14} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
