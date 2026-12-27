// Les rubriques des droits d'un plugin, sans React ni appel au Core (testé seul).
import type { RightDecl } from './AppSettings';

/** Le droit d'accès d'une rubrique : `<x>.access` (ou `access`), ou nommé « Accès » (comme le Core). */
export function isAccess(r: RightDecl): boolean {
  return r.id === 'access' || r.id.endsWith('.access') || ['accès', 'access'].includes(r.name.trim().toLowerCase());
}

/**
 * Les rubriques de l'appli, à l'écran. Une seule : ni en-tête ni droit d'accès (il suit l'accès du
 * groupe à l'appli, donné par le Core). Plusieurs : l'interrupteur de l'en-tête est l'accès à la
 * rubrique (sans droit d'accès : tous ses droits).
 */
export function rubricsOf(rights: RightDecl[]) {
  const out: { name: string; access?: RightDecl; list: RightDecl[] }[] = [];
  for (const r of rights) {
    // L'accès à l'appli entière (sans rubrique, quand elle en a) : il suit l'accès du groupe.
    if (!r.group && isAccess(r) && rights.some((x) => x.group)) continue;
    const name = r.group ?? '';
    let g = out.find((x) => x.name === name);
    if (!g) out.push((g = { name, list: [] }));
    if (isAccess(r) && !g.access) g.access = r;
    else g.list.push(r);
  }
  return out;
}
