// Les changements en attente gardés sur le serveur pour la personne connectée (sans React ni réseau :
// store.ts branche les deux) : envoyés un instant après chaque changement, relus quand un autre
// onglet les change. Une autre personne se connecte dans cet onglet : ceux d'avant sont oubliés.

export interface Synced<T> {
  list: T[];
  loaded: boolean;
  /** Écrit ici depuis la dernière lecture du serveur : pas encore gardé là-bas. */
  dirty: boolean;
}

interface Io<T> {
  get: () => Synced<T>;
  set: (s: Partial<Synced<T>>) => void;
  read: () => Promise<T[]>;
  write: (list: T[]) => Promise<unknown>;
  /** L'attente avant un envoi, et avant de le refaire (ms). */
  delay?: { send: number; retry: number };
}

export function pendingSync<T>(io: Io<T>) {
  const { send, retry } = io.delay ?? { send: 250, retry: 3000 };
  /** La personne connectée (null : aucune), et celle à qui est la liste. */
  let who: string | null = null;
  let owner: string | null = null;
  /** Change avec la personne : ce qui était en route pour une autre ne compte plus. */
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let sending: Promise<void> | null = null;
  /** Le dernier état envoyé (ou lu) : une relecture identique ne change rien. */
  let lastSync = '[]';

  const push = async () => {
    const mine = turn;
    const list = io.get().list;
    const text = JSON.stringify(list);
    if (text === lastSync) {
      io.set({ dirty: false });
      return;
    }
    try {
      await io.write(list);
      if (mine !== turn) return;
      lastSync = text;
      if (JSON.stringify(io.get().list) === text) io.set({ dirty: false });
    } catch {
      // Réessayé au prochain changement (ou au prochain battement).
      if (mine === turn) schedule(retry);
    }
  };

  const schedule = (ms = send) => {
    clearTimeout(timer);
    io.set({ dirty: true });
    // Plus de session : envoyé quand la même personne revient.
    if (who === null) return;
    timer = setTimeout(() => {
      const p: Promise<void> = push().finally(() => {
        if (sending === p) sending = null;
      });
      sending = p;
    }, ms);
  };

  /** Lit les changements gardés sur le serveur. */
  const load = async () => {
    if (io.get().dirty || sending) return;
    const mine = turn;
    try {
      const list = await io.read();
      if (mine !== turn || io.get().dirty) return;
      lastSync = JSON.stringify(list);
      if (JSON.stringify(io.get().list) !== lastSync) io.set({ list });
      io.set({ loaded: true });
    } catch {
      /* relu au prochain changement */
    }
  };

  const setUser = (id: string | null) => {
    if (id === who) return;
    who = id;
    if (id === null) {
      clearTimeout(timer);
      return;
    }
    if (id === owner) {
      if (io.get().dirty) schedule();
      return;
    }
    const other = owner !== null;
    owner = id;
    if (!other) return;
    turn++;
    clearTimeout(timer);
    sending = null;
    lastSync = '[]';
    io.set({ list: [], loaded: false, dirty: false });
  };

  return { schedule: () => schedule(), load, setUser };
}
