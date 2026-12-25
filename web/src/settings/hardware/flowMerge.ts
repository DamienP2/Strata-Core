// Le formulaire d'un flux par-dessus ses réglages du moment (sans React) : seuls les champs qu'on y a
// changés sont écrits. Pendant que la fenêtre est ouverte, NMOS peut brancher le flux, le Routage
// changer ce qui l'alimente, un interrupteur l'allumer : rien de cela n'est repris.
import { same } from '../../edits.ts';

type Row = { id: string };

/** Pareils ; vide, absent et 0 sont la même chose. */
const eq = (a: unknown, b: unknown) => (!a && !b) || same(a, b);
const at = <T extends Row>(list: T[], id: string) => list.find((x) => x.id === id);

/**
 * Les flux `now` une fois le formulaire posé : `want`, ce qu'il montre ; `was`, les flux à son
 * ouverture ; `last`, ce qu'il a posé la fois d'avant (un champ remis à la main revient comme à
 * l'ouverture). `keep` : les champs qui ne sont pas à lui, sauf pour un flux qu'il crée.
 */
export function mergeForm<T extends Row>(now: T[], was: T[], want: T[], last: T[], keep: (keyof T)[] = []): T[] {
  const out = want.map((w) => {
    const b = at(was, w.id);
    const c = at(now, w.id);
    if (!b && !c) return w;
    const l = at(last, w.id);
    const o = { ...(c ?? b)! };
    for (const k of Object.keys(w) as (keyof T)[]) {
      if (c && keep.includes(k)) continue;
      if (!b || !eq(w[k], b[k])) o[k] = w[k];
      else if (l && !eq(l[k], b[k])) o[k] = b[k];
    }
    return o;
  });
  // Ajoutés ailleurs entre-temps : gardés.
  return [...out, ...now.filter((x) => !at(want, x.id) && !at(was, x.id) && !at(last, x.id))];
}

/** Les flux `now` sans ce que le formulaire y a posé (`last`) : ces champs comme à l'ouverture. */
export function undoForm<T extends Row>(now: T[], was: T[], last: T[], keep: (keyof T)[] = []): T[] {
  const out = was.flatMap((b) => {
    const c = at(now, b.id);
    const l = at(last, b.id);
    // Retiré par le formulaire : remis ; retiré ailleurs : il le reste.
    if (!c) return l ? [] : [structuredClone(b)];
    if (!l) return [c];
    const o = { ...c };
    for (const k of Object.keys(l) as (keyof T)[]) if (!keep.includes(k) && !eq(l[k], b[k])) o[k] = structuredClone(b[k]);
    return [o];
  });
  return [...out, ...now.filter((x) => !at(was, x.id) && !at(last, x.id))];
}
