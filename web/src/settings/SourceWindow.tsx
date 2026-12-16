// La fenêtre d'une source, la même pour tous les types (2110, SDI, NDI, IP, mire) : en tête son
// logo, son nom, son type, son état et son interrupteur ; à gauche l'aperçu en direct et ce qu'on en
// lit ; à droite son libellé et son logo, puis les réglages de son type, puis ses limites (IP, NDI) ;
// en bas Supprimer, Annuler et Enregistrer (qui applique tout). Chaque page donne l'aperçu, les
// infos et les champs de son type.
import { useEffect, useState, type ReactNode } from 'react';
import { ImagePlus, X } from 'lucide-react';
import { Dropdown, Field, FieldGrid, Modal, Segmented, confirmDialog, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { BandState, SourceSw } from './FlowBand';
import { NO_LIMITS, SourceLogo, refreshSources, shrink, useSource, type Limits } from './SourceIdentity';
import { LivePreview } from './live';

type Tone = 'ok' | 'warn' | 'bad';

/** Le nom d'une source dans son bandeau : son logo et son libellé (sinon `name`). */
export function SourceName({ k, name }: { k: string; name: string }) {
  const s = useSource(k);
  const label = s && s.label && s.label !== s.name ? s.label : name;
  return (
    <span className="core-band-name">
      <SourceLogo s={{ label, logo: s?.logo }} size={18} />
      <span>{label}</span>
    </span>
  );
}

const HEIGHTS = [0, 2160, 1080, 720, 540, 360];
const RATES = [0, 60, 50, 30, 25];

export function SourceWindow({
  k,
  name,
  tag,
  tone,
  state,
  sw,
  media,
  info,
  limits: capped,
  valid = true,
  children,
  actions,
  deleteMessage,
  onSave,
  onDelete,
  onCancel,
  onClose,
}: {
  /** La clé de la source (`stream-in/<id>`…) : son libellé, son logo, ses limites. */
  k: string;
  /** Son nom d'origine. */
  name: string;
  /** Son type : « 2110 », « SDI », « IP · SRT »… */
  tag: string;
  tone?: Tone;
  state: ReactNode;
  /** Son interrupteur (sinon celui de la source, s'il y en a un). */
  sw?: ReactNode;
  /** L'aperçu (et ses vumètres). */
  media: ReactNode;
  /** Sous l'aperçu : ce qu'on en lit. */
  info?: ReactNode;
  /** Ses limites : celles d'un flux IP (décodage) ou d'une source NDI. */
  limits?: 'stream' | 'ndi';
  valid?: boolean;
  /** Les réglages de son type. */
  children?: ReactNode;
  /** Des actions rares, discrètes, à côté de Supprimer. */
  actions?: ReactNode;
  deleteMessage?: string;
  /** Enregistre les réglages du type (avant le libellé et le logo) ; `false` : rien de plus. */
  onSave?: () => Promise<boolean | void>;
  /** Supprime la source (après confirmation). */
  onDelete?: () => Promise<unknown> | void;
  /** Fermée sans enregistrer (sinon `onClose`). */
  onCancel?: () => void;
  onClose: () => void;
}) {
  const s = useSource(k);
  // Le libellé et le logo, pris de la source dès qu'elle est lue (`base` : ce qui est enregistré).
  const [base, setBase] = useState<{ label: string; logo: string } | null>(null);
  const [label, setLabel] = useState('');
  const [logo, setLogo] = useState('');
  useEffect(() => {
    if (base || !s) return;
    const b = { label: s.label === s.name ? '' : s.label, logo: s.logo ?? '' };
    setBase(b);
    setLabel(b.label);
    setLogo(b.logo);
  }, [s, base]);
  const [lim, setLim] = useState<Limits | null>(null);
  const [lim0, setLim0] = useState<Limits | null>(null);
  useEffect(() => {
    if (!capped) return;
    api<{ sources: { key: string; limits: Limits }[] }>('GET', '/api/sources/usage')
      .then((r) => ({ ...NO_LIMITS, ...(r.sources.find((x) => x.key === k)?.limits ?? {}) }))
      .catch(() => ({ ...NO_LIMITS }))
      .then((l) => {
        setLim(l);
        setLim0(l);
      });
  }, [k, capped]);
  const [busy, setBusy] = useState(false);
  const shown = label.trim() || name;
  const cancel = onCancel ?? onClose;
  const pick = async (f: File | undefined) => {
    if (!f) return;
    try {
      setLogo(await shrink(f));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const save = async () => {
    if (busy || !valid) return;
    setBusy(true);
    try {
      if ((await onSave?.()) === false) return;
      const b = base ?? { label: '', logo: '' };
      if (label.trim() !== b.label || logo !== b.logo) await api('PUT', '/api/sources/meta', { key: k, label: label.trim(), logo });
      if (capped && lim && JSON.stringify(lim) !== JSON.stringify(lim0)) await api('PUT', '/api/sources/limits', { key: k, limits: lim });
      await refreshSources();
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    if (!onDelete || !(await confirmDialog({ title: t('Delete {name}?', { name: shown }), message: deleteMessage, confirm: t('Delete'), danger: true }))) return;
    try {
      await onDelete();
      await refreshSources();
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const setL = (key: keyof Limits, v: string | number) => setLim((x) => (x ? { ...x, [key]: v } : x));
  const stream = capped === 'stream';
  return (
    <Modal
      wide
      title={
        <span className="core-fm-head">
          <SourceLogo s={{ label: shown, logo }} size={30} />
          <span className="core-fm-name">{shown}</span>
          <span className="core-so-tag">{tag}</span>
          <BandState tone={tone}>{state}</BandState>
          <span className="core-grow" />
          {sw ?? <SourceSw k={k} />}
        </span>
      }
      onClose={cancel}
      onSubmit={() => void save()}
      footer={
        <>
          {onDelete && (
            <button type="button" className="st-btn" onClick={() => void remove()}>
              {t('Delete')}
            </button>
          )}
          {actions}
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={cancel}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !valid}>
            {t('Save')}
          </button>
        </>
      }
    >
      <div className="core-fm">
        <div className="core-fm-left">
          <div className="core-fm-media">
            <LivePreview.Provider value>{media}</LivePreview.Provider>
          </div>
          {info}
        </div>
        <div className="core-fm-right core-fm-set">
          <FieldGrid two>
            <Field label={t('Label')}>
              <input value={label} maxLength={80} placeholder={name} onChange={(e) => setLabel(e.target.value)} />
            </Field>
            <Field group label={t('Logo')}>
              <div className="st-row core-src-logo-pick">
                <SourceLogo s={{ label: shown, logo }} size={32} />
                <label className="st-btn small">
                  <ImagePlus size={14} /> {logo ? t('Change…') : t('Choose…')}
                  <input type="file" accept="image/png,image/jpeg,image/webp,image/svg+xml" hidden onChange={(e) => void pick(e.target.files?.[0])} />
                </label>
                {logo && (
                  <button type="button" className="st-icon-btn ghost" title={t('Remove')} aria-label={t('Remove')} onClick={() => setLogo('')}>
                    <X size={14} />
                  </button>
                )}
              </div>
            </Field>
          </FieldGrid>
          {(children || capped) && <div className="core-fm-sep" />}
          {children}
          {capped && lim && (
            <>
              <h3 className="core-src-h">{t('Limits')}</h3>
              <FieldGrid two>
                {stream && (
                  <Field group label={t('Decoding')}>
                    <Segmented<Limits['decode']>
                      value={lim.decode}
                      options={[
                        { value: '', label: t('Best') },
                        { value: 'gpu', label: 'GPU' },
                        { value: 'cpu', label: 'CPU' },
                      ]}
                      onChange={(v) => setL('decode', v)}
                    />
                  </Field>
                )}
                {stream && (
                  <Field group label={t('Decoding threads')}>
                    <Dropdown<string> value={String(lim.threads)} options={[0, 1, 2, 4, 8].map((n) => ({ value: String(n), label: n ? String(n) : t('No limit') }))} onChange={(v) => setL('threads', Number(v))} />
                  </Field>
                )}
                {stream && (
                  <Field group label={t('Picture height at most')}>
                    <Dropdown<string> value={String(lim.maxHeight)} options={HEIGHTS.map((h) => ({ value: String(h), label: h ? `${h} p` : t('As received') }))} onChange={(v) => setL('maxHeight', Number(v))} />
                  </Field>
                )}
                <Field group label={t('Frames per second at most')}>
                  <Dropdown<string> value={String(lim.maxFps)} options={RATES.map((r) => ({ value: String(r), label: r ? String(r) : t('As received') }))} onChange={(v) => setL('maxFps', Number(v))} />
                </Field>
                {!stream && (
                  <Field group label={t('NDI bandwidth')}>
                    <Segmented<Limits['bandwidth']>
                      value={lim.bandwidth}
                      options={[
                        { value: '', label: t('Full quality') },
                        { value: 'low', label: t('Reduced stream') },
                      ]}
                      onChange={(v) => setL('bandwidth', v)}
                    />
                  </Field>
                )}
              </FieldGrid>
            </>
          )}
        </div>
      </div>
    </Modal>
  );
}
