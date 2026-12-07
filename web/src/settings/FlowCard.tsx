// La carte d'un flux, la même sur toutes les pages Flux (2110, SDI, NDI, IP, Mire), sources comme
// destinations : en tête le logo (ou l'envoi), le nom et l'interrupteur ; l'aperçu et son état ; ce
// qui le décrit ; en pied son adresse et ses actions. Large (2110) : l'aperçu à gauche, le tableau
// de ses essences à droite.
import { useEffect, useState, type ReactNode } from 'react';
import { Send, SlidersHorizontal } from 'lucide-react';
import { Dot, t } from '@strata/ui';
import { SourceLogo, SourceModal, SourceSwitch, switchable, useSource } from './SourceIdentity';
import { Preview } from './hardware/Inputs';
import { api } from '../api';
import { appIcon, plainName } from '../icons';

/** La grille des cartes : 4 de front (2 pour les larges), moins quand la place manque. */
export function FlowGrid({ children, wide }: { children: ReactNode; wide?: boolean }) {
  return <div className={wide ? 'core-fgrid wide' : 'core-fgrid'}>{children}</div>;
}

/** L'état d'un flux, sur son aperçu : une pastille de couleur et ce qu'elle dit. */
export function FlowState({ tone, title, children }: { tone?: 'ok' | 'warn' | 'bad'; title?: string; children: ReactNode }) {
  return (
    <span className="core-fstate" title={title}>
      <Dot tone={tone} />
      {children}
    </span>
  );
}

export function FlowCard({
  pic,
  state,
  source,
  name,
  out,
  icon,
  aside,
  meta,
  toggle,
  error,
  children,
  table,
  address,
  plain,
  actions,
  dim,
}: {
  pic: ReactNode;
  /** L'état (`FlowState`), posé sur l'aperçu. */
  state?: ReactNode;
  /** La clé de la source : son logo, son libellé, son interrupteur et ses réglages. */
  source?: string;
  name: ReactNode;
  /** Une destination : l'icône de l'envoi en tête. */
  out?: boolean;
  /** Ce qui précède le nom (sinon le logo de la source, ses initiales, ou l'envoi). */
  icon?: ReactNode;
  /** Un résumé discret en tête, avant l'interrupteur. */
  aside?: ReactNode;
  /** Une ligne discrète en haut du corps (format, protocole). */
  meta?: ReactNode;
  /** L'interrupteur du flux ; `false` : aucun (sinon celui de la source, s'il y en a une). */
  toggle?: ReactNode | false;
  error?: ReactNode;
  children?: ReactNode;
  /** Une carte large : ce tableau à droite, l'aperçu et le reste à gauche. */
  table?: ReactNode;
  address?: ReactNode;
  /** L'adresse est un texte (pas une URL) : sans chasse fixe. */
  plain?: boolean;
  actions?: ReactNode;
  dim?: boolean;
}) {
  const s = useSource(source ?? '');
  const [editing, setEditing] = useState(false);
  const label = s && s.label !== s.name ? s.label : null;
  const sw = toggle === false ? null : toggle ?? (s && switchable(s.key) ? <SourceSwitch s={s} /> : null);
  const off = dim ?? (s ? !s.enabled : false);
  const title = label ?? name;
  const lead = icon ?? (out ? <Send size={15} className="core-fc-send" /> : <SourceLogo s={{ label: typeof title === 'string' ? title : '', logo: s?.logo }} size={22} />);
  const picture = (
    <div className="core-fc-pic">
      {pic}
      {state && <span className="core-fc-state">{state}</span>}
    </div>
  );
  const body = (
    <>
      {meta && <div className="core-fc-meta">{meta}</div>}
      {error && <div className="core-warn core-fc-err">{error}</div>}
      {children}
    </>
  );
  return (
    <article className={`st-card core-fc${off ? ' off' : ''}${table ? ' w2' : ''}`}>
      <header>
        {lead}
        <h2 title={label ? String(s?.name ?? '') : undefined}>{title}</h2>
        <div className="st-spacer" />
        {aside && <span className="core-fc-aside">{aside}</span>}
        {sw}
      </header>
      {table ? (
        <div className="core-fc-w2">
          <div className="core-fc-left">
            {picture}
            {body}
          </div>
          <div className="core-fc-table">{table}</div>
        </div>
      ) : (
        <>
          {picture}
          <div className="core-fc-body">{body}</div>
        </>
      )}
      {(address || actions || s) && (
        <footer className="core-fc-foot">
          <span className={plain ? 'core-fc-addr plain' : 'core-fc-addr'}>{address}</span>
          {s && (
            <button type="button" className="st-icon-btn ghost" title={t('Label, logo and limits')} aria-label={t('Label, logo and limits')} onClick={() => setEditing(true)}>
              <SlidersHorizontal size={14} />
            </button>
          )}
          {actions}
        </footer>
      )}
      {editing && s && <SourceModal s={s} onClose={() => setEditing(false)} />}
    </article>
  );
}

/** Une ligne d'information dans la carte : un intitulé discret, puis la valeur. `stack` : la valeur
 * sous l'intitulé (colonne étroite). */
export function FlowLine({ label, children, stack }: { label: string; children: ReactNode; stack?: boolean }) {
  return (
    <div className={stack ? 'core-fline stack' : 'core-fline'}>
      <span>{label}</span>
      <span>{children}</span>
    </div>
  );
}

// Les plugins installés (leur icône), lus une fois pour toutes les cartes.
let apps: Map<string, { name: string; icon: string }> | null = null;
let appsLoading: Promise<void> | null = null;

function useAppsIcons() {
  const [, tick] = useState(0);
  useEffect(() => {
    if (apps) return;
    appsLoading ??= api<{ apps: { id: string; name: string; icon: string }[] }>('GET', '/api/apps')
      .then((r) => {
        apps = new Map(r.apps.map((a) => [a.id, { name: a.name, icon: a.icon }]));
      })
      .catch(() => {
        appsLoading = null;
      });
    let gone = false;
    void appsLoading.then(() => !gone && tick((n) => n + 1));
    return () => {
      gone = true;
    };
  }, []);
  return apps;
}

/** Des plugins par leur identifiant (et le nom donné, s'il y en a un) : leur icône et leur nom. */
export function Plugins({ list, none }: { list: { id: string; name?: string | null }[]; none?: ReactNode }) {
  const known = useAppsIcons();
  const seen = new Set<string>();
  const items = list.filter((x) => !seen.has(x.id || x.name || '') && seen.add(x.id || x.name || ''));
  if (!items.length) return <span className="core-fc-none">{none ?? t('No plugin')}</span>;
  return (
    <span className="core-fc-plugins">
      {items.map((x) => {
        // Sans identifiant : retrouvé par son nom.
        const a = known?.get(x.id) ?? (x.name ? [...(known?.values() ?? [])].find((v) => plainName(v.name) === plainName(x.name!)) : undefined);
        const Icon = appIcon(a?.icon ?? '');
        return (
          <span key={x.id || x.name} className="core-fc-plugin">
            <span className="core-room-logo">
              <Icon size={14} />
            </span>
            {plainName(x.name || a?.name || x.id)}
          </span>
        );
      })}
    </span>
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
