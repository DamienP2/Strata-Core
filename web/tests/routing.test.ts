// Flux › Routage, sa logique sans React (src/settings/routing/model.ts) : `npm test`.
import assert from 'node:assert';
import {
  linkPlan, planned, scopeTo, unlinkedSources, DST_KINDS, SRC_KINDS, alreadyIn, blocksOf, chainOf, curve, cutsOf, fits, indexGraph, kindOr, kindsOf, legacyRouting, linkClass, livePlugins, loopPath, loops, overlay, portOfDest, portOfHash, portRows, refusal, rounded, routesOf, routingPath, undoOf, usersOf, type DestNode, type Graph, type SourceNode,
} from '../src/settings/routing/model.ts';

const g: Graph = {
  nodes: [
    { id: 's:2110in/cam1', type: 'source', key: '2110in/cam1', kind: '2110', label: 'CAM 1', name: 'CAM 1', state: 'active', cause: '', enabled: true, nmos: false, feed: '2110/cam1' },
    { id: 's:ndi-in/GFX', type: 'source', key: 'ndi-in/GFX', kind: 'ndi', label: 'GFX', name: 'GFX', state: 'standby', cause: 'non reliée', enabled: true, nmos: false, feed: 'ndi-in/GFX' },
    { id: 's:aes67/a', type: 'source', key: 'aes67/a', kind: 'audio', label: 'Son', name: 'Son', state: 'active', cause: '', enabled: true, nmos: false, feed: 'aes67/a', audioOnly: true },
    { id: 's:mxl/z', type: 'source', key: 'mxl/z', kind: 'mxl', label: 'Z', name: 'Z', state: 'active', cause: '', enabled: true, nmos: false, feed: null },
    {
      id: 'p:gfx', type: 'plugin', plugin: 'gfx', label: 'Graphics', icon: 'layers', state: 'active', cause: '',
      inputs: [{ port: 'i:gfx/cam', id: 'cam', name: 'Caméra', kinds: ['video'], busy: false, locked: false }, { port: 'i:gfx/lock', id: 'lock', name: 'Fixe', kinds: [], busy: false, locked: true }],
      outputs: [
        { port: 'o:gfx/ch:pgm', kind: 'channel', id: 'pgm', name: 'PGM', many: false },
        { port: 'o:gfx/src:mxl/x', kind: 'flow', id: 'mxl/x', name: 'Fill', feed: 'uuid:x' },
        { port: 'o:gfx/ch:ndi', kind: 'channel', id: 'ndi', name: 'NDI', many: false, kinds: ['ndi'], feed: 'ndi-out/gfx' },
        { port: 'o:gfx/ch:key', kind: 'channel', id: 'key', name: 'Key', many: true, kinds: ['ndi'], feed: null },
      ],
    },
    { id: 'p:old', type: 'plugin', plugin: 'old', label: 'Ancien', icon: '', state: 'off', cause: 'arrêté', inputs: [], outputs: [{ port: 'o:old/ch:', kind: 'channel', id: '', name: 'Ancien', many: true }] },
    { id: 'p:mv', type: 'plugin', plugin: 'mv', label: 'Multiview', icon: 'grid', state: 'active', cause: '', inputs: [{ port: 'i:mv/1', id: '1', name: 'Entrée 1', kinds: [], busy: false, locked: false }], outputs: [] },
    { id: 'd:yt', type: 'destination', dest: 'yt', kind: 'ip', label: 'YouTube', state: 'active', cause: '', enabled: true, audioOnly: false, nmos: false },
    { id: 'd:sdi:c0/1', type: 'destination', dest: 'sdi:c0/1', kind: 'sdi', label: 'SDI 1', state: 'active', cause: 'noir', enabled: true, audioOnly: false, nmos: false },
    { id: 'd:2110:snd', type: 'destination', dest: '2110:snd', kind: '2110', label: 'Son 1', state: 'off', cause: 'non reliée', enabled: true, audioOnly: true, nmos: false },
  ],
  links: [
    { from: 's:2110in/cam1', to: 'i:gfx/cam', kind: 'input', state: 'active' },
    { from: 'o:gfx/ch:pgm', to: 'd:yt', kind: 'plugin', state: 'active' },
    { from: 'o:gfx/src:mxl/x', to: 'i:mv/1', kind: 'input', state: 'warming' },
    { from: 's:ndi-in/GFX', to: 'p:mv', kind: 'reader', state: 'warming' },
  ],
};
const ix = indexGraph(g);

