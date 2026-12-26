// Exploitation › Postes : les flux d'un plugin, les accès dépliés puis repliés, les régies.
import assert from 'node:assert/strict';
import { ALL, allFlows, bodyOf, docOf, fold, freeRoom, roomId, setApp, setFlow, setsAfter, type AppLite, type StationsState } from '../src/settings/stations/model.ts';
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
  { id: 'Air', name: 'Air', icon: '', stations: ['inputs', 'outputs'] },
  { id: 'Old', name: 'Old', icon: '' },
  { id: 'Probe', name: 'Probe', icon: '', stations: ['inputs'] },
];
const flows = allFlows(g, apps);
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
  ],
  others: { Old: [ALL] },
  here: null,
};
const base = docOf(state, apps, flows, 'Autres');
assert.deepEqual(base.stations.map((s) => [s.id, s.room, s.access.map((a) => [a.id, a.flows.length])]), [
  ['1', 'A', [['Air', 4], ['Old', 0], ['Probe', 1]]],
  ['2', '', [['Air', 1]]],
  [ALL, '', [['Old', 0]]],
]);
const change = (fn: (d: typeof base) => void) => {
  const d = structuredClone(base);
  fn(d);
  return bodyOf(d, base, state, apps, flows);
};
// Rien de changé : rien d'envoyé.
assert.deepEqual(change(() => undefined), { rooms: ['A', 'B'], stations: [], remove: [] });
// Un flux retiré : la liste de ce plugin ; les autres plugins restent entiers.
const [air, old, probe] = apps;
const pgm = flows.Air[1];
assert.deepEqual(change((d) => setFlow(d.stations[0], air, flows.Air, pgm, false))?.stations[0].access, { Air: ['s:cam', 'd:aux', 'i:Probe/r'], Old: [ALL], Probe: [ALL] });
// Retiré puis remis : comme avant.
assert.deepEqual(change((d) => (setFlow(d.stations[0], air, flows.Air, pgm, false), setFlow(d.stations[0], air, flows.Air, pgm, true)))?.stations, []);
// Tout coché : tout, les prochains aussi.
assert.deepEqual(change((d) => flows.Air.forEach((f) => setFlow(d.stations[1], air, flows.Air, f, true)))?.stations[0].access, { Air: [ALL] });
assert.deepEqual(change((d) => apps.forEach((a) => setApp(d.stations[1], a, flows[a.id], true)))?.stations[0].access, { [ALL]: [ALL] });
// Un flux d'un plugin sans accès : le plugin, avec ce seul flux.
assert.deepEqual(change((d) => setFlow(d.stations[2], air, flows.Air, pgm, true))?.others, { Old: [ALL], Air: ['d:pgm'] });
// Un plugin qui ne suit pas les flux : tout ou rien.
assert.deepEqual(change((d) => setApp(d.stations[1], old, flows.Old, true))?.stations[0].access, { Air: ['d:pgm', 'd:old'], Old: [ALL] });
assert.deepEqual(fold([], base.stations[0].access, { [ALL]: [ALL] }, apps, flows), {});
// Un plugin arrêté n'est pas sur la page ; l'accès qu'on y a reste, sauf si l'on retire tout.
const idle = apps.map((a) => ({ ...a, active: a.id !== 'Old' }));
const seen = docOf(state, idle, flows, 'Autres');
assert.deepEqual(seen.stations.map((s) => s.access.map((a) => a.id)), [['Air', 'Probe'], ['Air'], []]);
const quiet = (fn: (d: typeof seen) => void) => {
  const d = structuredClone(seen);
  fn(d);
  return bodyOf(d, seen, state, idle, flows);
};
assert.deepEqual(quiet(() => undefined), { rooms: ['A', 'B'], stations: [], remove: [] });
assert.deepEqual(quiet((d) => setApp(d.stations[0], air, flows.Air, false))?.stations[0].access, { Old: [ALL], Probe: [ALL] });
assert.deepEqual(quiet((d) => idle.slice(0, 1).concat(idle[2]).forEach((a) => setApp(d.stations[1], a, flows[a.id], true)))?.stations[0].access, { Air: [ALL], Probe: [ALL] });
assert.deepEqual(quiet((d) => void (d.stations[0].access = []))?.stations[0].access, {});
// Un poste supprimé.
assert.deepEqual(change((d) => void d.stations.splice(1, 1))?.remove, ['2']);
assert.ok(probe);

// Les régies : renommée, une nouvelle qui reprend l'ancien nom, deux du même nom refusées.
const moved = structuredClone(base);
moved.rooms[0].name = 'Z';
assert.ok(freeRoom(moved, 'A') && !freeRoom(moved, ' Z ') && freeRoom(moved, 'Z', 'A') && !freeRoom(moved, ' '));
moved.rooms.push({ id: roomId(moved, 'A'), name: 'A' });
moved.rooms.splice(1, 1);
const b = bodyOf(moved, base, state, apps, flows);
assert.deepEqual([b?.rooms, b?.stations.map((s) => [s.id, s.room])], [['Z', 'A'], [['1', 'Z']]]);
assert.deepEqual(setsAfter([{ name: 'A', items: ['x'] }, { name: 'B', items: ['y'] }], moved), [{ name: 'Z', items: ['x'] }, { name: 'A', items: ['x'] }]);
moved.rooms[1].name = 'Z';
assert.equal(bodyOf(moved, base, state, apps, flows), null);
console.log('stations ok');
