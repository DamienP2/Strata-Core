// Ce qu'on donne à une source dans le Core : active ou non (une source active est écrite en MXL en
// permanence et offerte aux applis), son libellé et son logo (repris par les applis), ses plafonds.
import { useEffect, useState } from 'react';
import { ImagePlus, SlidersHorizontal } from 'lucide-react';
import { Dropdown, Field, FieldGrid, Modal, Segmented, Switch, confirmDialog, t, toast } from '@strata/ui';
import { ApiError, api, useApp } from '../api';
import { friendly } from '../errors';

export interface SourceInfo {
  key: string;
  label: string;
  name: string;
  logo?: string;
  kind: string;
  way: string;
  enabled: boolean;
  onDemand?: boolean;
  /** Les plugins qui la lisent. */
  usedBy?: string[];
}

export interface Limits {
  decode: '' | 'cpu' | 'gpu';
  threads: number;
  maxHeight: number;
  maxFps: number;
  bandwidth: '' | 'low';
}

const NO_LIMITS: Limits = { decode: '', threads: 0, maxHeight: 0, maxFps: 0, bandwidth: '' };

/** Une source qu'on active et coupe d'ici (les autres : là où on les règle). */
export function switchable(key: string): boolean {
  return /^(sdi|ndi-in|aes67|stream-in|pattern)\//.test(key);
}

/**
 * Active ou coupe une source : montré aussitôt, remis comme avant si le serveur refuse. Au-delà du
 * garde-fou, le dit et propose de passer outre.
 */
export async function setEnabled(key: string, enabled: boolean): Promise<boolean> {
  const mark = (on: boolean) => {
    const s = known?.get(key);
    if (!s || !known) return;
    known = new Map(known).set(key, { ...s, enabled: on });
    listeners.forEach((f) => f());
  };
  mark(enabled);
  try {
    await api('PUT', '/api/sources/enabled', { key, enabled });
  } catch (e) {
    // Au-delà du garde-fou : on peut forcer ; au-delà de la réserve (Réglages › Tests) : non.
    if (!(e instanceof ApiError && e.status === 409 && e.message.startsWith('not enough room'))) {
      mark(!enabled);
      toast(friendly(e), 'error');
      return false;
    }
    const go = await confirmDialog({
      title: t('Not enough room for this source'),
      message: `${e.message}. ${t('Turn it on anyway? What already runs may suffer.')}`,
      confirm: t('Turn on anyway'),
      danger: true,
    });
    if (!go) {
      mark(!enabled);
      return false;
    }
    try {
      await api('PUT', '/api/sources/enabled', { key, enabled, force: true });
    } catch (e2) {
      mark(!enabled);
      toast(friendly(e2), 'error');
      return false;
    }
  }
  await load(true);
  return true;
}

// Une seule lecture de /api/sources pour toutes les tuiles de la page, relue après un changement.
let known: Map<string, SourceInfo> | null = null;
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

function load(force = false): Promise<void> {
  if (loading && !force) return loading;
  loading = api<{ sources: SourceInfo[] }>('GET', '/api/sources?all=1')
    .then((r) => {
      known = new Map(r.sources.map((s) => [s.key, s]));
      listeners.forEach((f) => f());
    })
    .catch(() => {
      loading = null;
    });
  return loading;
}

// Changées ailleurs (une autre page, un autre administrateur, une appli) : relues aussitôt.
const followed = ['sources', 'hardware', 'streams', 'patterns'];
useApp.subscribe((st, prev) => {
  if (known && followed.some((d) => prev.revs[d] !== undefined && st.revs[d] !== prev.revs[d])) void load(true);
});

/** Relit les sources (après la création ou la suppression d'un flux). */
export function refreshSources(): Promise<void> {
  return load(true);
}

// Une clé encore inconnue (un flux qui vient d'être créé) : relue quelques fois, pas en boucle.
const misses = new Map<string, { n: number; at: number }>();

export function useSource(key: string): SourceInfo | undefined {
  const [, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    listeners.add(f);
    if (!known) void load();
    return () => {
      listeners.delete(f);
    };
  }, []);
  const found = key ? known?.get(key) : undefined;
  useEffect(() => {
    if (!key || !known || found) return;
    const m = misses.get(key) ?? { n: 0, at: 0 };
    if (m.n >= 5 || Date.now() - m.at < 1500) return;
    misses.set(key, { n: m.n + 1, at: Date.now() });
    const timer = setTimeout(() => void load(true), 300);
    return () => clearTimeout(timer);
  });
  if (found) misses.delete(key);
  return found;
}

/** Toutes les sources du serveur (même lecture que les tuiles). */
export function useSources(): SourceInfo[] | null {
  const [, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    listeners.add(f);
    if (!known) void load();
    return () => {
      listeners.delete(f);
    };
  }, []);
  return known ? [...known.values()] : null;
}