// Les ports et ce qui se relie.
assert.equal(ix.get('i:gfx/cam')?.full, 'Graphics · Caméra');
assert.equal(ix.get('o:gfx/ch:pgm')?.group, 'P:gfx');
assert.ok(fits(ix, 's:2110in/cam1', 'd:yt') && fits(ix, 'd:yt', 's:2110in/cam1'), 'a source to a destination, either way');
assert.ok(fits(ix, 's:ndi-in/GFX', 'd:yt') && fits(ix, 's:ndi-in/GFX', 'd:sdi:c0/1'), 'NDI goes straight to a destination');
assert.ok(fits(ix, 's:ndi-in/GFX', 'i:mv/1'), 'and to an input');
assert.ok(fits(ix, 's:aes67/a', 'd:2110:snd') && !fits(ix, 's:aes67/a', 'd:yt'), 'AES67: only to a destination without picture');
assert.ok(fits(ix, 's:2110in/cam1', 'd:2110:snd'), 'a picture source to a sound destination: its sound');
assert.ok(!fits(ix, 's:mxl/z', 'd:yt'), 'nothing to send');
assert.deepEqual(
  [['s:mxl/z', 'd:yt'], ['d:yt', 's:aes67/a'], ['s:aes67/a', 's:mxl/z'], ['o:gfx/ch:pgm', 'i:gfx/cam'], ['s:2110in/cam1', 'i:gfx/lock'], ['o:gfx/ch:key', 'd:yt'], ['o:gfx/ch:pgm', 'i:mv/1'], ['s:2110in/cam1', 'd:yt']].map(([a, b]) => refusal(ix, a, b)),
  ['empty', 'sound', 'side', 'self', 'locked', 'kind', 'unfed', null],
  'why two ports do not link',
);
// Un plugin qui n'a que du son (Sound) : un flux annoncé ne lui donne pas d'image.
const snd = new Map(ix);
snd.set('o:snd/ch:A', { ...ix.get('o:gfx/ch:pgm')!, id: 'o:snd/ch:A', plugin: 'snd', feeds: ['2110'], audio: true, feed: 'snd/a' });
assert.deepEqual(['d:2110:snd', 'd:yt', 'i:mv/1'].map((d) => refusal(snd, 'o:snd/ch:A', d)), [null, 'kind', refusal(snd, 's:aes67/a', 'i:mv/1')], 'sound only');
// Une entrée qui ne prend que du son 2110 (un port d'Intercom).
const rx = new Map(ix);
rx.set('i:ic/rx', { ...ix.get('i:mv/1')!, id: 'i:ic/rx', plugin: 'ic', node: 'p:ic', kinds: ['audio', '2110'] });
rx.set('s:2110in/odin', { ...ix.get('s:aes67/a')!, id: 's:2110in/odin' });
assert.deepEqual(['s:2110in/cam1', 's:2110in/odin', 's:aes67/a', 's:ndi-in/GFX', 'o:gfx/ch:ndi'].map((s) => refusal(rx, s, 'i:ic/rx')), [null, null, 'only', 'only', 'only'], '2110 only');
// La sortie NDI d'un plugin vers une destination qu'il n'alimente pas : son flux ; sans flux, non.
assert.ok(fits(ix, 'o:gfx/ch:ndi', 'd:sdi:c0/1'), 'its flow');
assert.ok(!fits(ix, 'o:gfx/ch:key', 'd:yt'), 'no flow yet: only what the plugin feeds itself');
assert.ok(fits(ix, 'o:gfx/ch:pgm', 'd:sdi:c0/1') && !fits(ix, 'o:gfx/ch:pgm', 'i:mv/1'), 'a channel that writes nothing yet: destinations only');
assert.ok(fits(ix, 'o:gfx/ch:ndi', 'i:mv/1') && fits(ix, 'i:mv/1', 'o:gfx/ch:ndi'), 'a channel that writes a flow: to the input of another plugin');
assert.ok(!fits(ix, 'o:gfx/ch:ndi', 'i:gfx/cam'), 'never into its own plugin');
assert.ok(!fits(ix, 'o:gfx/src:mxl/x', 'i:gfx/cam'), 'not into its own plugin');
assert.ok(fits(ix, 'o:gfx/src:mxl/x', 'i:mv/1') && fits(ix, 'o:gfx/src:mxl/x', 'd:yt'));
assert.ok(!fits(ix, 's:2110in/cam1', 'i:gfx/lock'), 'a locked input');
assert.ok(!fits(ix, 's:aes67/a', 'i:gfx/cam'), 'a sound to a video input');
assert.ok(!fits(ix, 's:2110in/cam1', 's:aes67/a') && !fits(ix, 'd:yt', 'i:mv/1'), 'two senders, two receivers');

