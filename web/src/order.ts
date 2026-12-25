// L'ordre des réponses : une lecture partie avant une autre, mais arrivée après, est déjà dépassée.

/**
 * Un tour par lecture : `const mine = turn()` avant de la lancer, puis `mine()` à sa réponse, faux
 * si une lecture partie après elle a déjà été prise.
 */
export function inOrder(): () => () => boolean {
  let sent = 0;
  let taken = 0;
  return () => {
    const n = ++sent;
    return () => {
      if (n <= taken) return false;
      taken = n;
      return true;
    };
  };
}
