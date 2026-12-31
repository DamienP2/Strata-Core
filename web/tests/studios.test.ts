// La page Studios : les sources lues dans le Routage, ce qu'« Enregistrer » envoie. `npm test`.
import assert from 'node:assert';
import type { Graph } from '../src/settings/routing/model.ts';
import { indexGraph, scopeTo } from '../src/settings/routing/model.ts';
import { allPorts, allFlows } from '../src/settings/stations/model.ts';
import { addPlayer, blank, bodyOf, carry, docOf, dropMics, dropPlayer, linesOf, losing, setPlayer, todo, ranges, unlinked, voices, extraPort, freeNumber, linksOf, othersOf, screenPort, wrong, type Fixture, type Studio, type StudiosState } from '../src/settings/studios/model.ts';
import { angleOf, around, facing, radioPlaces, lampKind, lampSpot, modelOf, moodOf, placedLamps, shade, spread } from '../src/settings/studios/plateau/set.ts';
import { misplaced, MODELS, pieces, room } from '../src/settings/studios/fixtures.ts';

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
  const { output: _o, extra: _e, sends: _s, cameras: _c, ...x } = blank(id, n, name);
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
// Les retours du mélangeur : leurs entrées sont celles du studio, tant qu'il en a un.
const more = structuredClone(doc);
more.studios[0].extra = { mpgm: 's:sdi/2', mclean: '' };
more.studios[1].extra = { mpgm: '', mclean: 's:sdi/3' };
assert.deepEqual(linksOf(more, doc, 'studio', () => ''), [
  { to: 'i:studio/b-mclean', from: 's:sdi/3' },
]);
assert.equal(extraPort('studio', 'b', 'mpgm'), 'i:studio/b-mpgm');
const mixer = structuredClone(doc.studios[1].mixer);
for (const [n, w] of [[2, 'c2'], [1, 'c2'], [9, 'mics'], [8, 'mics'], [3, 'in:pc'], [3, '']] as [number, string][]) carry(mixer, n, '', w);
assert.deepEqual(mixer.inputs.map((p) => [p.n, p.what]), [[1, 'c2'], [8, 'mics'], [9, 'mics']]);
assert.deepEqual(linksOf(doc, doc, 'studio', () => ''), []);
// L'ordinateur d'avant est une source comme une autre ; celles d'un studio, sans ses caméras, ses retours ni les invités.
const old = structuredClone(state);
old.studios[1].mixer.inputs = [{ n: 4, key: '', what: 'pc' }];
assert.equal(docOf(old, g).studios[1].mixer.inputs[0].what, 'in:b-pc');
const port = (id: string) => ({ port: `i:studio/${id}`, id, name: id, kinds: [], busy: false, locked: false });
const wired = {
  nodes: [{ id: 'p:studio/b', type: 'plugin', plugin: 'studio', block: 'b', inputs: ['c2', 'b-pc', 'b-mpgm', 'x', 'free', 'guest', 'desk'].map(port), outputs: [] }, { id: 's:desk', type: 'source', audioOnly: true }],
  links: [['c2', 's:1'], ['b-pc', 's:2'], ['b-mpgm', 's:3'], ['x', 's:4'], ['guest', 'o:call/ch:1'], ['desk', 's:desk']].map(([to, from]) => ({ from, to: `i:studio/${to}`, kind: 'input' })),
} as unknown as Graph;
assert.deepEqual(othersOf(wired, 'studio', { ...doc.studios[1], lines: null }).map((o) => o.id), ['b-pc', 'x']);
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

