// Ce qu'un groupe peut faire dans chaque plugin, sans React : l'accès au plugin (`visible`,
// `restricted`, `denied` de sa configuration) et les droits qu'il déclare (`rights[groupe]`), rangés
// par rubrique. Accès › Groupes les change en attente (le réglage `group.rights`, changes/kinds.ts) ;
// l'onglet Droits d'un plugin, aussitôt (AppAccess.tsx).
import { api, revOf } from '../api';
import { plainName } from '../icons';
import type { AppConf, ConfView } from './AppSettings';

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

/** Un plugin pour un groupe : son accès et ses droits donnés. */
export interface GroupApp {
  id: string;
  name: string;
  access: boolean;
  /** Un droit par ligne : le récapitulatif nomme chacun, et deux personnes en changent deux à la fois. */
  can: { id: string; name: string; given: boolean }[];
}

/** Les ids donnés. */
export const givenOf = (a: GroupApp) => a.can.filter((r) => r.given).map((r) => r.id);

/** Le document en attente : un plugin par ligne (une liste par `id`, nommée dans le récapitulatif). */
export interface GroupRights {
  apps: GroupApp[];
}

/** Les droits donnés par défaut (sans réglage pour ce groupe). */
const given = (v: ConfView, g: string) => v.conf.rights[g] ?? (v.manifest.rights ?? []).filter((r) => r.default).map((r) => r.id);

/** Ce que le groupe `g` a dans un plugin, d'après sa configuration. */
export const groupAppOf = (a: { id: string; name: string }, v: ConfView, g: string): GroupApp => ({ id: a.id, name: plainName(a.name), access: seesOf(v.conf)(g), can: (v.manifest.rights ?? []).map((r) => ({ id: r.id, name: r.name, given: given(v, g).includes(r.id) })) });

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
    const rights = a.can.filter((r) => r.given !== !!before.can.find((x) => x.id === r.id)?.given);
    if (!access && !rights.length) continue;
    const path = `/api/apps/${encodeURIComponent(a.id)}/conf`;
    const v = await api<ConfView>('GET', path);
    // Le groupe a été supprimé entre-temps : plus rien à lui donner.
    if (!v.groups.some((x) => x.id === g)) continue;
    let c = structuredClone(v.conf);
    if (access) c = withSees(c, v.groups.map((x) => x.id), g, a.access);
    if (rights.length) {
      const list = given(v, g).filter((x) => !rights.some((r) => r.id === x));
      c = { ...c, rights: { ...c.rights, [g]: [...list, ...rights.filter((r) => r.given).map((r) => r.id)] } };
    }
    await api('PUT', path, c, { rev: revOf(path) });
  }
}