// Un plugin à entrées multiples : son « + » prend toute source, sauf une qu'il prend déjà.
{
  const gp: Graph = {
    nodes: [
      ...g.nodes,
      {
        id: 'p:probe', type: 'plugin', plugin: 'probe', label: 'Probe', icon: 'activity', state: 'active', cause: '', multiple: true, outputs: [],
        inputs: [{ port: 'i:probe/1', id: '1', name: 'CAM 1', kinds: [], busy: false, locked: false }, { port: 'i:probe/+', id: '+', name: '+', kinds: [], busy: false, locked: false, add: true }],
      },
    ],
    links: [...g.links, { from: 's:2110in/cam1', to: 'i:probe/1', kind: 'input', state: 'active' }],
  };
  const ip = indexGraph(gp);
  const r = routesOf(gp);
  assert.equal(ip.get('i:probe/+')?.add, true);
  assert.equal(ip.get('i:probe/+')?.full, 'Probe');
  assert.ok(fits(ip, 's:ndi-in/GFX', 'i:probe/+') && fits(ip, 's:aes67/a', 'i:probe/+') && fits(ip, 'o:gfx/src:mxl/x', 'i:probe/+'));
  assert.ok(!fits(ip, 'o:gfx/ch:pgm', 'i:probe/+'), 'a channel without a flow');
  assert.ok(fits(ip, 'o:gfx/ch:ndi', 'i:probe/+', r), 'the output of a plugin to the + of Probe');
  // Pas de boucle : un plugin que la sortie alimente déjà (directement ou en chaîne) ne la renvoie pas.
  const chain = { ...r, 'i:mv/1': 'o:gfx/ch:ndi', 'i:probe/1': 'o:mv/src:m' };
  assert.ok(loops(chain, 'o:mv/src:m', 'i:gfx/cam') && loops(chain, 'o:probe/ch:a', 'i:gfx/cam'), 'Graphics → Multiview → Probe → Graphics');
  assert.ok(loops(chain, 'o:gfx/ch:ndi', 'i:gfx/cam'), 'itself');
  assert.ok(!loops(chain, 'o:gfx/ch:ndi', 'i:probe/+') && !loops(chain, 's:2110in/cam1', 'i:gfx/cam'), 'downstream, or a source');
  assert.ok(!fits(ip, 'o:gfx/src:mxl/x', 'i:mv/1', { 'i:gfx/cam': 'o:mv/src:m' }), 'Multiview feeds Graphics: Graphics does not feed it back');
  assert.ok(fits(ip, 'o:gfx/src:mxl/x', 'i:mv/1', r));
  // Une entrée qui ne fait que mesurer ne fait pas de boucle, ni par elle ni vers elle.
  {
    const back = new Map(ip).set('i:probe/ret', { ...ip.get('i:probe/1')!, id: 'i:probe/ret', monitor: true }).set('o:probe/ch:t', { ...ip.get('o:gfx/ch:ndi')!, id: 'o:probe/ch:t', plugin: 'probe' });
    assert.ok(fits(back, 'o:gfx/ch:ndi', 'i:probe/ret', { 'i:gfx/cam': 'o:probe/ch:t' }), 'Probe → Graphics → the return of Probe');
    assert.ok(fits(back, 'o:probe/ch:t', 'i:gfx/cam', { 'i:probe/ret': 'o:gfx/ch:ndi' }), 'the other way round');
    assert.ok(!fits(back, 'o:probe/ch:t', 'i:probe/ret', {}), 'never its own output');
  }
  assert.ok(alreadyIn(ip, r, 'i:probe/+', 's:2110in/cam1') && !alreadyIn(ip, r, 'i:probe/+', 's:ndi-in/GFX'));
  assert.ok(!alreadyIn(ip, r, 'i:mv/1', 's:2110in/cam1'), 'only the + port');
  assert.ok(!('i:probe/+' in r), 'the + port is always free');
}

