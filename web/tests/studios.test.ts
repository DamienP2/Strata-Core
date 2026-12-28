// La page Studios : les sources lues dans le Routage, ce qu'« Enregistrer » envoie. `npm test`.
import assert from 'node:assert';
import type { Graph } from '../src/settings/routing/model.ts';
import { indexGraph, scopeTo } from '../src/settings/routing/model.ts';
import { allPorts, allFlows } from '../src/settings/stations/model.ts';
import { blank, bodyOf, carry, docOf, extraPort, freeNumber, linksOf, screenPort, wrong, type Studio, type StudiosState } from '../src/settings/studios/model.ts';

const inp = (id: string, add = false) => ({ port: `i:studio/${id}`, id, name: id, kinds: [], busy: false, locked: false, ...(add ? { add } : {}) });
const out = (id: string) => ({ port: `o:studio/ch:${id}`, kind: 'channel' as const, id, name: id, many: true, feed: 'x' });
const card = (block: string, label: string, inputs: ReturnType<typeof inp>[], outputs: ReturnType<typeof out>[]) => ({ id: `p:studio/${block}`, type: 'plugin' as const, plugin: 'studio', block, label, icon: '', state: 'active' as const, cause: '', inputs, outputs, multiple: true });
const g = {
  nodes: [
    { id: 's:sdi/1', type: 'source', key: 'sdi/1', kind: 'sdi', label: 'Cam 1', state: 'active', cause: '', nmos: false, feed: 'sdi/1' },
    card('studio', 'Plateau', [inp('c1'), inp('+studio', true)], [out('pgm'), out('screen')]),
    card('b', 'Podcast', [inp('c2'), inp('+b', true)], [out('b.pgm'), out('b.screen')]),
    { id: 'd:o1', type: 'destination', dest: 'o1', kind: 'sdi', label: 'SDI 1', state: 'active', cause: '', enabled: true, audioOnly: false, nmos: false },
  ],
  links: [
    { from: 's:sdi/1', to: 'i:studio/c1', kind: 'input', state: 'active' },
    { from: 'o:studio/ch:b.screen', to: 'd:o1', kind: 'plugin', state: 'active' },
  ],
} as unknown as Graph;
const none = { port: 0, user: '', password: '' };
const core = (id: string, n: number, name: string): Studio => {
  const { output: _o, extra: _e, cameras: _c, ...x } = blank(id, n, name);
  return { ...x, cameras: [] };
};
const state: StudiosState = {
  app: 'studio',
  studios: [
    { ...core('studio', 1, 'Plateau'), computer: true, cameras: [{ id: 'c1', kind: 'ptz', name: 'Claire', address: '10.0.0.1', ...none }], screen: 'web' },
    { ...core('b', 2, 'Podcast'), mixer: { kind: 'atem', address: '10.0.0.9', inputs: [] }, cameras: [{ id: 'c2', kind: 'fixed', name: 'Large', address: '', ...none }], screen: 'output' },
  ],
};
const doc = docOf(state, g);
assert.deepEqual([doc.studios[0].cameras[0].source, doc.studios[1].cameras[0].source, doc.studios[0].output, doc.studios[1].output], ['s:sdi/1', '', '', 'd:o1']);
assert.deepEqual(bodyOf(doc), state.studios);
assert.equal(screenPort(g, 'studio', 'studio'), 'o:studio/ch:screen');

const next = structuredClone(doc);
next.studios[0].cameras = [];
next.studios[1].cameras[0].source = 's:sdi/1';
next.studios[1].screen = 'web';
next.studios[0].screen = 'output';
next.studios[0].output = 'd:o2';
// Une caméra retirée n'est pas déliée : son entrée part avec elle.
assert.deepEqual(linksOf(next, doc, 'studio', (id) => screenPort(g, 'studio', id)), [
  { to: 'd:o2', from: 'o:studio/ch:screen' },
  { to: 'i:studio/c2', from: 's:sdi/1' },
  { to: 'd:o1', from: '' },
]);
// L'ordinateur, les retours du mélangeur : leurs entrées sont celles du studio, tant qu'il les a.
const more = structuredClone(doc);
more.studios[0].extra = { pc: 's:sdi/1', mpgm: 's:sdi/2', mclean: '' };
more.studios[1].extra = { pc: 's:sdi/1', mpgm: '', mclean: 's:sdi/3' };
assert.deepEqual(linksOf(more, doc, 'studio', () => ''), [
  { to: 'i:studio/pc', from: 's:sdi/1' },
  { to: 'i:studio/b-mclean', from: 's:sdi/3' },
]);
assert.equal(extraPort('studio', 'b', 'pc'), 'i:studio/b-pc');
const mixer = structuredClone(doc.studios[1].mixer);
for (const [n, w] of [[2, 'c2'], [1, 'c2'], [9, 'mics'], [8, 'mics'], [3, 'pc'], [3, '']] as [number, string][]) carry(mixer, n, '', w);
assert.deepEqual(mixer.inputs.map((p) => [p.n, p.what]), [[1, 'c2'], [8, 'mics'], [9, 'mics']]);
assert.deepEqual(linksOf(doc, doc, 'studio', () => ''), []);
assert.equal(freeNumber(doc), 3);
assert.equal(wrong(doc), null);
for (const [fn, w] of [[(d) => (d.studios[1].number = 1), 'numbers'], [(d) => (d.studios[1].number = 0), 'number'], [(d) => (d.studios[1].name = ' plateau'), 'names'], [(d) => (d.studios[0].cameras[0].name = ''), 'name']] as [(d: typeof doc) => unknown, string][]) {
  const d = structuredClone(doc);
  fn(d);
  assert.equal(wrong(d), w);
}

// Le Routage d'un studio : son bloc seul ; du plugin entier : ses blocs.
const ix = indexGraph(g);
const x = { ix, sources: g.nodes.filter((n) => n.type === 'source'), plugins: g.nodes.filter((n) => n.type === 'plugin'), dests: g.nodes.filter((n) => n.type === 'destination'), routes: { 'i:studio/c1': 's:sdi/1', 'd:o1': 'o:studio/ch:b.screen' }, readers: [] } as unknown as Parameters<typeof scopeTo>[0];
assert.deepEqual(Object.keys(scopeTo(x, 'studio', 'b').routes), ['d:o1']);
assert.deepEqual(scopeTo(x, 'studio').plugins.map((p) => p.block), ['studio', 'b']);
assert.equal(ix.get('i:studio/c1')?.node, 'p:studio/studio');
assert.equal(ix.get('o:studio/ch:b.pgm')?.full, 'Podcast · b.pgm');

// Les postes : les canaux de tous les studios, chacun au nom du sien.
const apps = [{ id: 'studio', name: 'Studio', icon: '', prep: ['outputs' as const] }];
assert.deepEqual(allPorts(g, apps, allFlows(g, apps)).studio.map((p) => p.name), ['Plateau · pgm', 'Plateau · screen', 'Podcast · b.pgm', 'Podcast · b.screen']);
console.log('studios: ok');
