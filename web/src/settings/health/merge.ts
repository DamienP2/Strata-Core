// Les listes du journal, de la plus récente à la plus ancienne (sans React) : une lecture et ce qui
// est arrivé autour d'elle, réunis sans perte ni doublon.

/** `list` avec les lignes de `more` qu'elle n'a pas déjà, à leur place. */
export function mergeLines<T extends { at: number }>(list: T[], more: T[], key: (x: T) => string): T[] {
  if (!more.length) return list;
  // Rien ne change au-delà de la plus ancienne des nouvelles.
  const from = more.reduce((m, x) => Math.min(m, x.at), Infinity);
  const end = list.findIndex((x) => x.at < from);
  const top = end < 0 ? list : list.slice(0, end);
  const known = new Map<string, number>();
  for (const x of top) known.set(key(x), (known.get(key(x)) ?? 0) + 1);
  const added = more.filter((x) => {
    const n = known.get(key(x)) ?? 0;
    if (n) known.set(key(x), n - 1);
    return !n;
  });
  if (!added.length) return list;
  return [...added, ...top].sort((a, b) => b.at - a.at).concat(end < 0 ? [] : list.slice(end));
}

/** Ce que la première page `now` n'a plus et que `prev` avait : poussé dehors par des lignes plus récentes. */
export function pushedOut<T extends { at: number }>(prev: T[], now: T[], key: (x: T) => string): T[] {
  const last = now[now.length - 1];
  if (!last) return [];
  const has = new Set(now.map(key));
  return prev.filter((x) => x.at <= last.at && !has.has(key(x)));
}
