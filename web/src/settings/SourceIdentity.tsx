// Ce qu'on donne à une source dans le Core : active ou non (une source active est écrite en MXL en
// permanence et offerte aux applis), son libellé et son logo (repris par les applis), ses limites.
// Sa fenêtre : SourceWindow.tsx.
import { useEffect, useState } from 'react';
import { Cable, Globe, Radio, Rainbow, Tv, Waves } from 'lucide-react';
import { Switch, confirmDialog, t, toast } from '@strata/ui';
import { ApiError, api, useApp } from '../api';
import { friendly } from '../errors';
import { inOrder } from '../order';

export interface SourceInfo {
  key: string;
  label: string;
  name: string;
  logo?: string;
  kind: string;
  way: string;
  enabled: boolean;
  onDemand?: boolean;
  /** Une source NDI choisie, absente du réseau. */
  offline?: boolean;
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

export const NO_LIMITS: Limits = { decode: '', threads: 0, maxHeight: 0, maxFps: 0, bandwidth: '' };

/** Une source qu'on active et coupe d'ici (les autres : là où on les règle). */
export function switchable(key: string): boolean {
  return /^(sdi|2110in|ndi-in|aes67|stream-in|pattern)\//.test(key);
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
const turn = inOrder();

function load(force = false): Promise<void> {
  if (loading && !force) return loading;
  const mine = turn();
  loading = api<{ sources: SourceInfo[] }>('GET', '/api/sources?all=1')
    .then((r) => {
      if (!mine()) return;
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

/** La liste des sources est lue (une source absente n'existe pas encore). */
export const sourcesKnown = () => known != null;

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
/** Le logo du type d'une source, d'après le début de sa clé. */
const TYPE_ICON: Record<string, typeof Tv> = { '2110in': Waves, sdi: Cable, 'ndi-in': Radio, 'stream-in': Globe, pattern: Rainbow };

export function SourceLogo({ s, k, size = 32 }: { s?: Pick<SourceInfo, 'label' | 'logo'>; k?: string; size?: number }) {
  const style = { width: size, height: size };
  if (s?.logo) return <img className="core-src-logo" style={style} src={s.logo} alt="" />;
  // Sans logo : celui de son type (2110, SDI, NDI, IP, mire), comme dans les listes.
  const Icon = TYPE_ICON[(k ?? '').split('/')[0]] ?? Tv;
  return (
    <span className="core-src-logo empty" style={style} aria-hidden>
      <Icon size={Math.round(size * 0.5)} />
    </span>
  );
}

/** Réduit une image (dans le navigateur) à 128 px de côté au plus, en WebP (PNG sinon). */
export async function shrink(file: File): Promise<string> {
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
