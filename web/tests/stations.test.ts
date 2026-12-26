// Exploitation › Postes : les canaux d'antenne d'un plugin, les accès dépliés puis repliés, les régies.
import assert from 'node:assert/strict';
import { ALL, allFlows, allPorts, bodyOf, docOf, freeRoom, hasAir, roomId, setAir, setsAfter, shown, type AppLite, type StationsState } from '../src/settings/stations/model.ts';
import type { Graph } from '../src/settings/routing/model.ts';

const plugin = (plugin: string, inputs: string[], outputs: string[]) => ({
  id: `p:${plugin}`, type: 'plugin', plugin, label: plugin, icon: '', state: 'active', cause: '',
  inputs: inputs.map((x) => ({ port: `i:${plugin}/${x}`, id: x, name: `In ${x}`, kinds: [], busy: false, locked: false })),
  outputs: outputs.map((x) => ({ port: `o:${plugin}/ch:${x}`, kind: 'channel', id: x, name: `Out ${x}`, many: true })),
});
const g = {
  nodes: [
    { id: 's:cam', type: 'source', kind: 'sdi', label: 'Caméra' },
    { id: 'd:pgm', type: 'destination', kind: '2110', label: 'PGM' },
    { id: 'd:aux', type: 'destination', kind: '2110', label: 'AUX' },
    plugin('Air', ['1'], ['A', 'B', 'C']),
    plugin('Probe', ['r'], []),
    plugin('Old', [], ['x']),
  ],
  links: [
    { from: 's:cam', to: 'i:Air/1', kind: 'input', state: 'active' },
    { from: 'o:Air/ch:A', to: 'd:pgm', kind: 'plugin', state: 'active' },
    { from: 'o:Air/ch:B', to: 'd:aux', kind: 'plugin', state: 'active' },
    { from: 'o:Air/ch:B', to: 'i:Probe/r', kind: 'input', state: 'active' },
    { from: 's:cam', to: 'p:Probe', kind: 'reader', state: 'active' },
  ],
} as unknown as Graph;
const apps: AppLite[] = [
  { id: 'Air', name: 'Air', icon: '', prep: ['inputs', 'outputs'] },
  { id: 'Old', name: 'Old', icon: '', prep: ['outputs'] },
  { id: 'Probe', name: 'Probe', icon: '' },
];
const flows = allFlows(g, apps);
const ports = allPorts(g, apps, flows);
assert.deepEqual(flows.Air.map((f) => [f.side, f.portName, f.key, f.name, f.kind ?? f.plugin]), [
  ['inputs', 'In 1', 's:cam', 'Caméra', 'sdi'],
  ['outputs', 'Out A', 'd:pgm', 'PGM', '2110'],
  ['outputs', 'Out B', 'd:aux', 'AUX', '2110'],
  ['outputs', 'Out B', 'i:Probe/r', 'Probe · In r', 'Probe'],
]);
assert.deepEqual(flows.Probe.map((f) => f.key), ['o:Air/ch:B']);

const state: StationsState = {
  rooms: ['A', 'B'],
  stations: [
    { id: '1', name: 'Un', room: 'A', access: { [ALL]: [ALL] }, lastSeen: null },
    { id: '2', name: 'Deux', room: 'gone', access: { Air: ['d:pgm', 'd:old'] }, lastSeen: null },
    { id: '3', name: 'Trois', room: 'B', access: { Air: { air: ['o:C'] }, Probe: ['x'] }, lastSeen: null },
  ],
  here: null,
};
// Les plugins sans antenne ou arrêtés ne sont pas sur la page.
assert.deepEqual([shown(apps), shown(apps.map((a) => ({ ...a, active: a.id !== 'Old' })))].map((l) => l.map((a) => a.id)), [['Air', 'Old'], ['Air']]);
assert.deepEqual(ports.Air.map((x) => [x.key, x.flows.length]), [['i:1', 1], ['o:A', 1], ['o:B', 2], ['o:C', 0]]);
assert.deepEqual(ports.Probe, []);
const base = docOf(state, apps, ports);
// D'avant : tout, ou l'antenne là où passent ses flux (C, que rien ne relie, aussi) ; puis canal par canal.
assert.deepEqual(base.stations.map((s) => [s.id, s.room, s.access.map((a) => [a.id, a.air.map((x) => x.id).join(' ')])]), [
  ['1', 'A', [['Air', 'i:1 o:A o:B o:C'], ['Old', 'o:x']]],
  ['2', '', [['Air', 'o:A o:C'], ['Old', '']]],
  ['3', 'B', [['Air', 'o:C'], ['Old', '']]],
]);
const change = (fn: (d: typeof base) => void) => {
  const d = structuredClone(base);
  fn(d);
  return bodyOf(d, base, state, apps);
};
// Rien de changé : rien d'envoyé.
assert.deepEqual(change(() => undefined), { rooms: ['A', 'B'], stations: [], remove: [] });
const [inp, a, b2] = ports.Air;
const set = (d: typeof base, i: number, p: typeof a, on: boolean) => setAir(d.stations[i], 'Air', ports.Air, p, on);
// Un canal retiré : la liste de ce plugin ; les autres restent entiers.
assert.deepEqual(change((d) => set(d, 0, a, false))?.stations[0].access, { Air: { air: ['i:1', 'o:B', 'o:C'] }, Old: [ALL], Probe: [ALL] });
// Retiré puis remis : comme avant.
assert.deepEqual(change((d) => (set(d, 0, a, false), set(d, 0, a, true)))?.stations, []);
// Donné : canal par canal, sans jamais ouvrir ceux à venir ; le plugin absent de la page garde son accès.
assert.deepEqual(change((d) => [inp, a, b2].forEach((p) => set(d, 2, p, true)))?.stations[0].access, { Air: { air: ['i:1', 'o:A', 'o:B', 'o:C'] }, Probe: ['x'] });
assert.deepEqual(change((d) => setAir(d.stations[1], 'Old', ports.Old, ports.Old[0], true))?.stations[0].access, { Air: ['d:pgm', 'd:old'], Old: { air: ['o:x'] } });
// Tout retiré.
assert.deepEqual(change((d) => d.stations[1].access.forEach((x) => (x.air = [])))?.stations[0].access, { Air: { air: [] } });
assert.deepEqual([hasAir(base.stations[1], 'Air'), hasAir(base.stations[1], 'Old'), hasAir(base.stations[1], 'Air', b2)], [true, false, false]);
// Un poste supprimé.
assert.deepEqual(change((d) => void d.stations.splice(1, 1))?.remove, ['2']);

// Les régies : renommée, une nouvelle qui reprend l'ancien nom, deux du même nom refusées.
const moved = structuredClone(base);
moved.rooms[0].name = 'Z';
assert.ok(freeRoom(moved, 'A') && !freeRoom(moved, ' Z ') && freeRoom(moved, 'Z', 'A') && !freeRoom(moved, ' '));
moved.rooms.push({ id: roomId(moved, 'A'), name: 'A' });
moved.rooms.splice(1, 1);
const b = bodyOf(moved, base, state, apps);
assert.deepEqual([b?.rooms, b?.stations.map((s) => [s.id, s.room])], [['Z', 'A'], [['1', 'Z'], ['3', '']]]);
assert.deepEqual(setsAfter([{ name: 'A', items: ['x'] }, { name: 'B', items: ['y'] }], moved), [{ name: 'Z', items: ['x'] }, { name: 'A', items: ['x'] }]);
moved.rooms[1].name = 'Z';
assert.equal(bodyOf(moved, base, state, apps), null);
console.log('stations ok');
