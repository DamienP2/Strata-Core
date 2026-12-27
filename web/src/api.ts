// Le client de l'API du Core : JSON, cookie de session du même site, erreurs avec leur statut HTTP.
import { create } from 'zustand';

export class ApiError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

export interface PublicUser {
  id: string;
  username: string;
  displayName: string;
  admin: boolean;
  /** Les identifiants de ses groupes. */
  groups: string[];
  /** Leurs noms. */
  groupNames: string[];
  disabled: boolean;
  lang: string;
  theme: string;
  sso: boolean;
  /** Compte de l'annuaire dont l'administration est fixée à la main. */
  adminFixed: boolean;
}

export interface AuthState {
  needsSetup: boolean;
  user: PublicUser | null;
  serverName: string;
  timezone: string;
  version: string;
  /** Le nom du bouton de connexion par l'annuaire (« Okta »), ou rien. */
  sso: string | null;
  /** Personne n'est connecté : la page sans connexion de l'appli qui sert d'accueil (Dashboard). */
  home?: string | null;
  /** Qui peut encore utiliser un compte local. */
  localAccounts: 'none' | 'adminOnly' | 'all';
  /** Membre d'un cockpit : la connexion passe par le maître. */
  cluster?: { masterName: string; masterUrl: string; masterUp: boolean } | null;
}

/** L'état de l'interface : la connexion, et la liaison avec le serveur. */
/** `down` : l'écran est bloqué (mise à jour, redémarrage, serveur injoignable) jusqu'au retour du Core. */
export type Down = 'update' | 'restart' | 'lost' | 'moved';
/** Une bibliothèque qui manque ou plante : le Core tourne sans, ces fonctions ne sont pas là. */
export interface Unavailable {
  lib: string;
  features: 'mxl' | 'mtl' | 'ffmpeg' | string;
  why: string;
}
/** Ce qu'il faut relancer pour prendre un réglage : le Core, ou ces applis. */
export type Restart = 'core' | string[] | null;
/**
 * `accessRev` : le numéro des accès du serveur (droits, groupes, comptes) ; il change, le cockpit est relu.
 * `revs` : la révision de chaque domaine (users, hardware, alerts…) ; une page relit ce qui a changé.
 */
export const useApp = create<{
  auth: AuthState | null;
  connected: boolean;
  down: Down | null;
  unavailable: Unavailable[];
  safeMode: boolean;
  accessRev: number;
  revs: Record<string, number>;
  restart: Restart;
}>(() => ({
  accessRev: 0,
  revs: {},
  restart: null,
  auth: null,
  connected: true,
  down: null,
  unavailable: [],
  safeMode: false,
}));

/** Le Core va redémarrer (mise à jour, restauration, redémarrage) : l'écran est bloqué jusqu'à son
 *  retour, puis la page se recharge. */
export function expectRestart(kind: 'update' | 'restart') {
  useApp.setState({ down: kind });
}

/** L'adresse du serveur change : la page dit où aller confirmer (`url`). */
export let movedUrl = '';
export function movedTo(url: string) {
  movedUrl = url;
  useApp.setState({ down: 'moved' });
}

/** La révision du domaine que portait la dernière réponse de chaque adresse (`X-Strata-Rev`). */
const seenRev = new Map<string, number>();
export const revOf = (path: string) => seenRev.get(path);

/**
 * `opts.rev` : la révision lue ; le serveur refuse (409) si le domaine a changé depuis.
 */
export async function api<T = unknown>(method: string, path: string, body?: unknown, opts?: { rev?: number }): Promise<T> {
  let res: Response;
  const headers: Record<string, string> = body === undefined ? {} : { 'Content-Type': 'application/json' };
  if (opts?.rev !== undefined) headers['X-Strata-Rev'] = String(opts.rev);
  try {
    res = await fetch(path, { method, credentials: 'same-origin', headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch {
    throw new ApiError(0, 'the server does not answer');
  }
  if (res.status === 401 && !path.startsWith('/api/auth/')) {
    // Session expirée : retour à la page de connexion.
    const a = useApp.getState().auth;
    if (a?.user) useApp.setState({ auth: { ...a, user: null } });
  }
  if (!res.ok) throw new ApiError(res.status, (await res.text()) || res.statusText);
  const rev = Number(res.headers.get('X-Strata-Rev'));
  const text = await res.text();
  // Une fois la réponse entière : `revOf`, lu juste après, est bien la révision de cette lecture.
  if (method === 'GET' && rev) seenRev.set(path, rev);
  return (text ? JSON.parse(text) : undefined) as T;
}

/** Envoie un fichier tel quel (une archive d'appli), avec sa progression (0 à 1). */
export function upload<T = unknown>(path: string, file: File, onProgress: (part: number) => void): Promise<T> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', path);
    xhr.withCredentials = true;
    xhr.setRequestHeader('Content-Type', 'application/gzip');
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress(e.loaded / e.total);
    xhr.onerror = () => reject(new ApiError(0, 'the server does not answer'));
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve((xhr.responseText ? JSON.parse(xhr.responseText) : undefined) as T);
      else reject(new ApiError(xhr.status, xhr.responseText || xhr.statusText));
    };
    xhr.send(file);
  });
}
