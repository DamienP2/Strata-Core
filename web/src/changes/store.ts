// Les changements en attente, pour toutes les pages des réglages du Core (comme AZedit) : un
// changement fait dans une page n'est pas envoyé ; il est gardé ici, et sur le serveur pour chaque
// personne (`/api/me/changes` : rechargement, autre onglet), jusqu'à « Enregistrer » ou « Annuler »
// en haut. La page montre la valeur changée par-dessus celle du serveur (`usePending`).
//
// Un changement = un document d'un réglage (`kind` + `key` : kinds.ts dit comment le lire et
// l'écrire) et ses champs changés (`edits`, voir edits.ts) : chacun garde la valeur du serveur au
// moment du changement (`base`), d'où les conflits (changé ailleurs entre-temps).
import { useCallback, useEffect, useMemo, useRef } from 'react';
import { create } from 'zustand';
import { api, useApp } from '../api';
import { applyEdits, pruneEdits, recordEdits, same, type Edit } from '../edits';

export interface Change {
  /** Le réglage (kinds.ts). */
  kind: string;
  /** L'objet de ce réglage (un compte, un profil) ; '' : le seul. */
  key: string;
  /** La page où il a été fait (`/reglages/…`). */
  page: string;
  /** Le nom de l'objet, pour le récapitulatif. */
  item?: string;
  edits: Edit[];
  at: number;
}

interface State {
  list: Change[];
  loaded: boolean;
  /** Écrit ici depuis la dernière lecture du serveur : pas encore gardé là-bas. */
  dirty: boolean;
}

export const usePendingStore = create<State>(() => ({ list: [], loaded: false, dirty: false }));

export const idOf = (c: { kind: string; key: string }) => `${c.kind}:${c.key}`;

// ---------- Le serveur ----------

let timer: ReturnType<typeof setTimeout> | undefined;
let sending: Promise<void> | null = null;
/** Le dernier état envoyé (ou lu) : une relecture identique ne change rien. */
let lastSync = '[]';

async function push() {
  const list = usePendingStore.getState().list;
  const text = JSON.stringify(list);
  if (text === lastSync) {
    usePendingStore.setState({ dirty: false });
    return;
  }
  try {
    await api('PUT', '/api/me/changes', { changes: list });
    lastSync = text;
    if (JSON.stringify(usePendingStore.getState().list) === text) usePendingStore.setState({ dirty: false });
  } catch {
    // Réessayé au prochain changement (ou au prochain battement).
    schedule(3000);
  }
}

function schedule(ms = 250) {
  clearTimeout(timer);
  usePendingStore.setState({ dirty: true });
  timer = setTimeout(() => {
    sending = push().finally(() => (sending = null));
  }, ms);
}

/** Lit les changements gardés sur le serveur (au chargement, et quand un autre onglet les change). */
export async function loadPending() {
  if (usePendingStore.getState().dirty || sending) return;
  try {
    const r = await api<{ changes: Change[] }>('GET', '/api/me/changes');
    if (usePendingStore.getState().dirty) return;
    const list = (r.changes ?? []).filter((c) => c && typeof c.kind === 'string' && Array.isArray(c.edits));
    lastSync = JSON.stringify(list);
    if (JSON.stringify(usePendingStore.getState().list) !== lastSync) usePendingStore.setState({ list });
    usePendingStore.setState({ loaded: true });
  } catch {
    /* relu au prochain changement */
  }
}

// Un autre onglet (ou navigateur) de la même personne a changé ses changements : relus.
useApp.subscribe((st, prev) => {
  if (st.revs.changes !== undefined && prev.revs.changes !== undefined && st.revs.changes !== prev.revs.changes) void loadPending();
});

// ---------- Changer ----------

function update(fn: (list: Change[]) => Change[]) {
  const before = usePendingStore.getState().list;
  const list = fn(before);
  if (list === before) return;
  usePendingStore.setState({ list });
  schedule();
}

/** Pose les champs changés d'un document (aucun : il n'est plus changé). */
export function setEdits(kind: string, key: string, edits: Edit[], meta: { page?: string; item?: string } = {}) {
  update((list) => {
    const i = list.findIndex((c) => c.kind === kind && c.key === key);
    if (!edits.length) return i < 0 ? list : list.filter((_, k) => k !== i);
    if (i >= 0 && same(list[i].edits, edits) && (meta.item === undefined || meta.item === list[i].item)) return list;
    const page = meta.page ?? (i >= 0 ? list[i].page : location.pathname);
    const next: Change = { kind, key, page, item: meta.item ?? list[i]?.item, edits, at: i >= 0 ? list[i].at : Date.now() };
    return i >= 0 ? list.map((c, k) => (k === i ? next : c)) : [...list, next];
  });
}

