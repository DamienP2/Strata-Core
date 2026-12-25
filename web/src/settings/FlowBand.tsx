// Un connecteur SDI en bandeau (Système › Cartes vidéo) : à gauche, son aperçu, son nom, son état et
// qui l'utilise ; à droite, son signal, puis Modifier. Un clic ouvre sa fenêtre. Et ce que partagent
// les fenêtres des flux (2110, SDI, NDI, IP, mires) : celle d'une destination (`BandModal`), son pied,
// l'état du graphe, l'interrupteur d'une source (`SourceSw`).
import { type KeyboardEvent, type MouseEvent, type ReactNode } from 'react';
import { Ellipsis, Pencil } from 'lucide-react';
import { ChangeTag, Dot, IconButton, Modal, confirmDialog, openContextMenu, t, Table, type MenuEntry } from '@strata/ui';
import { SourceSwitch, switchable, useSource } from './SourceIdentity';
import { LivePreview } from './live';
import { usePendingStore } from '../changes/store';
import { FlowState, useFlowNode, type FlowRef } from './flowState';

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

/** L'état d'un flux du graphe (`of`), le même que dans la liste et le Routage ; pas (encore) dans le
 * graphe (un nouveau flux) : celui de la page. */
export function GraphState({ of, tone, children }: { of?: FlowRef | null; tone?: Tone; children: ReactNode }) {
  const n = useFlowNode(of);
  return n ? <FlowState s={n.state} cause={n.cause} /> : <BandState tone={tone}>{children}</BandState>;
}

/** Supprimer `name` ? `links` : ce qui sera coupé. La suppression elle-même : deleteFlow.ts. */
export const askDelete = (name: string, links = '') => confirmDialog({ title: t('Delete {name}?', { name }), message: links || undefined, confirm: t('Delete'), cancel: t('Keep'), danger: true });

const stop = { onClick: (e: MouseEvent) => e.stopPropagation(), onKeyDown: (e: KeyboardEvent) => e.stopPropagation() };

export function Band({ pic, name, from, tone, state, use, lanes, on, dirty, src, dest, onOpen, onEdit }: {
  pic: ReactNode;
  name: ReactNode;
  /** Une ligne discrète à côté du nom (la carte). */
  from?: ReactNode;
  tone?: Tone;
  state: ReactNode;
  /** Ce qui l'alimente, ou qui l'utilise. */
  use?: ReactNode;
  lanes: ReactNode;
  on: boolean;
  /** Des changements attendent l'enregistrement : « Modifié ». */
  dirty?: boolean;
  /** Sa source (`stream-in/<id>`…) : son libellé, son logo ou ses limites changés la disent « Modifié ». */
  src?: string;
  /** Une destination (`sdi:<carte>/<n>`…) : son état est celui du graphe. */
  dest?: string;
  onOpen: () => void;
  /** Le crayon : sa fenêtre d'édition. */
  onEdit: () => void;
}) {
  const srcDirty = usePendingStore((st) => !!src && st.list.some((c) => c.key === src && (c.kind === 'source.meta' || c.kind === 'source.limits')));
  if (srcDirty) dirty = true;
  return (
    <div className={`core-band${on ? '' : ' off'}`} {...opener(onOpen)}>
      <div className="core-band-pic">{pic}</div>
      <div className="core-band-meta">
        <div className="core-band-title">
          <b>{name}</b>
          {dirty && <ChangeTag kind="changed" />}
          {from && <span className="core-band-from">{from}</span>}
        </div>
        <GraphState of={src ? { key: src } : dest ? { dest } : null} tone={tone}>
          {state}
        </GraphState>
        {use && <span className="core-band-use">{use}</span>}
      </div>
      <div className="core-lanes">{lanes}</div>
      <div className="core-band-act" {...stop}>
        <button type="button" className="st-icon-btn ghost" data-tip={t('Edit')} aria-label={t('Edit')} onClick={onEdit}>
          <Pencil size={15} />
        </button>
        <span className="core-band-nodel" />
        <span className="core-band-sw" />
      </div>
    </div>
  );
}

/** Une essence dans un bandeau : son nom, ce qu'elle est (en étiquettes : « 1080i50 · 2110-20 »),
 * puis ses adresses ; trois cellules de la grille des essences. */
export function Lane({ title, what, children }: { title: ReactNode; what?: ReactNode; children?: ReactNode }) {
  const chips = typeof what === 'string' ? what.split(' · ').filter((c) => c && c !== '—') : what ? [what] : [];
  return (
    <>
      <span className="core-lane-t">{title}</span>
      <span className="core-lane-chips">
        {chips.map((c, i) => (
          <span key={i} className="core-tchip">
            {c}
          </span>
        ))}
      </span>
      <span className="core-lane-addrs">{children}</span>
    </>
  );
}

