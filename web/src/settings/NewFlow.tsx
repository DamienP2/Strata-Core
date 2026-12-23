// Les fenêtres « Nouvelle entrée » et « Nouvelle sortie » des pages Flux : un libellé à gauche, le champ à droite, une ligne
// par réglage ; ce que le Core donne (une adresse, une clé, un lien) se copie.
import type { ReactNode } from 'react';
import { Copy } from 'lucide-react';
import { Modal, t, toast } from '@strata/ui';

export function NewFlowModal({ title, sub, icon, valid, action, busy, onClose, onCreate, children }: {
  title: string;
  /** Le type (2110, NDI, SRT…). */
  sub: string;
  icon: ReactNode;
  valid: boolean;
  /** Le bouton (sinon « Créer »). */
  action?: string;
  busy?: boolean;
  onClose: () => void;
  onCreate: () => void;
  children: ReactNode;
}) {
  return (
    <Modal
      wide
      title={
        <span className="fx-mh">
          <span className="ico">{icon}</span>
          {title}
          <span className="fx-mh-sub">{sub}</span>
        </span>
      }
      onClose={onClose}
      onSubmit={() => valid && !busy && onCreate()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!valid || busy}>
            {action ?? t('Create')}
          </button>
        </>
      }
    >
      <div className="fx-ed">{children}</div>
    </Modal>
  );
}

/** Une ligne : son libellé, puis le champ. */
export function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <>
      <span>{label}</span>
      <div className="fx-ed-v">{children}</div>
    </>
  );
}

/** Ce qui suit concerne autre chose (l'encodage d'une destination, les adresses). */
export function Sep() {
  return <div className="fx-sep" />;
}

/** Un nombre et son unité. */
export function Num({ value, onChange, unit, max, placeholder }: { value: number; onChange: (v: number) => void; unit?: string; max: number; placeholder?: string }) {
  return (
    <span className="fx-num">
      <input className="st-mono" inputMode="numeric" value={value ? String(value) : ''} placeholder={placeholder} onChange={(e) => onChange(Math.min(max, Number(e.target.value.replace(/\D/g, '')) || 0))} />
      {unit && <span className="fx-unit">{unit}</span>}
    </span>
  );
}

/** Une valeur donnée par le Core, à copier. */
export function CopyValue({ value }: { value: string }) {
  return (
    <span className="fx-copy">
      <input className="st-mono" value={value} readOnly onFocus={(e) => e.target.select()} />
      <button
        type="button"
        className="st-icon-btn"
        title={t('Copy')}
        aria-label={t('Copy')}
        onClick={() => {
          void navigator.clipboard?.writeText(value).then(
            () => toast(t('Copied')),
            () => {},
          );
        }}
      >
        <Copy size={14} />
      </button>
    </span>
  );
}
