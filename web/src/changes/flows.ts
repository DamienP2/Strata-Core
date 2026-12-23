// Les flux (Entrées, Sorties, Mires) dans les changements en attente (sans React : `npm test`) : ceux
// créés mais pas encore enregistrés, et ce qui reste en attente quand un flux est supprimé. Un flux
// est désigné comme dans le graphe du Routage : `s:<clé>` ou `d:<id>`.
import { same, type Edit, type Seg } from '../edits.ts';
import type { Change } from './store';

type Obj = { id: string } & Record<string, unknown>;

/** L'objet des réglages d'un flux : son document, sa liste, son id (un groupe pour un flux 2110). */
export interface FlowAt {
  kind: 'hardware' | 'streams' | 'patterns';
  list: string;
  id: string;
  /** ST 2110 : reçu ou envoyé (les essences d'un groupe). */
  dir?: 'input' | 'output';
}

/** Où est réglé un flux ; null : il ne se supprime pas (un port SDI, le flux d'un plugin, AES67). */
export function flowAt(node: string): FlowAt | null {
  const cut = (s: string, p: string) => (s.startsWith(p) && s.length > p.length ? s.slice(p.length) : null);
  const key = cut(node, 's:');
  if (key) {
    const rx = cut(key, '2110in/');
    if (rx) return { kind: 'hardware', list: 'flows', id: rx, dir: 'input' };
    const ndi = cut(key, 'ndi-in/');
    if (ndi) return { kind: 'hardware', list: 'ndiInputs', id: ndi };
    const ip = cut(key, 'stream-in/');
    if (ip) return { kind: 'streams', list: 'inputs', id: ip };
    const gen = cut(key, 'pattern/');
    return gen ? { kind: 'patterns', list: 'generators', id: gen } : null;
  }
  const dest = cut(node, 'd:');
  if (!dest) return null;
  const tx = cut(dest, '2110:');
  if (tx) return { kind: 'hardware', list: 'flows', id: tx, dir: 'output' };
  const ndi = cut(dest, 'ndi:');
  if (ndi) return { kind: 'hardware', list: 'ndiOutputs', id: ndi };
  return dest.startsWith('sdi:') ? null : { kind: 'streams', list: 'outputs', id: dest };
}

/** Un flux créé, pas encore enregistré. */
export interface Draft {
  node: string;
  /** Comme dans le graphe : `2110`, `ndi`, `ip`, `mire`. */
  kind: string;
  label: string;
  audioOnly: boolean;
}

/** Les objets qu'un champ changé ajoute à la liste `list`. */
function added(e: Edit, list: string): Obj[] {
  if (e.path[0] !== list) return [];
  if (e.path.length === 2 && typeof e.path[1] === 'object') return e.base === undefined && e.value ? [e.value as Obj] : [];
  if (e.path.length !== 1 || !Array.isArray(e.value)) return [];
  const was = new Set((Array.isArray(e.base) ? (e.base as Obj[]) : []).map((x) => x.id));
  return (e.value as Obj[]).filter((x) => !was.has(x.id));
}

const groupOf = (f: Obj) => (f.group as string) || f.id;

/** Les flux créés dans ces changements. */
export function draftsOf(changes: Change[]): Draft[] {
  const out: Draft[] = [];
  const all = (kind: string, list: string) => changes.filter((c) => c.kind === kind).flatMap((c) => c.edits.flatMap((e) => added(e, list)));
  const put = (node: string, kind: string, label: unknown, audioOnly = false) => {
    if (!out.some((d) => d.node === node)) out.push({ node, kind, label: String(label || ''), audioOnly });
  };
  const flows = all('hardware', 'flows');
  for (const f of flows) {
    const mine = flows.filter((x) => groupOf(x) === groupOf(f) && x.direction === f.direction);
    put(f.direction === 'input' ? `s:2110in/${groupOf(f)}` : `d:2110:${groupOf(f)}`, '2110', f.name, !mine.some((x) => x.essence === 'video'));
  }
  for (const x of all('hardware', 'ndiInputs')) put(`s:ndi-in/${x.id}`, 'ndi', x.id);
  for (const x of all('hardware', 'ndiOutputs')) put(`d:ndi:${x.id}`, 'ndi', x.name);
  for (const x of all('streams', 'inputs')) put(`s:stream-in/${x.id}`, 'ip', x.name);
  for (const x of all('streams', 'outputs')) put(`d:${x.id}`, 'ip', x.name);
  for (const x of all('patterns', 'generators')) put(`s:pattern/${x.id}`, 'mire', x.name);
  return out;
}

/**
 * Les changements sans ceux qui visent ce flux (supprimé) : ses réglages, son libellé, son logo, ses
 * limites. Ceux des autres flux restent tels quels. `flows` : les flux ST 2110 du serveur (les
 * essences d'un groupe). Rien à retirer : la même liste.
 */
export function withoutFlow(changes: Change[], node: string, flows: Obj[] = []): Change[] {
  const at = flowAt(node);
  if (!at) return changes;
  const drafts = changes.filter((c) => c.kind === 'hardware').flatMap((c) => c.edits.flatMap((e) => added(e, 'flows')));
  const ids = new Set(at.dir ? [...flows, ...drafts].filter((f) => groupOf(f) === at.id && f.direction === at.dir).map((f) => f.id) : [at.id]);
  const mine = (s: Seg | undefined) => typeof s === 'object' && ids.has(s.id);
  const rest = (v: unknown) => (Array.isArray(v) ? (v as Obj[]).filter((x) => !ids.has(x?.id)) : v);
  const strip = (e: Edit): Edit[] => {
    if (e.path[0] !== at.list) return [e];
    if (e.path.length > 1) return mine(e.path[1]) ? [] : [e];
    // Toute la liste en un seul changement : sans lui, avant et après.
    const next = { ...e, base: rest(e.base), value: rest(e.value) };
    return same(next.base ?? [], next.value) ? [] : [next];
  };
  const key = node.startsWith('s:') ? node.slice(2) : null;
  let touched = false;
  const out = changes.flatMap((c) => {
    if (key && c.key === key && (c.kind === 'source' || c.kind.startsWith('source.'))) {
      touched = true;
      return [];
    }
    if (c.kind !== at.kind) return [c];
    const edits = c.edits.flatMap(strip);
    if (same(edits, c.edits)) return [c];
    touched = true;
    return edits.length ? [{ ...c, edits }] : [];
  });
  return touched ? out : changes;
}
