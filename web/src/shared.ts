// Une adresse relue sans cesse n'est lue qu'une fois, quel que soit le nombre de composants qui la
// suivent : une lecture à la fois, la suivante après le plus court des délais demandés.

export interface Follower {
  /** Le délai entre la fin d'une lecture et la suivante. */
  ms: number;
  /** Chaque réponse ; la même valeur (le même objet) tant que son JSON ne change pas. */
  got: (v: unknown) => void;
  failed?: (e: unknown) => void;
}

interface Entry {
  followers: Set<Follower>;
  timer?: ReturnType<typeof setTimeout>;
  busy: boolean;
  /** La fin de la dernière lecture (0 : aucune). */
  ended: number;
  last?: { value: unknown; text: string };
}

/** Suit `path` jusqu'à l'appel de la fonction rendue ; `read` fait la lecture. */
export function sharedReads(read: (path: string) => Promise<unknown>): (path: string, f: Follower) => () => void {
  const entries = new Map<string, Entry>();

  const plan = (path: string, e: Entry) => {
    clearTimeout(e.timer);
    if (e.busy || !e.followers.size) return;
    const wait = e.ended ? e.ended + Math.min(...[...e.followers].map((f) => f.ms)) - Date.now() : 0;
    if (wait > 0) e.timer = setTimeout(() => void run(path, e), wait);
    else void run(path, e);
  };

  const run = async (path: string, e: Entry) => {
    e.busy = true;
    let tell: (f: Follower) => void;
    try {
      const value = await read(path);
      const text = JSON.stringify(value) ?? '';
      const last = e.last?.text === text ? e.last : { value, text };
      e.last = last;
      tell = (f) => f.got(last.value);
    } catch (err) {
      tell = (f) => f.failed?.(err);
    }
    e.busy = false;
    e.ended = Date.now();
    for (const f of [...e.followers]) if (e.followers.has(f)) tell(f);
    plan(path, e);
  };

  return (path, f) => {
    let e = entries.get(path);
    if (!e) entries.set(path, (e = { followers: new Set(), busy: false, ended: 0 }));
    const mine = e;
    mine.followers.add(f);
    if (mine.last) f.got(mine.last.value);
    plan(path, mine);
    return () => {
      mine.followers.delete(f);
      if (mine.followers.size) return;
      // Plus personne : la lecture en cours est oubliée avec le reste.
      clearTimeout(mine.timer);
      if (entries.get(path) === mine) entries.delete(path);
    };
  };
}
