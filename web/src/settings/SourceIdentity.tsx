// Le libellé et le logo d'une source, donnés dans le Core et repris par les applis.
import { useEffect, useState } from 'react';
import { ImagePlus, Pencil } from 'lucide-react';
import { Field, Modal, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';

export interface SourceInfo {
  key: string;
  label: string;
  name: string;
  logo?: string;
}

// Une seule lecture de /api/sources pour toutes les tuiles de la page, relue après un changement.
let known: Map<string, SourceInfo> | null = null;
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

function load(force = false): Promise<void> {
  if (loading && !force) return loading;
  loading = api<{ sources: SourceInfo[] }>('GET', '/api/sources')
    .then((r) => {
      known = new Map(r.sources.map((s) => [s.key, s]));
      listeners.forEach((f) => f());
    })
    .catch(() => {
      loading = null;
    });
  return loading;
}

function useSource(key: string): SourceInfo | undefined {
  const [, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    listeners.add(f);
    if (!known) void load();
    return () => {
      listeners.delete(f);
    };
  }, []);
  return known?.get(key);
}

/** Le logo d'une source, ou ses initiales. */
export function SourceLogo({ s, size = 32 }: { s?: Pick<SourceInfo, 'label' | 'logo'>; size?: number }) {
  const style = { width: size, height: size };
  if (s?.logo) return <img className="core-src-logo" style={style} src={s.logo} alt="" />;
  const letters = (s?.label ?? '')
    .split(/[\s·/:-]+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0])
    .join('')
    .toUpperCase();
  return (
    <span className="core-src-logo empty" style={style} aria-hidden>
      {letters || '·'}
    </span>
  );
}

/** Réduit une image (dans le navigateur) à 128 px de côté au plus, en WebP (PNG sinon). */
async function shrink(file: File): Promise<string> {
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise<HTMLImageElement>((ok, ko) => {
      const i = new Image();
      i.onload = () => ok(i);
      i.onerror = () => ko(new Error(t('This file is not an image.')));
      i.src = url;
    });
    const w = img.naturalWidth || 128;
    const h = img.naturalHeight || 128;
    const k = Math.min(1, 128 / Math.max(w, h));
    const c = document.createElement('canvas');
    c.width = Math.max(1, Math.round(w * k));
    c.height = Math.max(1, Math.round(h * k));
    c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height);
    const webp = c.toDataURL('image/webp', 0.9);
    return webp.startsWith('data:image/webp') ? webp : c.toDataURL('image/png');
  } finally {
    URL.revokeObjectURL(url);
  }
}

function IdentityModal({ s, onClose }: { s: SourceInfo; onClose: () => void }) {
  const [label, setLabel] = useState(s.label === s.name ? '' : s.label);
  const [logo, setLogo] = useState(s.logo ?? '');
  const [busy, setBusy] = useState(false);
  const pick = async (f: File | undefined) => {
    if (!f) return;
    try {
      setLogo(await shrink(f));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const save = async () => {
    setBusy(true);
    try {
      await api('PUT', '/api/sources/meta', { key: s.key, label, logo });
      await load(true);
      toast(t('Saved'));
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      wide
      title={t('Label and logo')}
      icon={<Pencil size={16} />}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy}>
            {t('Save')}
          </button>
        </>
      }
    >
      <p className="st-muted">{t('The apps (LiveCut, Probe…) show the source under this label, with this logo.')}</p>
      <Field label={t('Label in the apps')} hint={t('Empty: its own name, {name}.', { name: s.name })}>
        <input value={label} maxLength={80} placeholder={s.name} onChange={(e) => setLabel(e.target.value)} />
      </Field>
      <Field label={t('Logo')} hint={t('PNG, JPEG, WebP or SVG: it is reduced to 128 pixels.')}>
        <div className="st-row core-src-logo-pick">
          <SourceLogo s={{ label: label || s.name, logo }} size={56} />
          <label className="st-btn small">
            <ImagePlus size={14} /> {logo ? t('Change…') : t('Choose…')}
            <input type="file" accept="image/png,image/jpeg,image/webp,image/svg+xml" hidden onChange={(e) => void pick(e.target.files?.[0])} />
          </label>
          {logo && (
            <button type="button" className="st-btn small ghost" onClick={() => setLogo('')}>
              {t('Remove')}
            </button>
          )}
        </div>
      </Field>
    </Modal>
  );
}

/** Le libellé et le logo d'une source dans sa tuile, avec de quoi les changer. */
export function SourceIdentity({ k }: { k: string }) {
  const s = useSource(k);
  const [editing, setEditing] = useState(false);
  if (!s) return null;
  const renamed = s.label !== s.name;
  return (
    <div className="core-src-id">
      <SourceLogo s={s} size={28} />
      <span className="st-grow">
        {renamed ? (
          <small>
            {t('In the apps:')} <b>{s.label}</b>
          </small>
        ) : (
          <small>{s.logo ? t('Same name in the apps') : t('No label or logo for the apps')}</small>
        )}
      </span>
      <button type="button" className="st-btn small ghost" title={t('Label and logo')} aria-label={t('Label and logo')} onClick={() => setEditing(true)}>
        <Pencil size={14} />
      </button>
      {editing && <IdentityModal s={s} onClose={() => setEditing(false)} />}
    </div>
  );
}