// L'équipement : ce qui est prévu et pas relié, ce qu'on perdrait en baissant un nombre, les voies d'une console.
const eq = structuredClone(doc.studios[0]);
const line = (id: string, kind: 'audio' | 'call' | 'graphics' | 'other', source = '') => ({ id, kind, name: `${kind} 1`, first: 0, last: 0, source });
eq.lines = [line('son', 'audio', 's:son'), line('inv', 'call'), line('hab', 'graphics'), line('pc', 'other')];
eq.mics = [{ input: 'son', channel: 2 }, { input: 'c1', channel: 0 }];
const usual = (k: string) => (n: number) => `${k} ${n}`;
assert.equal(unlinked(eq), 3);
assert.deepEqual(othersOf(g, 'studio', eq), [{ id: 'pc', name: 'other 1' }]);
assert.deepEqual([losing(eq, 'audio', usual('audio')), losing(eq, 'call', usual('call')), losing(eq, 'cameras', usual('c'))], ['audio 1', null, 'Claire']);
eq.lines = eq.lines.slice(1);
dropMics(eq);
assert.deepEqual(eq.mics, [{ input: '', channel: 0 }, { input: 'c1', channel: 0 }]);
assert.deepEqual([voices({ first: 9, last: 11 }, 16), ranges(4)], [[9, 10, 11], [[1, 4], [1, 2], [3, 4], [1, 1], [2, 2], [3, 3], [4, 4]]]);

// Les onglets : ce qui manque dans chacun ; un player va avec l'entrée de son image.
eq.lines = [line('inv', 'call'), line('pc', 'other', 's:pc')];
eq.mixer = { ...eq.mixer, kind: 'atem', inputs: [] };
addPlayer(eq, 'Player 1');
const play = eq.players[0].id;
assert.deepEqual([todo(eq).calls, todo(eq).cameras, todo(eq).players], [1, 0, 1]);
setPlayer(eq, play, (p) => void ((p.channel = 'A'), (p.name = 'Jingles')));
assert.deepEqual([linesOf(eq, 'player')[0].source, linesOf(eq, 'player')[0].name, todo(eq).players], ['o:air/ch:A', 'Jingles', 0]);
setPlayer(eq, play, (p) => void ((p.kind = 'vmix'), (p.address = '10.0.0.4')));
assert.deepEqual([linesOf(eq, 'player')[0].source, todo(eq).players], ['', 1]);
// Son image est sur le mélangeur : rien à relier au serveur.
carry(eq.mixer, 6, '', `deck:${play}`);
assert.equal(todo(eq).players, 0);
dropPlayer(eq);
assert.deepEqual([eq.players, linesOf(eq, 'player'), eq.mixer.inputs], [[], [], []]);
// Ce qu'il envoie, et ce que reçoit une voie de Strata Air qui enregistre.
const sent = structuredClone(doc);
sent.studios[1].sends = { 'd:o3': 'o:studio/ch:b.pgm', 'i:call/2': 'o:studio/ch:b.clean' };
sent.studios[1].recorders = [{ id: 'r', kind: 'air', name: 'R', channel: '3', profile: '', address: '', user: '', password: '', records: 'pgm', aux: 0 }];
assert.deepEqual(linksOf(sent, doc, 'studio', () => ''), [
  { to: 'd:o3', from: 'o:studio/ch:b.pgm' },
  { to: 'i:call/2', from: 'o:studio/ch:b.clean' },
  { to: 'i:air/3', from: 'o:studio/ch:b.pgm' },
]);
assert.deepEqual(linksOf(doc, sent, 'studio', () => ''), [{ to: 'd:o3', from: '' }, { to: 'i:call/2', from: '' }]);
assert.equal(unlinked(sent.studios[1]), 1);

