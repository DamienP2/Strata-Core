// La carte d'un flux, la même sur toutes les pages Flux (2110, SDI, NDI, IP, Mire), sources comme
// destinations : l'aperçu et son état, le nom (ou le libellé donné à la source) et l'interrupteur,
// ce qui le décrit, puis son adresse et ses actions.
import { useState, type ReactNode } from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { t } from '@strata/ui';
import { SourceLogo, SourceModal, SourceSwitch, switchable, useSource } from './SourceIdentity';
import { Preview } from './hardware/Inputs';

export function FlowGrid({ children, wide }: { children: ReactNode; wide?: boolean }) {
  return <div className={wide ? 'core-flows wide' : 'core-flows'}>{children}</div>;
}

export function FlowCard({
  pic,
  state,
  source,
  name,
  meta,
  toggle,
  error,
  children,
  address,
  actions,
  dim,
}: {
  pic: ReactNode;
  /** L'état, posé sur l'aperçu. */
  state?: ReactNode;
  /** La clé de la source : son logo, son libellé, son interrupteur et ses réglages. */
  source?: string;
  name: ReactNode;
  meta?: ReactNode;
  /** L'interrupteur du flux ; `false` : aucun (sinon celui de la source, s'il y en a une). */
  toggle?: ReactNode | false;
  error?: ReactNode;
  children?: ReactNode;
  address?: ReactNode;
  actions?: ReactNode;
  dim?: boolean;
}) {
  const s = useSource(source ?? '');
  const [editing, setEditing] = useState(false);
  const label = s && s.label !== s.name ? s.label : null;
  const sw = toggle === false ? null : toggle ?? (s && switchable(s.key) ? <SourceSwitch s={s} /> : null);
  const off = dim ?? (s ? !s.enabled : false);
  return (
    <article className={off ? 'core-fcard off' : 'core-fcard'}>
      <div className="core-flow-pic">
        {pic}
        {state && <span className="core-flow-state">{state}</span>}
      </div>
      <div className="core-flow-body">
        <div className="core-flow-head">
          {s && <SourceLogo s={s} size={30} />}
          <div className="core-flow-name">
            <strong title={label ? String(s?.name ?? '') : undefined}>{label ?? name}</strong>
            {meta && <span>{meta}</span>}
          </div>
          {sw}
        </div>
        {error && <div className="core-warn core-flow-err">{error}</div>}
        {children}
      </div>
      {(address || actions || s) && (
        <div className="core-flow-foot">
          <span className="core-flow-addr">{address}</span>
          <span className="core-flow-actions">
            {s && (
              <button type="button" className="st-icon-btn ghost" title={t('Label, logo and limits')} aria-label={t('Label, logo and limits')} onClick={() => setEditing(true)}>
                <SlidersHorizontal size={14} />
              </button>
            )}
            {actions}
          </span>
        </div>
      )}
      {editing && s && <SourceModal s={s} onClose={() => setEditing(false)} />}
    </article>
  );
}

/** Une ligne d'information dans la carte : un intitulé discret, puis la valeur. */
export function FlowLine({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="core-flow-line">
      <span>{label}</span>
      <span>{children}</span>
    </div>
  );
}

/** Le corps de la fenêtre d'un flux : le formulaire à gauche, l'aperçu à droite. */
export function FlowEdit({ preview, children }: { preview: ReactNode; children: ReactNode }) {
  return (
    <div className="core-flow-edit">
      <div className="core-flow-form">{children}</div>
      <aside className="core-flow-preview" aria-label={t('Preview')}>
        {preview}
      </aside>
    </div>
  );
}

/** L'en-tête de l'aperçu d'une fenêtre : ce qu'on voit, et une action (relire). */
export function PreviewHead({ children, actions }: { children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="core-flow-preview-head">
      <span>{children}</span>
      <span className="core-grow" />
      {actions}
    </div>
  );
}

/** L'aperçu d'une source du serveur (la fenêtre d'une destination : ce qui partira). */
export function SourcePreview({ source, none }: { source: string; none?: string }) {
  const s = useSource(source);
  return (
    <>
      <PreviewHead>{source ? (s?.label ?? source) : (none ?? t('Choose a source'))}</PreviewHead>
      <Preview src={`/api/sources/preview.jpg?source=${encodeURIComponent(source)}`} on={!!source && s?.enabled !== false} empty={!source ? '—' : s && !s.enabled ? t('Source off') : t('No picture')} />
    </>
  );
}