// Seuls les plugins qui tournent sont montrés.
assert.deepEqual(livePlugins(g).map((p) => p.plugin), ['gfx', 'mv']);
assert.equal(ix.get('o:old/ch:')?.full, 'Ancien · Ancien', 'its ports keep their names (a link that still comes from it)');

// Les types de chaque côté : ceux qui sont là, dans l'ordre ; un type parti : tous.
const srcs = g.nodes.filter((n) => n.type === 'source');
assert.deepEqual(kindsOf(srcs, SRC_KINDS), ['2110', 'ndi', 'audio', 'mxl']);
assert.deepEqual(kindsOf(g.nodes.filter((n) => n.type === 'destination'), DST_KINDS), ['2110', 'sdi', 'ip']);
assert.deepEqual(kindsOf([{ kind: 'zz' }, { kind: 'sdi' }, { kind: 'aa' }], SRC_KINDS), ['sdi', 'aa', 'zz']);
assert.equal(kindOr('ndi', ['2110', 'ndi']), 'ndi');
assert.equal(kindOr('sdi', ['2110', 'ndi']), 'all');

// Les routes, la chaîne d'un flux.
const routes = routesOf(g);
assert.deepEqual(routes, { 'i:gfx/cam': 's:2110in/cam1', 'd:yt': 'o:gfx/ch:pgm', 'i:mv/1': 'o:gfx/src:mxl/x' });
assert.deepEqual(usersOf(routes, 's:2110in/cam1'), ['i:gfx/cam']);
const readers = g.links.filter((l) => l.kind === 'reader');
const c = chainOf(ix, routes, readers, 's:2110in/cam1')!;
assert.deepEqual([...c.nodes].sort(), ['d:yt', 'p:gfx', 'p:mv', 's:2110in/cam1']);
assert.ok(c.links.has('d:yt') && c.links.has('i:mv/1') && !c.links.has('s:ndi-in/GFX>p:mv'));
const c2 = chainOf(ix, routes, readers, 'p:mv')!;
assert.ok(c2.nodes.has('s:ndi-in/GFX') && c2.nodes.has('s:2110in/cam1') && !c2.nodes.has('d:yt'), 'upstream of Multiview: its reader and Graphics');

// Couper tout ce qui touche un nœud ; le changement vu avant la relecture.
assert.deepEqual(cutsOf(routes, ['o:gfx/ch:pgm', 'o:gfx/src:mxl/x', 'i:gfx/cam']).sort(), ['d:yt', 'i:gfx/cam', 'i:mv/1']);
assert.deepEqual(overlay(routes, { 'd:yt': '', 'd:sdi:c0/1': 's:2110in/cam1' }), { 'i:gfx/cam': 's:2110in/cam1', 'i:mv/1': 'o:gfx/src:mxl/x', 'd:sdi:c0/1': 's:2110in/cam1' });