/** Une adresse d'une essence, avec sa pastille. */
export function LaneAddr({ tone, children }: { tone?: Tone; children: ReactNode }) {
  return (
    <span className="core-lane-ip">
      <Dot tone={tone} />
      <span className="core-lane-v">{children}</span>
    </span>
  );
}

/** Le pied d'une fenêtre de flux, le même pour les entrées et les sorties : Supprimer (en texte
 * rouge) et les actions rares (⋯) à gauche ; Annuler et Enregistrer à droite (Fermer quand rien ne
 * s'y règle). */
export function FlowFooter({ onDelete, more, onCancel, save, valid = true, busy }: { onDelete?: () => void; more?: MenuEntry[]; onCancel: () => void; save: boolean; valid?: boolean; busy?: boolean }) {
  return (
    <>
      {onDelete && (
        <button type="button" className="st-btn danger" onClick={onDelete}>
          {t('Delete')}
        </button>
      )}
      {!!more?.length && <IconButton ghost size="md" tip={t('More')} icon={<Ellipsis size={16} />} onClick={(e) => openContextMenu(e, more)} />}
      <span className="core-grow" />
      {save ? (
        <>
          <button type="button" className="st-btn" onClick={onCancel}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !valid}>
            {t('Save')}
          </button>
        </>
      ) : (
        <button type="button" className="st-btn" onClick={onCancel}>
          {t('Close')}
        </button>
      )}
    </>
  );
}

/** La fenêtre d'une sortie : son nom, son état et son interrupteur en tête ; l'aperçu à gauche, ses
 * réglages à droite ; le pied de toutes les fenêtres de flux (`FlowFooter`). */
export function BandModal({ name, dest, tone, state, sw, media, below, children, onClose, onCancel, onDelete, more, onSave, valid = true }: {
  name: ReactNode;
  /** La destination (`2110:<groupe>`, `ndi:<id>`…) : son état est celui du graphe. */
  dest?: string;
  tone?: Tone;
  state: ReactNode;
  sw?: ReactNode;
  media: ReactNode;
  /** Sous l'aperçu : ce qu'on en lit. */
  below?: ReactNode;
  children: ReactNode;
  onClose: () => void;
  /** Fermée sans enregistrer (sinon `onClose`). */
  onCancel?: () => void;
  onDelete?: () => void;
  /** Les actions rares, dans le menu ⋯ du pied. */
  more?: MenuEntry[];
  /** Garde les réglages en attente (faux : rien n'est gardé, la fenêtre reste) ; rien : rien ne s'y règle. */
  onSave?: () => boolean | void;
  valid?: boolean;
}) {
  const cancel = onCancel ?? onClose;
  const save = () => {
    if (!valid || !onSave) return;
    if (onSave() !== false) onClose();
  };
  return (
    <Modal
      wide
      title={
        <span className="core-fm-head">
          <span className="core-fm-name">{name}</span>
          <GraphState of={dest ? { dest } : null} tone={tone}>
            {state}
          </GraphState>
          <span className="core-grow" />
          {sw}
        </span>
      }
      onClose={cancel}
      onSubmit={onSave ? save : undefined}
      footer={<FlowFooter onDelete={onDelete} more={more} onCancel={cancel} save={!!onSave} valid={valid} />}
    >
      <div className="core-fm">
        <div className="core-fm-left">
          <div className="core-fm-media">
            <LivePreview.Provider value>{media}</LivePreview.Provider>
          </div>
          {below}
        </div>
        <div className="core-fm-right core-fm-set">{children}</div>
      </div>
    </Modal>
  );
}

/** Le tableau des essences d'une fenêtre : une ligne par essence (son nom, ce qu'elle est), ses
 * adresses. */
export function EssenceTable({ heads, rows }: { heads: string[]; rows: { key: string; name: ReactNode; what?: ReactNode; cells: { tone?: Tone; text: ReactNode; note?: ReactNode }[] }[] }) {
  return (
    <Table className="core-fm-t">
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
    </Table>
  );
}

/** L'interrupteur d'une source du Core (sa clé) : active, elle est écrite en MXL et offerte aux
 * plugins. */
export function SourceSw({ k }: { k: string }) {
  const s = useSource(k);
  return s && switchable(s.key) ? <SourceSwitch s={s} /> : null;
}
