// Ce qu'un groupe peut faire dans chaque plugin, sans React : l'accès au plugin (`visible`,
// `restricted`, `denied` de sa configuration) et les droits qu'il déclare (`rights[groupe]`), rangés
// par rubrique. Accès › Groupes les change en attente (le réglage `group.rights`, changes/kinds.ts) ;
// l'onglet Droits d'un plugin, aussitôt (AppAccess.tsx).
import { api, revOf } from '../api';
import { plainName } from '../icons';
import type { AppConf, ConfView, RightDecl } from './AppSettings';

/** Qui voit l'appli : tous les groupes (liste vide, sans `restricted`) sauf ceux de `denied` (créés
 * après coup), ou ceux de `visible`. */
export function seesOf(conf: AppConf) {
  return (g: string) => (!conf.restricted && conf.visible.length === 0 && !(conf.denied ?? []).includes(g)) || conf.visible.includes(g);
}

export function withSees(c: AppConf, groups: string[], g: string, on: boolean): AppConf {
  const sees = seesOf(c);
  const cur = groups.filter(sees);
  const next = on ? [...new Set([...cur, g])] : cur.filter((x) => x !== g);
  // Tous les groupes : tout le monde (les comptes sans groupe aussi). Sinon l'accès est limité à
  // ceux cochés, même aucun : les administrateurs seuls.
  const { restricted: _, denied: _d, ...rest } = c;
  return next.length === groups.length ? { ...rest, visible: [] } : { ...rest, visible: next, restricted: true };
}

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
    const name = r.group ?? '';
    let g = out.find((x) => x.name === name);
    if (!g) out.push((g = { name, list: [] }));
    if (isAccess(r) && !g.access) g.access = r;
    else g.list.push(r);
  }
  return out;
}

/** Un plugin pour un groupe : son accès et ses droits donnés. */
export interface GroupApp {
  id: string;
  name: string;
  access: boolean;
  rights: string[];
}

/** Le document en attente : un plugin par ligne (une liste par `id`, nommée dans le récapitulatif). */
export interface GroupRights {
  apps: GroupApp[];
}

/** Les droits donnés par défaut (sans réglage pour ce groupe). */
const given = (v: ConfView, g: string) => v.conf.rights[g] ?? (v.manifest.rights ?? []).filter((r) => r.default).map((r) => r.id);

/** Ce que le groupe `g` a dans un plugin, d'après sa configuration. */
export const groupAppOf = (a: { id: string; name: string }, v: ConfView, g: string): GroupApp => ({ id: a.id, name: plainName(a.name), access: seesOf(v.conf)(g), rights: [...given(v, g)] });

/** Les plugins installés et leur configuration. */
export async function readConfs(): Promise<{ app: { id: string; name: string; icon?: string }; view: ConfView }[]> {
  const { apps } = await api<{ apps: { id: string; name: string; icon?: string }[] }>('GET', '/api/apps');
  const all = await Promise.all(apps.map(async (app) => ({ app, view: await api<ConfView>('GET', `/api/apps/${encodeURIComponent(app.id)}/conf`).catch(() => null) })));
  return all.filter((x): x is { app: (typeof apps)[number]; view: ConfView } => !!x.view);
}

export async function readGroupRights(g: string): Promise<GroupRights> {
  return { apps: (await readConfs()).map(({ app, view }) => groupAppOf(app, view, g)) };
}

/** Écrit, plugin par plugin, ce qui a changé depuis la lecture `was` (relu juste avant). */
export async function writeGroupRights(g: string, doc: GroupRights, was: GroupRights) {
  for (const a of doc.apps) {
    const before = was.apps.find((x) => x.id === a.id);
    if (!before) continue;
    const access = a.access !== before.access;
    const rights = JSON.stringify([...a.rights].sort()) !== JSON.stringify([...before.rights].sort());
    if (!access && !rights) continue;
    const path = `/api/apps/${encodeURIComponent(a.id)}/conf`;
    const v = await api<ConfView>('GET', path);
    // Le groupe a été supprimé entre-temps : plus rien à lui donner.
    if (!v.groups.some((x) => x.id === g)) continue;
    let c = structuredClone(v.conf);
    if (access) c = withSees(c, v.groups.map((x) => x.id), g, a.access);
    if (rights) c = { ...c, rights: { ...c.rights, [g]: [...new Set(a.rights)] } };
    await api('PUT', path, c, { rev: revOf(path) });
  }
}
