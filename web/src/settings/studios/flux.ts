// Le bloc d'un studio dans l'onglet Flux, sans React (testé par `npm test`) : ses entrées et ses sorties rangées par
// usage, sous un titre ; ce qui va à Strata Call est montré à part.
import { t } from '@strata/ui';
import type { PluginNode, Scope } from '../routing/model';
import { camPort, EXTRAS, extraPort, type StudioDoc } from './model.ts';

const CALL = 'call';
const ORDER = ['camera', 'audio', 'graphics', 'other', 'back'];
/** Le retour vers un invité de Call (`o:studio/ch:retour-2`, `o:studio/ch:s2.retour-2`) : son canal. */
export const returnOf = (port: string): string => /\/ch:(?:[^/]*\.)?retour-(\d+)$/.exec(port)?.[1] ?? '';

/** La carte d'un studio : ses ports rangés, sans ceux de Call. */
export function studioCard(p: PluginNode, s: StudioDoc): PluginNode {
  const kind = new Map<string, string>([...s.cameras.map((c) => [camPort(p.plugin, c.id), 'camera'] as const), ...(s.lines ?? []).map((l) => [camPort(p.plugin, l.id), l.kind] as const), ...EXTRAS.map((k) => [extraPort(p.plugin, s.id, k), 'back'] as const)]);
  const role = (port: string) => kind.get(port) ?? 'other';
  const inputs = p.inputs.map((i) => ({ ...i, role: i.add ? undefined : role(i.port), group: role(i.port) })).filter((i) => i.role !== CALL);
  inputs.sort((a, b) => ORDER.indexOf(a.group) - ORDER.indexOf(b.group));
  const wall = (id: string) => /(^|\.)set-/.test(id);
  const outputs = p.outputs.filter((o) => !returnOf(o.port)).map((o) => ({ ...o, group: wall(o.id) ? 'audio' : 'camera' }));
  outputs.sort((a, b) => Number(wall(a.id)) - Number(wall(b.id)));
  const has = (g: string) => inputs.some((i) => i.group === g);
  const screens = outputs.some((o) => wall(o.id));
  const names: Record<string, string> = { camera: t('Cameras'), audio: t('Audio inputs'), graphics: t('Graphics channels'), other: t('Other sources'), back: t('Returns of the mixer') };
  const titles = Object.fromEntries(ORDER.map((g): [string, [string, string]] => [g, [has(g) ? names[g] : '', g === 'camera' ? t('Programmes') : g === 'audio' && screens ? t('Set screens') : '']]));
  return { ...p, inputs, outputs, titles };
}

/** Sans les ports de Strata Call, sauf ceux qui sont reliés ailleurs que sur un de ses canaux. */
export function withoutCall(b: Scope): Scope {
  const ports = new Set(b.plugins.flatMap((p) => p.inputs.map((i) => i.port)));
  const routes = Object.fromEntries(Object.entries(b.routes).filter(([to, from]) => ports.has(to) || !(to.startsWith(`i:${CALL}/`) || returnOf(from))));
  const fed = new Set(Object.values(routes));
  return {
    ...b,
    routes,
    sources: b.sources.filter((s) => s.owner?.plugin !== CALL || fed.has(s.id)),
    dests: b.dests.filter((d) => d.owner?.plugin !== CALL),
  };
}
