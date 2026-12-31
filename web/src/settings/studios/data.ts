// Les studios (réglages du plugin) : lire et écrire (le réglage `studios`, changes/kinds.ts). La source d'une
// caméra et la sortie de l'écran de contrôle sont des liens du Routage : faits juste après.
import { t } from '@strata/ui';
import { api } from '../../api';
import type { Graph } from '../routing/model';
import { bodyOf, docOf, idleTapes, linksOf, screenPort, wrong, type StudiosDoc, type StudiosState } from './model';

export interface Snap {
  state: StudiosState;
  graph: Graph;
}

/** Le nom de ce que désigne un port ou un poste, pour le récapitulatif. */
const names = new Map<string, string>();
export const noteNames = (l: Iterable<readonly [string, string]>) => {
  for (const [k, v] of l) names.set(k, v);
};
export const nameOf = (v: unknown) => (typeof v === 'string' && (names.get(v) || CHOICES[v]?.())) || v;
/** Les choix d'un studio : à l'allumage et à la fin, les appareils. */
export const CHOICES: Record<string, () => string> = {
  show: () => t('The ambiance of the show'),
  on: () => t('Switched on'),
  off: () => t('Switched off'),
  standby: () => t('Back in place, on standby'),
  home: () => t('Back in place'),
  'cameras.on': () => t('On, at the framing of the show'),
  open: () => t('Not muted'),
  cut: () => t('Muted'),
  check: () => t('Free space checked'),
  cue: () => t('First clip ready'),
  copy: () => t('Stopped, files copied'),
  stop: () => t('Stopped'),
  air: () => 'Strata Air',
  hyperdeck: () => 'HyperDeck',
  vmix: () => 'vMix',
  atem: () => 'ATEM',
  mixer: () => t('Mixer'),
  samsung: () => 'Samsung',
  lg: () => 'LG',
  sony: () => 'Sony Bravia',
  pjlink: () => 'PJLink',
  ptz: () => t('Motorized'),
  fixed: () => t('Fixed'),
};

export function snapDoc(s: Snap): StudiosDoc {
  noteNames(s.graph.nodes.flatMap((n) => (n.type === 'plugin' ? [...n.outputs, ...n.inputs].map((o) => [o.port, `${n.label} · ${o.name}`] as const) : [[n.id, n.label] as const])));
  return docOf(s.state, s.graph);
}

export async function readStudios(): Promise<{ doc: StudiosDoc; ctx: Snap }> {
  const [state, graph] = await Promise.all([api<StudiosState>('GET', '/api/studios'), api<Graph>('GET', '/api/flows/graph')]);
  const ctx = { state, graph };
  return { doc: snapDoc(ctx), ctx };
}

export const whyWrong = (d: StudiosDoc): string | null => {
  const w = wrong(d);
  return w && { number: t('A studio number goes from 1 to 999'), numbers: t('Each studio needs its own number'), name: t('A name is missing'), names: t('Each studio needs its own name'), channels: t('Two fixtures use the same channels, or one goes past 512'), cue: t('An ambiance has no cue') }[w];
};

export async function writeStudios(next: StudiosDoc, base: StudiosDoc, s: Snap) {
  const why = whyWrong(next);
  if (why) throw new Error(why);
  const app = s.state.app ?? '';
  await api('PUT', '/api/studios', { studios: bodyOf(next) });
  const wanted = linksOf(next, base, app, () => '');
  if (!wanted.length && !next.studios.some((x) => x.recorders.some((r) => r.kind === 'air' && r.channel))) return;
  // Relu : un studio nouveau a maintenant son canal.
  const graph = await api<Graph>('GET', '/api/flows/graph');
  const links = linksOf(next, base, app, (id) => screenPort(graph, app, id));
  for (const l of [...links, ...idleTapes(next, graph, app).filter((l) => !links.some((x) => x.to === l.to))]) {
    // Une sortie du serveur pas encore là : rien à relier.
    if (l.to.startsWith('d:') && !l.from && !base.studios.some((x) => x.output === l.to)) continue;
    await api('POST', '/api/flows/link', { ...l, force: true });
  }
}