/** Le logo d'une source, ou ses initiales. */
export function SourceLogo({ s, size = 32 }: { s?: Pick<SourceInfo, 'label' | 'logo'>; size?: number }) {
  const style = { width: size, height: size };
  if (s?.logo) return <img className="core-src-logo" style={style} src={s.logo} alt="" />;
  // Deux mots : leurs initiales (« Caméra 1 » : C1) ; un seul : ses deux premières lettres.
  const words = (s?.label ?? '').split(/[\s·/:()-]+/).filter(Boolean);
  const letters = (words.length > 1 ? words.slice(0, 2).map((w) => w[0]).join('') : (words[0] ?? '').slice(0, 2)).toUpperCase();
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

/** Les réglages d'une source : son libellé et son logo, ses plafonds. */
export function SourceModal({ s, onClose, onSaved }: { s: SourceInfo; onClose: () => void; onSaved?: () => void }) {
  const [label, setLabel] = useState(s.label === s.name ? '' : s.label);
  const [logo, setLogo] = useState(s.logo ?? '');
  const [limits, setLimits] = useState<Limits | null>(null);
  const [busy, setBusy] = useState(false);
  const stream = s.key.startsWith('stream-in/');
  const ndi = s.key.startsWith('ndi-in/');
  const capped = stream || ndi;
  useEffect(() => {
    if (!capped) return;
    api<{ sources: { key: string; limits: Limits }[] }>('GET', '/api/sources/usage')
      .then((r) => setLimits({ ...NO_LIMITS, ...(r.sources.find((x) => x.key === s.key)?.limits ?? {}) }))
      .catch(() => setLimits({ ...NO_LIMITS }));
  }, [s.key, capped]);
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
      if (capped && limits) await api('PUT', '/api/sources/limits', { key: s.key, limits });
      await load(true);
      onSaved?.();
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const lim = (k: keyof Limits, v: string | number) => setLimits((x) => (x ? { ...x, [k]: v } : x));
  const heights = [0, 2160, 1080, 720, 540, 360];
  const rates = [0, 60, 50, 30, 25];
  return (
    <Modal
      wide
      title={s.label}
      icon={<SlidersHorizontal size={16} />}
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
      <FieldGrid>
        <Field label={t('Label in the plugins')}>
          <input value={label} maxLength={80} placeholder={s.name} onChange={(e) => setLabel(e.target.value)} />
        </Field>
        <Field label={t('Logo')}>
          <div className="st-row core-src-logo-pick">
            <SourceLogo s={{ label: label || s.name, logo }} size={40} />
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
      </FieldGrid>
      {capped && limits && (
        <>
          <h3 className="core-src-h">{t('Limits')}</h3>
          <FieldGrid>
            {stream && (
              <Field group label={t('Decoding')}>
                <Segmented<Limits['decode']>
                  value={limits.decode}
                  options={[
                    { value: '', label: t('Best') },
                    { value: 'gpu', label: 'GPU' },
                    { value: 'cpu', label: 'CPU' },
                  ]}
                  onChange={(v) => lim('decode', v)}
                />
              </Field>
            )}
            {stream && (
              <Field label={t('Decoding threads')}>
                <Dropdown<string>
                  value={String(limits.threads)}
                  options={[0, 1, 2, 4, 8].map((n) => ({ value: String(n), label: n ? String(n) : t('No limit') }))}
                  onChange={(v) => lim('threads', Number(v))}
                />
              </Field>
            )}
            {stream && (
              <Field label={t('Picture height at most')}>
                <Dropdown<string>
                  value={String(limits.maxHeight)}
                  options={heights.map((h) => ({ value: String(h), label: h ? `${h} p` : t('As received') }))}
                  onChange={(v) => lim('maxHeight', Number(v))}
                />
              </Field>
            )}
            <Field label={t('Frames per second at most')}>
              <Dropdown<string>
                value={String(limits.maxFps)}
                options={rates.map((r) => ({ value: String(r), label: r ? String(r) : t('As received') }))}
                onChange={(v) => lim('maxFps', Number(v))}
              />
            </Field>
            {ndi && (
              <Field group label={t('NDI bandwidth')}>
                <Segmented<Limits['bandwidth']>
                  value={limits.bandwidth}
                  options={[
                    { value: '', label: t('Full quality') },
                    { value: 'low', label: t('Reduced stream') },
                  ]}
                  onChange={(v) => lim('bandwidth', v)}
                />
              </Field>
            )}
          </FieldGrid>
        </>
      )}
    </Modal>
  );
}

/** L'interrupteur d'une source : active (écrite en MXL, offerte aux applis) ou non. */
export function SourceSwitch({ s, onChanged }: { s: SourceInfo; onChanged?: () => void }) {
  const [busy, setBusy] = useState(false);
  return (
    <Switch
      checked={s.enabled}
      disabled={busy}
      title={s.enabled ? t('On: written in MXL all the time, seen by the apps') : t('Off: the apps do not see it')}
      onChange={async (v) => {
        setBusy(true);
        if (await setEnabled(s.key, v)) onChanged?.();
        setBusy(false);
      }}
    />
  );
}

/** Une source dans sa tuile : active ou non, son libellé et son logo, de quoi la régler. */
export function SourceIdentity({ k }: { k: string }) {
  const s = useSource(k);
  const [editing, setEditing] = useState(false);
  if (!s) return null;
  const renamed = s.label !== s.name;
  return (
    <div className={`core-src-id${s.enabled ? '' : ' off'}`}>
      {switchable(s.key) && <SourceSwitch s={s} />}
      <SourceLogo s={s} size={28} />
      <span className="st-grow">{renamed ? <b title={t('Label in the apps')}>{s.label}</b> : !s.enabled && <small className="st-muted">{t('Off')}</small>}</span>
      <button type="button" className="st-btn small ghost" title={t('Settings of the source')} aria-label={t('Settings of the source')} onClick={() => setEditing(true)}>
        <SlidersHorizontal size={14} />
      </button>
      {editing && <SourceModal s={s} onClose={() => setEditing(false)} />}
    </div>
  );
}