// Annuler : les états d'avant, dans l'ordre inverse, forcés.
assert.deepEqual(undoOf([{ to: 'd:yt', from: 'o:gfx/ch:pgm', enabled: true }, { to: 'i:mv/1', from: '', enabled: null }]), [
  { to: 'i:mv/1', from: '', force: true },
  { to: 'd:yt', from: 'o:gfx/ch:pgm', force: true, enabled: true },
]);

// Les couleurs des liens.
assert.deepEqual((['active', 'warming', 'fault', 'off', 'standby'] as const).map(linkClass), ['ok', 'pre', 'bad', 'off', 'off']);

// Les blocs : les liens directs en haut, une bande par plugin, le reste en bas.
{
  const S = (id: string, kind = '2110') => ({ ...srcs[0], id: `s:${id}`, kind }) as SourceNode;
  const D = (id: string, kind = 'ip') => ({ ...g.nodes.find((n) => n.id === 'd:yt')!, id: `d:${id}`, kind }) as DestNode;
  const [gfx, mv] = livePlugins(g);
  const x = {
    sources: [S('n', 'ndi'), S('a'), S('b'), S('c'), S('gone')],
    plugins: [gfx, mv],
    dests: [D('1'), D('2'), D('3'), D('4'), D('5'), D('6')],
    routes: { 'd:1': 's:a', 'd:2': 's:a', 'i:gfx/cam': 's:a', 'i:mv/1': 's:b', 'd:3': 'o:gfx/ch:ndi', 'd:4': 'o:gfx/ch:pgm', 'd:5': '?:parti', 'i:old/x': 's:gone' },
    readers: [{ from: 's:b', to: 'p:gfx' }, { from: 's:n', to: 'p:mv' }],
  };
  const ids = (l: { id: string }[]) => l.map((n) => n.id);
  const rows = (l: { node: { id: string }; row: number }[]) => l.map((p) => [p.node.id, p.row]);
  const b = blocksOf(x);
  assert.ok(b.direct);
  assert.deepEqual(b.pairs.map((p) => [p.src.id, ids(p.dsts)]), [['s:a', ['d:1', 'd:2']]]);
  assert.deepEqual(rows(b.lanes[0].srcs), [['s:a', 0]], 'also linked to a plugin: shown twice');
  assert.deepEqual(rows(b.lanes[1].srcs), [['s:b', 0], ['s:n', 1]], 'by the input it feeds, not by what only reads it');
  assert.deepEqual(rows(b.lanes[0].dsts), [['d:4', 0], ['d:3', 2]], 'in front of its output');
  assert.deepEqual([ids(b.lostS), ids(b.lostD)], [['s:gone'], ['d:5']], 'a stopped plugin, a source that is gone');
  assert.deepEqual([ids(b.freeS), ids(b.freeD)], [['s:c'], ['d:6']]);
  // Rien de relié : tout est libre, pas de blocs du haut ; les types dans l'ordre.
  const e = blocksOf({ ...x, routes: {}, readers: [] });
  assert.ok(!e.direct && !e.pairs.length);
  assert.deepEqual(ids(e.freeS), ['s:a', 's:b', 's:c', 's:gone', 's:n']);
  // Chaque source et chaque destination est quelque part.
  for (const z of [b, e]) {
    const seen = new Set([...z.pairs.flatMap((p) => [p.src.id, ...ids(p.dsts)]), ...z.lanes.flatMap((l) => [...rows(l.srcs), ...rows(l.dsts)].map((r) => r[0])), ...ids([...z.lostS, ...z.lostD, ...z.freeS, ...z.freeD])]);
    assert.equal(seen.size, x.sources.length + x.dests.length);
  }
}

