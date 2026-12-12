// Les flux en bandeaux, les mêmes sur les pages Flux (2110, SDI, NDI, IP) : un bandeau par flux
// (aperçu, nom, état, ce qui l'alimente ou qui l'utilise, ses essences et leurs adresses,
// interrupteur) ; un clic ouvre sa fenêtre (aperçu à gauche, détails et essences à droite,
// Supprimer et Modifier en bas). Les sources ont leur interrupteur (`SourceSw`) et leur libellé,
// logo et plafonds (`IdentityButton`, puis `SourceModal`).
import type { KeyboardEvent, ReactNode } from 'react';
import { Dot, Modal, t } from '@strata/ui';
import { SourceSwitch, switchable, useSource } from './SourceIdentity';

type Tone = 'ok' | 'warn' | 'bad';

export function Bands({ children }: { children: ReactNode }) {
  return <div className="core-bands">{children}</div>;
}

/** Ouvre au clic, à Entrée ou Espace (pas depuis un contrôle du bandeau). */
function opener(onOpen: () => void) {
  return {
    role: 'button',
    tabIndex: 0,
    onClick: onOpen,
    onKeyDown: (e: KeyboardEvent) => {
      if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault();
        onOpen();
      }
    },
  };
}

/** L'état d'un flux : sa pastille et ce qu'elle dit. */
export function BandState({ tone, children }: { tone?: Tone; children: ReactNode }) {
  return (
    <span className="core-band-state">
      <Dot tone={tone} />
      {children}
    </span>
  );
}

export function Band({ pic, name, from, tone, state, use, lanes, on, sw, onOpen }: {
  pic: ReactNode;
  name: ReactNode;
  /** Une ligne discrète sous le nom (format reçu, machine). */
  from?: ReactNode;
  tone?: Tone;
  state: ReactNode;
  /** Ce qui l'alimente, ou qui l'utilise. */
  use?: ReactNode;
  lanes: ReactNode;
  on: boolean;
  /** Son interrupteur (rien : aucun). */
  sw?: ReactNode;
  onOpen: () => void;
}) {
  return (
    <div className={on ? 'core-band' : 'core-band off'} {...opener(onOpen)}>
      <div className="core-band-pic">{pic}</div>
      <div className="core-band-meta">
        <b>{name}</b>
        {from && <span className="core-band-from">{from}</span>}
        <BandState tone={tone}>{state}</BandState>
        {use && <span className="core-band-use">{use}</span>}
      </div>
      <div className="core-lanes">{lanes}</div>
      <span className="core-band-sw" onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
        {sw}
      </span>
    </div>
  );
}

/** Une essence dans un bandeau : son nom, ce qu'elle est, puis ses adresses. */
export function Lane({ title, what, children }: { title: ReactNode; what?: ReactNode; children?: ReactNode }) {
  return (
    <div className="core-lane">
      <div className="core-lane-t">
        {title}
        {what && <small>{what}</small>}
      </div>
      {children}
    </div>
  );
}

/** Une adresse d'une essence, avec sa pastille (et la lettre de son réseau). */
export function LaneAddr({ tone, letter, title, children }: { tone?: Tone; letter?: ReactNode; title?: string; children: ReactNode }) {
  return (
    <div className="core-lane-ip" title={title}>
      {letter}
      <Dot tone={tone} />
      <span className="core-lane-v">{children}</span>
    </div>
  );
}

/** La fenêtre d'un flux : son nom, son état et son interrupteur en tête ; l'aperçu à gauche, le reste
 * à droite ; en bas, Supprimer à gauche et les autres actions à droite. */
export function BandModal({ name, tone, state, sw, media, below, children, onClose, onDelete, actions }: {
  name: ReactNode;
  tone?: Tone;
  state: ReactNode;
  sw?: ReactNode;
  media: ReactNode;
  /** Sous l'aperçu (le choix du son montré). */
  below?: ReactNode;
  children: ReactNode;
  onClose: () => void;
  onDelete?: () => void;
  actions?: ReactNode;
}) {
  return (
    <Modal
      wide
      title={
        <span className="core-fm-head">
          <span className="core-fm-name">{name}</span>
          <BandState tone={tone}>{state}</BandState>
          <span className="core-grow" />
          {sw}
        </span>
      }
      onClose={onClose}
      footer={
        onDelete || actions ? (
          <>
            {onDelete && (
              <button type="button" className="st-btn" onClick={onDelete}>
                {t('Delete')}
              </button>
            )}
            <span className="core-grow" />
            {actions}
          </>
        ) : undefined
      }
    >
      <div className="core-fm">
        <div className="core-fm-left">
          <div className="core-fm-media">{media}</div>
          {below}
        </div>
        <div className="core-fm-right">{children}</div>
      </div>
    </Modal>
  );
}

/** Le tableau des essences d'une fenêtre : une ligne par essence (son nom, ce qu'elle est), ses
 * adresses. */
export function EssenceTable({ heads, rows }: { heads: string[]; rows: { key: string; name: ReactNode; what?: ReactNode; cells: { tone?: Tone; text: ReactNode; note?: ReactNode }[] }[] }) {
  return (
    <table className="core-fm-t">
      <thead>
        <tr>
          <th>{t('Essence')}</th>
          {heads.map((h) => (
            <th key={h}>{h}</th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.key}>
            <td>
              <b>{r.name}</b>
              {r.what && <small>{r.what}</small>}
            </td>
            {r.cells.map((c, i) => (
              <td key={i}>
                <span className="core-fm-ip">
                  <Dot tone={c.tone} />
                  <span className="core-lane-v">{c.text}</span>
                </span>
                {c.note && <small>{c.note}</small>}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** L'interrupteur d'une source du Core (sa clé) : active, elle est écrite en MXL et offerte aux
 * plugins. */
export function SourceSw({ k }: { k: string }) {
  const s = useSource(k);
  return s && switchable(s.key) ? <SourceSwitch s={s} /> : null;
}

/** Le nom d'une source : son libellé s'il y en a un. */
export function useSourceName(k: string, name: string): string {
  const s = useSource(k);
  return s && s.label && s.label !== s.name ? s.label : name;
}

/** Le bouton « Libellé, logo et plafonds » d'une source (la page ouvre sa fenêtre). */
export function IdentityButton({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className="st-btn" onClick={onClick}>
      {t('Label, logo and limits')}
    </button>
  );
}
