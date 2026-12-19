// Le routage source → destination, fait seulement dans Flux › Gestion des flux › Sorties (Routing.tsx) :
// un document en attente (changes/kinds.ts, `routes`) qui dit, pour chaque destination, ce qui
// l'alimente. Une destination : une sortie du serveur (son id de `/api/destinations`) ou une entrée
// d'un plugin (`in:<plugin>/<entrée>`). Ce qui l'alimente, codé :
// - `s:<flux>` : une source du serveur (une sortie : le flux envoyé, `/api/destinations/feed` ; une
//   entrée d'un plugin : la clé de la source, `/api/apps/<id>/inputs/<entrée>`) ;
// - `p:<plugin>:<canal>` : un canal d'un plugin (une sortie seulement, `/api/apps/<id>/outputs`) ;
// - `` : rien.
// Sans React : testé par `npm test`.

/** Une sortie, comme `/api/destinations` la donne (ce qu'il en faut ici). */
export interface OutRef {
  id: string;
  name: string;
  plugin: string;
  channel: string;
  source: string;
}

/** Une entrée d'un plugin, comme `/api/destinations/inputs` la donne. */
export interface PluginInput {
  plugin: string;
  id: string;
  name: string;
  source: string;
  kinds: string[];
  relay: boolean;
  busy: boolean;
  locked: boolean;
}

/** Une source qu'une entrée d'un plugin peut prendre (`flow` : son image ; `<plugin>/…` : écrite par lui). */
export interface InputSource {
  key: string;
  label: string;
  kind: string;
  video: boolean;
  audio: boolean;
  relay: boolean;
  flow: string | null;
}

export interface RoutesDoc {
  /** Destination → ce qui l'alimente (le seul champ changé). */
  to: Record<string, string>;
  /** Le nom de chaque destination et de chaque valeur, pour le récapitulatif. */
  names: Record<string, string>;
  labels: Record<string, string>;
}

export const inputId = (plugin: string, id: string) => `in:${plugin}/${id}`;
export const isInput = (id: string) => id.startsWith('in:');

/** `in:<plugin>/<entrée>` → le plugin et l'entrée. */
export function parseInput(id: string): { plugin: string; input: string } | null {
  const m = /^in:([^/]+)\/(.+)$/.exec(id);
  return m ? { plugin: m[1], input: m[2] } : null;
}

/** `p:<plugin>:<canal>` → le plugin et le canal. */
export function parseChannel(v: string): { plugin: string; channel: string } | null {
  if (!v.startsWith('p:')) return null;
  const rest = v.slice(2);
  const i = rest.indexOf(':');
  return i < 0 ? { plugin: rest, channel: '' } : { plugin: rest.slice(0, i), channel: rest.slice(i + 1) };
}

export const channelValue = (plugin: string, channel: string) => `p:${plugin}:${channel}`;
export const sourceValue = (x: string) => (x ? `s:${x}` : '');
/** Le flux ou la clé d'une valeur `s:` (vide sinon). */
export const sourceOf = (v: string) => (v.startsWith('s:') ? v.slice(2) : '');

/** Ce qui alimente une sortie. */
export const outValue = (d: Pick<OutRef, 'plugin' | 'channel' | 'source'>) => (d.plugin ? channelValue(d.plugin, d.channel) : sourceValue(d.source));

/** Le document d'après le serveur. */
export function routesDoc(outs: OutRef[], inputs: PluginInput[], labels: Record<string, string> = {}, pluginName: (id: string) => string = (x) => x): RoutesDoc {
  const to: Record<string, string> = {};
  const names: Record<string, string> = {};
  for (const d of outs) {
    to[d.id] = outValue(d);
    names[d.id] = d.name;
  }
  for (const i of inputs) {
    const id = inputId(i.plugin, i.id);
    to[id] = sourceValue(i.source);
    names[id] = `${pluginName(i.plugin)} · ${i.name || i.id}`;
  }
  return { to, names, labels };
}

/** Une écriture : une route de l'API et son corps. */
export interface Call {
  method: 'PUT';
  path: string;
  body: Record<string, unknown>;
}

const enc = encodeURIComponent;

/**
 * Ce qu'il faut envoyer pour passer de `was` à `now` (`many` : le canal prend plusieurs sorties).
 * Dans l'ordre : ce qui libère d'abord (une sortie ou une entrée vidée, une sortie qui prend une
 * source), puis les canaux des plugins (chacun avec toutes ses sorties), puis les entrées qui prennent
 * une source. Tout avec `force` : le remplacement a été demandé, puis enregistré.
 */
export function plan(was: Record<string, string>, now: Record<string, string>): Call[] {
  const changed = Object.keys(now).filter((id) => now[id] !== (was[id] ?? ''));
  const first: Call[] = [];
  const last: Call[] = [];
  const channels = new Set<string>();
  for (const id of changed) {
    const v = now[id] ?? '';
    const inp = parseInput(id);
    if (inp) {
      const call: Call = { method: 'PUT', path: `/api/apps/${enc(inp.plugin)}/inputs/${enc(inp.input)}`, body: { source: sourceOf(v), force: true } };
      (v ? last : first).push(call);
    } else if (v.startsWith('p:')) channels.add(v);
    else first.push({ method: 'PUT', path: '/api/destinations/feed', body: { id, source: sourceOf(v), force: true } });
  }
  const mid: Call[] = [...channels].map((v) => {
    const c = parseChannel(v)!;
    const outputs = Object.keys(now).filter((id) => !isInput(id) && now[id] === v);
    return { method: 'PUT', path: `/api/apps/${enc(c.plugin)}/outputs`, body: { channel: c.channel, outputs, force: true } };
  });
  return [...first, ...mid, ...last];
}

/** Les destinations qui reçoivent une valeur (sauf `but`). */
export const receivers = (to: Record<string, string>, v: string, but?: string) => (v ? Object.keys(to).filter((id) => id !== but && to[id] === v) : []);