// Les ports d'un plugin : un groupe (un canal) après l'autre, ses entrées et ses sorties face à face,
// puis ce qui n'est que lu.
{
  const inp = (id: string, group?: string) => ({ port: `i:call/${id}`, id, name: id, kinds: [], busy: false, locked: false, group });
  const out = (id: string, group?: string) => ({ port: `o:call/ch:${id}`, kind: 'channel' as const, id, name: id, many: false, group });
  const p = { id: 'p:call', type: 'plugin' as const, plugin: 'call', label: 'Call', icon: '', state: 'active' as const, cause: '' };
  const r = portRows({ ...p, inputs: [inp('1', '1'), inp('a1', '1'), inp('2', '2'), inp('a2', '2'), inp('mx', 'mx')], outputs: [out('1', '1'), out('2', '2'), out('mx', 'mx')] });
  assert.deepEqual([...r.rows.entries()].map(([k, n]) => `${k} ${n}`), ['i:call/1 0', 'i:call/a1 1', 'o:call/ch:1 0', 'i:call/2 2', 'i:call/a2 3', 'o:call/ch:2 2', 'i:call/mx 4', 'o:call/ch:mx 4']);
  assert.deepEqual([r.starts, r.read], [[0, 2, 4], 5]);
  const flat = portRows({ ...p, inputs: [inp('1')], outputs: [out('a'), out('b'), out('c')] });
  assert.deepEqual([flat.starts, flat.read, flat.rows.get('o:call/ch:c')], [[0], 1, 2], 'no groups: read right after the inputs');
  assert.deepEqual(portRows({ ...p, inputs: [], outputs: [] }).read, 0);
}

// Le routage d'un seul plugin : ses liens, ce qui l'alimente ou pourrait, les autres plugins rangés
// avec les sources et les destinations.
{
  const w = { ix, sources: g.nodes.filter((n) => n.type === 'source'), plugins: livePlugins(g), dests: g.nodes.filter((n) => n.type === 'destination'), routes: routesOf(g), readers: g.links.filter((l) => l.kind === 'reader') };
  const mv = scopeTo(w, 'mv');
  assert.deepEqual(mv.plugins.map((p) => p.plugin), ['mv']);
  assert.deepEqual(mv.routes, { 'i:mv/1': 'o:gfx/src:mxl/x' }, 'its links only');
  assert.ok(mv.sources.some((s) => s.id === 'o:gfx/src:mxl/x' && s.owner?.plugin === 'gfx' && s.label === 'Graphics · Fill'), 'the output of another plugin');
  assert.ok(!mv.sources.some((s) => s.id === 'o:gfx/ch:key'), 'a channel that writes nothing yet');
  assert.equal(mv.readers.length, 1);
  const gfx = scopeTo(w, 'gfx');
  assert.ok(gfx.dests.some((d) => d.id === 'i:mv/1' && d.owner?.plugin === 'mv') && !gfx.sources.some((s) => s.owner));
  assert.ok(!gfx.sources.some((s) => s.id === 's:aes67/a'), 'sound only: its input wants a picture');
  assert.deepEqual(scopeTo(w, 'nope').plugins, []);

  // Tout relier : une entrée libre chacune, rien de remplacé ; un « + » les prend toutes.
  const inp = (id: string, more = {}) => ({ port: `i:rec/${id}`, id, name: id, kinds: [], busy: false, locked: false, ...more });
  const rec = (inputs: ReturnType<typeof inp>[]) => ({ id: 'p:rec', type: 'plugin' as const, plugin: 'rec', label: 'Rec', icon: '', state: 'active' as const, cause: '', inputs, outputs: [] });
  const plan = (inputs: ReturnType<typeof inp>[], routes: Record<string, string>) => {
    const p = rec(inputs);
    const g2: Graph = { nodes: [...g.nodes, p], links: [] };
    const i2 = indexGraph(g2);
    const s2 = scopeTo({ ...w, ix: i2, plugins: livePlugins(g2), routes }, 'rec');
    return linkPlan(i2, routes, p, unlinkedSources(i2, s2).map((s) => s.id).filter((x) => x.startsWith('s:'))).map((l) => `${l.from} ${l.to}`);
  };
  assert.deepEqual(plan([inp('1'), inp('2', { locked: true }), inp('3', { busy: true }), inp('4')], { 'i:rec/1': 's:2110in/cam1' }), ['s:ndi-in/GFX i:rec/4']);
  const many = plan([inp('+', { add: true })], {});
  // Les liens à faire, montrés avant : une entrée au nom de chaque source, le « + » en dernier.
  const p = rec([inp('+', { add: true })]);
  const g3: Graph = { nodes: [...g.nodes, p], links: [] };
  const see = planned({ ix: indexGraph(g3), routes: {}, plugins: [p] }, p, [{ to: 'i:rec/+', from: 's:2110in/cam1' }, { to: 'i:rec/+', from: 's:ndi-in/GFX' }]);
  assert.deepEqual(see.plugins[0].inputs.map((i) => i.name), ['CAM 1', 'GFX', '+']);
  assert.deepEqual(Object.values(see.routes), ['s:2110in/cam1', 's:ndi-in/GFX']);
  assert.equal(p.inputs.length, 1, 'the real one is left as it was');
  assert.ok(many.length >= 3 && many.every((x) => x.endsWith(' i:rec/+')));
}

