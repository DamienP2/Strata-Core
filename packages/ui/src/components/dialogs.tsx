/*
 * Dialogues dessinés au lieu de confirm() / prompt() / alert() : une file, un dialogue à la
 * fois, affiché par l'unique <DialogHost /> monté dans l'appli. Repris de LiveCut.
 *
 *   if (!(await confirmDialog({ title, message, confirm, danger: true }))) return;
 *   const name = await promptDialog({ title, label, value });   // null si annulé ou vide
 *   await alertDialog({ title, message });
 */
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { create } from 'zustand';
import { X } from 'lucide-react';
import { t } from '../i18n';

export interface ConfirmOptions {
  title: string;
  message?: ReactNode;
  confirm?: string;
  cancel?: string;
  /** Une suppression : le bouton de confirmation en rouge plein. */
  danger?: boolean;
  /** Un enregistrement : le bouton de confirmation en ambre, comme Enregistrer partout. */
  save?: boolean;
}

export interface PromptOptions {
  title: string;
  message?: ReactNode;
  label?: string;
  value?: string;
  placeholder?: string;
  confirm?: string;
  password?: boolean;
}

export interface AlertOptions {
  title: string;
  message?: ReactNode;
}

type Request =
  | { id: number; kind: 'confirm'; opts: ConfirmOptions; resolve: (v: boolean) => void }
  | { id: number; kind: 'prompt'; opts: PromptOptions; resolve: (v: string | null) => void }
  | { id: number; kind: 'alert'; opts: AlertOptions; resolve: (v: void) => void };

const useDialogs = create<{ queue: Request[] }>(() => ({ queue: [] }));
let nextId = 0;

function push(r: Request) {
  useDialogs.setState((s) => ({ queue: [...s.queue, r] }));
}

export function confirmDialog(opts: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => push({ id: ++nextId, kind: 'confirm', opts, resolve }));
}

export function promptDialog(opts: PromptOptions): Promise<string | null> {
  return new Promise((resolve) => push({ id: ++nextId, kind: 'prompt', opts, resolve }));
}

export function alertDialog(opts: AlertOptions): Promise<void> {
  return new Promise((resolve) => push({ id: ++nextId, kind: 'alert', opts, resolve }));
}

export function DialogHost() {
  const current = useDialogs((s) => s.queue[0]);
  if (!current) return null;
  return <Dialog key={current.id} req={current} />;
}

function Dialog({ req }: { req: Request }) {
  const [value, setValue] = useState(req.kind === 'prompt' ? (req.opts.value ?? '') : '');
  const done = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const ok = useRef<HTMLButtonElement>(null);
  const danger = req.kind === 'confirm' && !!req.opts.danger;
  const save = req.kind === 'confirm' && !!req.opts.save;

  useEffect(() => {
    if (input.current) {
      input.current.focus();
      input.current.select();
    } else ok.current?.focus();
  }, []);

  const close = (yes: boolean) => {
    if (done.current) return;
    done.current = true;
    useDialogs.setState((s) => ({ queue: s.queue.filter((r) => r.id !== req.id) }));
    if (req.kind === 'confirm') req.resolve(yes);
    else if (req.kind === 'prompt') req.resolve(yes && value.trim() ? value.trim() : null);
    else req.resolve();
  };

  const { title, message } = req.opts;
  return (
    <div className="st-modal-back st-dialog-back" onPointerDown={() => close(false)}>
      <form
        className={`st-modal st-dialog ${danger ? 'danger' : ''}`}
        role="dialog"
        aria-labelledby="st-dialog-title"
        onPointerDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          close(true);
        }}
      >
        <header>
          <h2 id="st-dialog-title">{title}</h2>
          <button type="button" className="st-icon-btn ghost" aria-label={t('Close')} data-tip={t('Close')} onClick={() => close(false)}>
            <X size={16} />
          </button>
        </header>
        {(message || req.kind === 'prompt') && (
          <div className="st-modal-body">
        {message && <div className="st-dialog-message">{message}</div>}
        {req.kind === 'prompt' && (
          <label className="st-field">
            {req.opts.label && <span className="st-field-label">{req.opts.label}</span>}
            <input
              ref={input}
              type={req.opts.password ? 'password' : 'text'}
              value={value}
              placeholder={req.opts.placeholder}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => e.key !== 'Escape' && e.stopPropagation()}
            />
          </label>
        )}
          </div>
        )}
        <footer>
          {req.kind !== 'alert' && (
            <button type="button" className="st-btn" onClick={() => close(false)}>
              {(req.kind === 'confirm' && req.opts.cancel) || t('Cancel')}
            </button>
          )}
          <button ref={ok} type="submit" className={`st-btn ${danger ? 'danger-solid' : save ? 'save' : 'primary'}`}>
            {req.kind === 'alert' ? t('OK') : req.opts.confirm || t('Confirm')}
          </button>
        </footer>
      </form>
    </div>
  );
}