export function editsOf(kind: string, key: string): Edit[] {
  return usePendingStore.getState().list.find((c) => c.kind === kind && c.key === key)?.edits ?? [];
}

/** Retire un changement (tout un document, ou une de ses lignes). */
export function dropChange(kind: string, key: string, edit?: number) {
  update((list) =>
    list.flatMap((c) => {
      if (c.kind !== kind || c.key !== key) return [c];
      if (edit === undefined) return [];
      const edits = c.edits.filter((_, i) => i !== edit);
      return edits.length ? [{ ...c, edits }] : [];
    }),
  );
}

/** Remplace la valeur de départ d'une ligne (garder la sienne malgré un changement fait ailleurs). */
export function rebaseEdit(kind: string, key: string, edit: number, base: unknown) {
  update((list) => list.map((c) => (c.kind === kind && c.key === key ? { ...c, edits: c.edits.map((e, i) => (i === edit ? { ...e, base } : e)) } : c)));
}

/** Annule tout. */
export function discardAll() {
  update(() => []);
}

// ---------- Dans une page ----------

export interface Pending<T> {
  /** Ce qu'on affiche : le serveur et les changements en attente. */
  view: T | null;
  dirty: boolean;
  /** Change la copie (sur un clone de ce qui est affiché). */
  edit: (fn: (d: T) => void) => void;
  /** Change quelques champs du premier niveau. */
  set: (patch: Partial<T>) => void;
  /** Un champ (son chemin, ou le début de son chemin) est changé ici. */
  changed: (...path: (string | number)[]) => boolean;
  /** Annule les changements de ce document. */
  discard: () => void;
  edits: Edit[];
}

/**
 * Un document du serveur (`server`, null tant qu'il n'est pas lu), modifié en attente : `kind` et
 * `key` le désignent (kinds.ts), `item` le nomme dans le récapitulatif.
 */
export function usePending<T>(kind: string, key: string, server: T | null, item?: string): Pending<T> {
  const edits = usePendingStore((s) => s.list.find((c) => c.kind === kind && c.key === key)?.edits) ?? NONE;
  const view = useMemo(() => (server == null ? null : edits.length ? applyEdits(server, edits) : server), [server, edits]);
  const serverRef = useRef(server);
  serverRef.current = server;
  const itemRef = useRef(item);
  itemRef.current = item;
  // Le serveur a pris ce qui était changé (enregistré, ou fait pareil ailleurs) : plus un changement.
  useEffect(() => {
    if (server == null) return;
    const now = editsOf(kind, key);
    if (!now.length) return;
    const kept = pruneEdits(server, now);
    if (kept.length !== now.length) setEdits(kind, key, kept);
  }, [server, kind, key]);
  const edit = useCallback(
    (fn: (d: T) => void) => {
      const server = serverRef.current;
      if (server == null) return;
      const es = editsOf(kind, key);
      const cur = applyEdits(server, es);
      const next = structuredClone(cur);
      fn(next);
      setEdits(kind, key, recordEdits(server, es, cur, next), { page: location.pathname, item: itemRef.current });
    },
    [kind, key],
  );
  const set = useCallback((patch: Partial<T>) => edit((d) => Object.assign(d as object, patch)), [edit]);
  const changed = useCallback((...path: (string | number)[]) => edits.some((e) => path.every((p, i) => e.path[i] === p)), [edits]);
  const discard = useCallback(() => dropChange(kind, key), [kind, key]);
  return { view, dirty: edits.length > 0, edit, set, changed, discard, edits };
}

/** Les objets (des listes par `id`) qui ont un changement : leurs `id`. */
export function touchedIds(edits: Edit[]): Set<string> {
  const out = new Set<string>();
  for (const e of edits) for (const s of e.path) if (typeof s === 'object') out.add(s.id);
  return out;
}

const NONE: Edit[] = [];

/** Le nombre de lignes en attente (une par champ changé). */
export const usePendingCount = () => usePendingStore((s) => s.list.reduce((n, c) => n + c.edits.length, 0));