// Le plan d'adressage : les places libres, les chevauchements, la grille.
const fx = (id: string, address: number, n: number, universe = 1): Fixture => ({ id, name: id, model: '', universe, address, channels: Array(n).fill('dim'), white: [2700, 6500], shape: '', x: 0, y: 0, z: 0, aim: '' });
const plan = [fx('a', 1, 7), fx('b', 20, 2), fx('c', 1, 1, 2)];
assert.deepEqual([room(plan, 1, 7), room(plan, 1, 13), room(plan, 2, 512), room(plan, 3, 512)], [8, 22, 0, 1]);
assert.deepEqual([misplaced(fx('d', 7, 1), plan), misplaced(fx('d', 8, 12), plan), misplaced(fx('d', 510, 4), plan), misplaced(fx('d', 1, 1, 3), plan)], [true, false, true, false]);
assert.deepEqual(pieces(fx('d', 31, 4), 32), [{ row: 0, col: 30, n: 2 }, { row: 1, col: 0, n: 2 }]);
assert.ok(Object.values(MODELS).flat().every((x) => x.channels.every((c) => /^(dim|cct|gm|x|r|g|b|w|\d+)$/.test(c)) && (!x.channels.includes('cct') || x.white)));
const lit = structuredClone(doc);
lit.studios[0].lights = { ...lit.studios[0].lights, kind: 'node', fixtures: plan };
assert.equal(wrong(lit), null);
lit.studios[0].lights.fixtures = [...plan, fx('d', 3, 1)];
assert.equal(wrong(lit), 'channels');
lit.studios[0].lights = { ...lit.studios[0].lights, kind: 'cuecore', scenes: [{ id: 'x', name: 'Débat', sequence: 1, cue: '', fade: 0, looks: [] }] };
assert.equal(wrong(lit), 'cue');

// Le plateau : la place de chacun, celle qu'on n'a pas encore donnée, ce que donne une ambiance.
const table = { shape: 'round' as const, size: 2, depth: 1 };
const near = (p: { x: number; z: number }) => [p.x, p.z].map((v) => Math.round(v * 100) / 100 + 0);
assert.deepEqual([near(around(table, 0, 0.5)), near(around(table, 90, 0)), near(around({ ...table, shape: 'rect' }, 90, 0.5))], [[1.5, 0], [0, 1], [0, 1]]);
assert.deepEqual([angleOf(0, -2), angleOf(1, 0)], [270, 0]);
assert.deepEqual([spread(1), spread(4)], [[214], [139, 189, 239, 289]]);
assert.ok(new Set(spread(12)).size === 12 && spread(12).every((a) => a >= 0 && a < 360));
assert.deepEqual([lampKind('ARRI SkyPanel (mode 2, CCT)'), lampKind('Aputure LS 600x Pro'), lampKind('Astera Titan / Helios / Nyx (Dim RGB)')], ['panel', 'spot', 'tube']);
// La table radio : le grand bout à l'opposé de son angle, cinq places au bord, qui tournent avec elle.
const radio = { shape: 'radio' as const, size: 2.6, depth: 1.7, turn: 0 };
assert.deepEqual([near(around(radio, 180, 0)), near(around(radio, 0, 0.5)), near(around({ ...radio, turn: 90 }, 270, 0))], [[-1.3, 0], [1.8, 0], [0, -1.3]]);
assert.deepEqual([radioPlaces(9, 45).length, radioPlaces(2, 45)], [5, [225, 147]]);
assert.deepEqual([facing({ x: 0, z: 0 }, { x: 0, z: 2 }), facing({ x: 0, z: 0 }, { x: -1, z: 0 })], [0, 270]);
const st = blank('s', 9, 'Neuf');
const bare = modelOf(st, [], {}, (f) => f);
assert.ok(bare.lamps.length > 4 && bare.lamps.every((l) => l.ghost) && bare.decor === null);
st.lights = { ...st.lights, kind: 'node', fixtures: [{ ...fx('p', 1, 1), model: 'ARRI SkyPanel (mode 2, CCT)' }, { ...fx('q', 2, 1), x: 1, y: 2, z: 3, aim: 'left' }] };
const [free, set] = placedLamps(st);
assert.deepEqual([[free.x, free.y, free.z], [set.x, set.y, set.z, set.to]], [Object.values(lampSpot('panel', 0)), [1, 2, 3, [-3.4, 1.2, 3]]]);
assert.deepEqual(moodOf(st, [{ fixture: 'q', level: 50, white: 6600, color: '#ff0000' }]).q, { v: 0.5, c: shade({ channels: ['dim'] }, { color: '', white: 0 }) });
console.log('plateau: ok');