// Les traits : droit à la même hauteur, sinon courbe ; d'un plugin à un autre, entre les cartes.
assert.equal(curve(10, 50, 90, 50.5), 'M10,50 L90,50');
assert.ok(curve(10, 50, 90, 80).includes(' C'));
assert.equal(rounded([[0, 0], [20, 0], [20, 40]], 5), 'M0,0 L15,0 Q20,0 20,5 L20,40');
assert.equal(rounded([[0, 0], [20, 0], [20, 4]], 5), 'M0,0 L18,0 Q20,0 20,2 L20,4', 'a short side: a smaller corner');
assert.ok(loopPath(580, 200, 320, 400, 308, 300, 610).startsWith('M580,200') && loopPath(580, 200, 320, 400, 308, 300, 610).endsWith('L320,400'));

// Les adresses : le Routage, et les anciennes de Gestion des flux, le port sélectionné.
assert.equal(routingPath(), '/reglages/flux/routage');
assert.equal(routingPath('d:sdi:c0/1'), '/reglages/flux/routage#d%3Asdi%3Ac0%2F1');
assert.equal(portOfHash('#d%3Asdi%3Ac0%2F1'), 'd:sdi:c0/1');
assert.equal(portOfHash('#i:air/r1'), 'i:air/r1');
assert.equal(portOfHash('#%E0%A4%A'), null, 'a broken anchor');
assert.equal(portOfHash('#row-3'), null);
assert.equal(portOfDest('in:air/r1'), 'i:air/r1');
assert.equal(portOfDest('2110:pgm'), 'd:2110:pgm');
assert.equal(legacyRouting('flux/gestion/sorties/plugins', '#in%3Aair%2Fr1'), routingPath('i:air/r1'));
assert.equal(legacyRouting('flux/gestion/sorties/plugins', '#in:air/r1'), routingPath('i:air/r1'));
for (const k of ['2110', 'sdi', 'ndi', 'ip', 'tous']) assert.equal(legacyRouting(`flux/gestion/sorties/${k}`, '#yt'), routingPath('d:yt'));
assert.equal(legacyRouting('flux/gestion/sorties/sdi', `#${encodeURIComponent('sdi:c0/1')}`), routingPath('d:sdi:c0/1'));
assert.equal(legacyRouting('flux/gestion/entrees/sdi', `#${encodeURIComponent('sdi/c0/1')}`), routingPath('s:sdi/c0/1'));
assert.equal(legacyRouting('flux/gestion', ''), '/reglages/flux/routage');
assert.equal(legacyRouting('flux/gestion/entrees/tous', ''), '/reglages/flux/routage');
assert.equal(legacyRouting('flux/sorties', '#yt'), routingPath('d:yt'));
assert.equal(legacyRouting('flux/gestionnaire', ''), null);
assert.equal(legacyRouting('flux/sdi/in', '#x'), null);

console.log('routing: ok');
