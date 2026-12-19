// Les flux en bandeaux, les mêmes sur les pages Flux (2110, SDI, NDI, IP, mires) : un bandeau par
// flux (maquette : docs/maquettes/cartes.html) ; à gauche, son aperçu, son nom, son état et qui
// l'utilise ; à droite, ses essences en petites étiquettes (et leurs adresses), puis Modifier,
// Supprimer et son interrupteur. Supprimer est confirmé, puis attend l'enregistrement (en haut) : le
// bandeau reste, barré, avec Rétablir. Un clic ouvre sa fenêtre : celle d'une source
// (SourceWindow.tsx), ou celle d'une destination (`BandModal`). Les sources ont leur interrupteur
// (`SourceSw`).
import { useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from 'react';
import { Ellipsis, Pencil, Trash2, Undo2 } from 'lucide-react';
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

/** Les objets montrés (`view` : le serveur et les changements en attente), et ceux que ces
 * changements suppriment (encore sur le serveur : `gone`), chacun à sa place. */
export function withGone<T>(server: T[], view: T[], id: (x: T) => string): { x: T; gone: boolean }[] {
  const shown = new Map(view.map((v) => [id(v), v]));
  const known = new Set(server.map(id));
  return [...server.map((x) => ({ x: shown.get(id(x)) ?? x, gone: !shown.has(id(x)) })), ...view.filter((v) => !known.has(id(v))).map((x) => ({ x, gone: false }))];
}

/** Supprimer `name` ? (confirmé ; le flux attend ensuite l'enregistrement). */
export const askDelete = (name: string) => confirmDialog({ title: t('Delete {name}?', { name }), confirm: t('Delete'), cancel: t('Keep'), danger: true });

const stop = { onClick: (e: MouseEvent) => e.stopPropagation(), onKeyDown: (e: KeyboardEvent) => e.stopPropagation() };

export function Band({ pic, name, from, tone, state, use, lanes, on, sw, dirty, fresh, src, dest, onOpen, onEdit, onDelete, gone, onRestore }: {
  pic: ReactNode;
  name: ReactNode;
  /** Une ligne discrète à côté du nom (format reçu, machine). */
  from?: ReactNode;
  tone?: Tone;
  state: ReactNode;
  /** Ce qui l'alimente, ou qui l'utilise. */
  use?: ReactNode;
  lanes: ReactNode;
  on: boolean;
  /** Son interrupteur (rien : aucun). */
  sw?: ReactNode;
  /** Des changements attendent l'enregistrement : « Modifié ». */
  dirty?: boolean;
  /** Créé, pas encore enregistré : « Nouveau » (contour en tirets). */
  fresh?: boolean;
  /** Sa source (`stream-in/<id>`…) : son libellé, son logo ou ses limites changés la disent « Modifié ». */
  src?: string;
  /** Une destination (`sdi:<carte>/<n>`…) : son état est celui du graphe. */
  dest?: string;
  onOpen: () => void;
  /** Le crayon : sa fenêtre d'édition (sinon `onOpen`). */
  onEdit?: () => void;
  /** Le supprimer (en attente) ; rien : il ne se supprime pas (une entrée SDI). */
  onDelete?: () => void;
  /** Supprimé, en attente de l'enregistrement : barré, avec Rétablir. */
  gone?: boolean;
  onRestore?: () => void;
}) {
  const title = useRef<HTMLElement>(null);
  const srcDirty = usePendingStore((st) => !!src && st.list.some((c) => c.key === src && (c.kind === 'source.meta' || c.kind === 'source.limits')));
  if (srcDirty) dirty = true;
  const remove = async () => {
    // Son nom tel qu'affiché (sans les initiales de son logo).
    const shown = (title.current?.querySelector('.core-band-name > span:last-child') ?? title.current)?.textContent?.trim();
    if (onDelete && (await askDelete(shown || t('this flow')))) onDelete();
  };
  return (
    <div className={`core-band${on ? '' : ' off'}${fresh && !gone ? ' core-new' : ''}${gone ? ' gone' : ''}`} {...(gone ? {} : opener(onOpen))}>
      <div className="core-band-pic">{pic}</div>
      <div className="core-band-meta">
        <div className="core-band-title">
          <b ref={title}>{name}</b>
          {!gone && (fresh || dirty) && <ChangeTag kind={fresh ? 'new' : 'changed'} />}
          {from && <span className="core-band-from">{from}</span>}
        </div>
        {gone ? (
          <BandState>{t('Deleted')}</BandState>
        ) : (
          <GraphState of={src ? { key: src } : dest ? { dest } : null} tone={tone}>
            {state}
          </GraphState>
        )}
        {use && <span className="core-band-use">{use}</span>}
      </div>
      <div className="core-lanes">{lanes}</div>
      <div className="core-band-act" {...stop}>
        {gone ? (
          <button type="button" className="st-btn small" onClick={onRestore}>
            <Undo2 size={13} /> {t('Undo')}
          </button>
        ) : (
          <>
            <button type="button" className="st-icon-btn ghost" data-tip={t('Edit')} aria-label={t('Edit')} onClick={onEdit ?? onOpen}>
              <Pencil size={15} />
            </button>
            {onDelete ? (
              <button type="button" className="st-icon-btn ghost" data-tip={t('Delete')} aria-label={t('Delete')} onClick={() => void remove()}>
                <Trash2 size={15} />
              </button>
            ) : (
              <span className="core-band-nodel" />
            )}
            <span className="core-band-sw">{sw}</span>
          </>
        )}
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

/** Une adresse d'une essence, avec sa pastille (et la lettre de son réseau). */
export function LaneAddr({ tone, letter, title, children }: { tone?: Tone; letter?: ReactNode; title?: string; children: ReactNode }) {
  return (
    <span className="core-lane-ip" title={title}>
      {letter}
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
      footer={<FlowFooter onDelete={onDelete && (() => void askDelete(typeof name === 'string' ? name : t('this flow')).then((ok) => ok && onDelete()))} more={more} onCancel={cancel} save={!!onSave} valid={valid} />}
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
