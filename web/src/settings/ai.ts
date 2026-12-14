// Réglages › Système › IA : ce que la page calcule sans le serveur (la place d'un modèle sur la
// carte, les tailles), à part pour être essayé seul (tests/ai.test.ts).

export type Runtime = 'onnxruntime' | 'tensorrt';

export interface AiFile {
  name: string;
  bytes: number;
  sha256?: string;
}

export interface AiModel {
  id: string;
  name: string;
  licence?: string;
  source?: string;
  runtime: Runtime;
  /** Mémoire GPU estimée (Mo). */
  gpuMb?: number;
  arch?: string | null;
  bytes?: number;
  files: AiFile[];
  /** `ready` (là), `get` (à télécharger), `dl` (en cours), `provide` (à poser à la main), `unavailable`. */
  state: 'ready' | 'get' | 'dl' | 'provide' | 'unavailable';
  provided?: boolean;
  key?: boolean;
  dir?: string;
  progress?: number | null;
  error?: string | null;
  missing?: boolean;
  /** Un modèle à clé de licence : la clé donnée (sa fin), l'évaluation (jours restants). */
  licenceKey?: LicenceKey;
}

export interface LicenceKey {
  key: boolean;
  hint?: string | null;
  evaluation?: number | null;
  ok: boolean;
}

export interface Need {
  id: string;
  name: string;
  active?: string | null;
  test: boolean;
  loaded?: { model: string; memoryMb?: number | null } | null;
  models: AiModel[];
}

export interface AiGpu {
  pci: string;
  name: string;
  memoryMb: number;
  freeMb?: number | null;
}

export type Fit =
  | { kind: 'unknown' }
  | { kind: 'bad' }
  | { kind: 'loaded' }
  | { kind: 'fits'; room: number }
  | { kind: 'short'; room: number; missing: number };

/** Le modèle tient-il sur la carte des modèles : dans sa mémoire totale, puis dans ce qui est libre
 *  maintenant (encodages compris), plus ce que libère le modèle qu'il remplace s'il est chargé. */
export function fit(m: Pick<AiModel, 'id' | 'gpuMb'>, need: Pick<Need, 'loaded'>, gpu: AiGpu | null | undefined): Fit {
  if (!gpu || !m.gpuMb) return { kind: 'unknown' };
  if (m.gpuMb > gpu.memoryMb) return { kind: 'bad' };
  if (need.loaded?.model === m.id) return { kind: 'loaded' };
  if (gpu.freeMb == null) return { kind: 'unknown' };
  const room = gpu.freeMb + (need.loaded && need.loaded.model !== m.id ? (need.loaded.memoryMb ?? 0) : 0);
  return m.gpuMb <= room ? { kind: 'fits', room } : { kind: 'short', room, missing: m.gpuMb - room };
}

/** « RTX 2080 » pour « NVIDIA GeForce RTX 2080 ». */
export function shortGpu(name: string): string {
  return name.replace(/^NVIDIA\s+/i, '').replace(/^(GeForce|Quadro|Tesla)\s+/i, '').replace(/\s+Generation$/i, '').trim() || name;
}

/** Des Mo en « 520 Mo » ou « 1,6 Go ». */
export function mo(n: number, lang = 'fr'): string {
  const unit = lang === 'fr' ? ['Mo', 'Go'] : ['MB', 'GB'];
  return n >= 1000 ? `${(n / 1024).toLocaleString(lang, { maximumFractionDigits: 1 })} ${unit[1]}` : `${Math.round(n)} ${unit[0]}`;
}

/** Des Mo en Go, une décimale (« 3,4 »). */
export function go(n: number, lang = 'fr'): string {
  return (n / 1024).toLocaleString(lang, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}
