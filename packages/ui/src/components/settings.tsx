/* Cartes de réglages, champs, et la barre d'enregistrement. Repris de settings/ui.tsx (LiveCut). */
import { useEffect, useRef, type ReactNode } from 'react';
import { RotateCcw, RotateCw, Save } from 'lucide-react';
import { t } from '../i18n';
import { confirmDialog } from './dialogs';

/** Une carte (D : en-tête teinté de 44 px, icône en 16, titre, actions à droite). `flush` : le contenu sans marge (un tableau). */
export function Card({ icon, title, children, actions, className, flush }: { icon?: ReactNode; title: ReactNode; children?: ReactNode; actions?: ReactNode; className?: string; flush?: boolean }) {
  return (
    <section className={className ? `st-card ${className}` : 'st-card'}>
      <header>
        {icon}
        <h2>{title}</h2>
        {actions}
      </header>
      {children ? <div className={flush ? 'st-card-body flush' : 'st-card-body'}>{children}</div> : null}
    </section>
  );
}

/**
 * Un champ avec son libellé. `group` : un <div> au lieu d'un <label> (plusieurs boutons dedans, comme
 * un Segmented, ou un interrupteur). `hint` : une ligne dessous.
 */
export function Field({ label, children, hint, error, group, className, changed }: { label: ReactNode; children: ReactNode; hint?: ReactNode; error?: ReactNode; group?: boolean; className?: string; changed?: FieldChange }) {
  const body = (
    <>
      <span className="st-field-label">{label}</span>
      {children}
      {error ? <span className="st-field-error">{error}</span> : hint && <span className="st-field-hint">{hint}</span>}
      {changed && <Was {...changed} />}
    </>
  );
  const cls = ['st-field', className, changed && 'st-changed'].filter(Boolean).join(' ');
  return group ? <div className={cls}>{body}</div> : <label className={cls}>{body}</label>;
}

/** Un champ changé, pas encore enregistré : sa valeur d'avant, et ↺ pour la remettre. */
export interface FieldChange {
  old: ReactNode;
  revert: () => void;
}

/** « avant : ~~old~~ ↺ », sous un champ changé. */
export function Was({ old, revert }: FieldChange) {
  return (
    <span className="st-was">
      {t('before')} : <s>{old}</s>
      <button
        type="button"
        className="st-was-undo"
        data-tip={t('Undo')}
        aria-label={t('Undo')}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          revert();
        }}
      >
        <RotateCcw size={12} />
      </button>
    </span>
  );
}

/** « Modifié » (un champ changé) ou « Nouveau » (créé), pas encore enregistré. */
export function ChangeTag({ kind }: { kind: 'changed' | 'new' }) {
  return <span className="st-chtag">{kind === 'new' ? t('New') : t('Modified')}</span>;
}

/** Une grille de champs : 3 colonnes, ou 2 avec `two` ; une seule sur écran étroit. */
export function FieldGrid({ two, children }: { two?: boolean; children: ReactNode }) {
  return <div className={two ? 'st-grid two' : 'st-grid'}>{children}</div>;
}

// ---------------------------------------------------------------- quitter une page modifiée

type Guard = (to?: string) => Promise<boolean>;
let guard: Guard | null = null;

/**
 * Le routeur de l'appli l'appelle avant de changer de page (`to` : l'adresse visée) : vrai si on
 * peut partir (rien de modifié, ou l'utilisateur a choisi d'abandonner).
 */
export async function canLeave(to?: string): Promise<boolean> {
  return guard ? guard(to) : true;
}

export interface LeaveOptions {
  /** Les pages où les changements suivent (des réglages partagés par plusieurs pages) : on y va sans question. */
  keeps?: (to: string) => boolean;
  /** Les changements abandonnés en quittant la page : à remettre comme enregistrés. */
  onDiscard?: () => void;
}

/** Demande avant de quitter la page tant que `dirty` (changement de page, fermeture de l'onglet). */
export function useLeaveGuard(dirty: boolean, opts?: LeaveOptions) {
  const options = useRef(opts);
  useEffect(() => {
    options.current = opts;
  });
  useEffect(() => {
    if (!dirty) return;
    const ask: Guard = async (to) => {
      const o = options.current;
      if (to !== undefined && o?.keeps?.(to)) return true;
      const ok = await confirmDialog({ title: t('Discard the changes?'), confirm: t('Discard'), danger: true });
      if (ok) o?.onDiscard?.();
      return ok;
    };
    guard = ask;
    const unload = (e: BeforeUnloadEvent) => e.preventDefault();
    addEventListener('beforeunload', unload);
    return () => {
      if (guard === ask) guard = null;
      removeEventListener('beforeunload', unload);
    };
  }, [dirty]);
}

/**
 * Monte du bas de l'écran tant que la copie locale diffère des réglages enregistrés. Une seule par
 * page. `error` : l'envoi a échoué (la barre reste et le dit). `conflict` : un autre a changé les
 * mêmes réglages entre-temps ; `onReload` les relit (les changements faits ici sur d'autres champs
 * restent).
 */
export function SaveBar({
  dirty,
  saving,
  onSave,
  onDiscard,
  leave,
  error,
  conflict,
  onReload,
}: {
  dirty: boolean;
  saving: boolean;
  onSave: () => void;
  onDiscard: () => void;
  leave?: LeaveOptions;
  error?: string | null;
  conflict?: boolean;
  onReload?: () => void;
}) {
  useLeaveGuard(dirty, leave);
  const show = dirty || !!conflict;
  return (
    <div className={`st-save-bar ${show ? 'show' : ''}${error || conflict ? ' error' : ''}`} aria-hidden={!show} role={error || conflict ? 'alert' : undefined}>
      <span>{conflict ? t('Changed elsewhere.') : error ? error : t('Some changes are not saved.')}</span>
      <div className="st-spacer" />
      <button type="button" className="st-btn ghost" disabled={saving} onClick={onDiscard} tabIndex={show ? 0 : -1}>
        {t('Discard')}
      </button>
      {conflict && onReload ? (
        <button type="button" className="st-btn primary" disabled={saving} onClick={onReload} tabIndex={show ? 0 : -1}>
          <RotateCw size={14} /> {t('Reload')}
        </button>
      ) : (
        <button type="button" className="st-btn save" disabled={saving} onClick={onSave} tabIndex={show ? 0 : -1}>
          <Save size={14} /> {saving ? t('Applying…') : t('Save and apply')}
        </button>
      )}
    </div>
  );
}
