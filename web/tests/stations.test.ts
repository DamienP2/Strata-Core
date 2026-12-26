// Exploitation › Postes : les flux d'un plugin, les accès dépliés puis repliés, les régies.
import assert from 'node:assert/strict';
import { ALL, allFlows, allPorts, bodyOf, docOf, fold, freeRoom, roomId, setApp, setFlow, setLevel, levelOf, setsAfter, type AppLite, type StationsState } from '../src/settings/stations/model.ts';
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
  ],
  others: { Old: [ALL] },
  here: null,
};
const base = docOf(state, apps, flows, ports, 'Autres');
assert.deepEqual(base.stations.map((s) => [s.id, s.room, s.access.map((a) => [a.id, a.flows.length])]), [
  ['1', 'A', [['Air', 4], ['Old', 0], ['Probe', 1]]],
  ['2', '', [['Air', 1]]],
  [ALL, '', [['Old', 0]]],
]);
const change = (fn: (d: typeof base) => void) => {
  const d = structuredClone(base);
  fn(d);
  return bodyOf(d, base, state, apps, flows, ports);
};
// Rien de changé : rien d'envoyé.
assert.deepEqual(change(() => undefined), { rooms: ['A', 'B'], stations: [], remove: [] });
// Un flux retiré : la liste de ce plugin ; les autres plugins restent entiers.
const [air, old, probe] = apps;
const pgm = flows.Air[1];
assert.deepEqual(change((d) => setFlow(d.stations[0], air, flows.Air, ports.Air, pgm, false))?.stations[0].access, { Air: ['s:cam', 'd:aux', 'i:Probe/r'], Old: [ALL], Probe: [ALL] });
// Retiré puis remis : comme avant.
assert.deepEqual(change((d) => (setFlow(d.stations[0], air, flows.Air, ports.Air, pgm, false), setFlow(d.stations[0], air, flows.Air, ports.Air, pgm, true)))?.stations, []);
// Tout coché : tout, les prochains aussi.
assert.deepEqual(change((d) => flows.Air.forEach((f) => setFlow(d.stations[1], air, flows.Air, ports.Air, f, true)))?.stations[0].access, { Air: [ALL] });
assert.deepEqual(change((d) => apps.forEach((a) => setApp(d.stations[1], a, flows[a.id], ports[a.id], true)))?.stations[0].access, { [ALL]: [ALL] });
// Un flux d'un plugin sans accès : le plugin, avec ce seul flux.
assert.deepEqual(change((d) => setFlow(d.stations[2], air, flows.Air, ports.Air, pgm, true))?.others, { Old: [ALL], Air: ['d:pgm'] });
// Un plugin qui ne suit pas les flux : tout ou rien.
assert.deepEqual(change((d) => setApp(d.stations[1], old, flows.Old, ports.Old, true))?.stations[0].access, { Air: ['d:pgm', 'd:old'], Old: [ALL] });
assert.deepEqual(fold([], base.stations[0].access, { [ALL]: [ALL] }, apps, flows, ports), {});
// Un plugin arrêté n'est pas sur la page ; l'accès qu'on y a reste, sauf si l'on retire tout.
const idle = apps.map((a) => ({ ...a, active: a.id !== 'Old' }));
const seen = docOf(state, idle, flows, ports, 'Autres');
assert.deepEqual(seen.stations.map((s) => s.access.map((a) => a.id)), [['Air', 'Probe'], ['Air'], []]);
const quiet = (fn: (d: typeof seen) => void) => {
  const d = structuredClone(seen);
  fn(d);
  return bodyOf(d, seen, state, idle, flows, ports);
};
assert.deepEqual(quiet(() => undefined), { rooms: ['A', 'B'], stations: [], remove: [] });
assert.deepEqual(quiet((d) => setApp(d.stations[0], air, flows.Air, ports.Air, false))?.stations[0].access, { Old: [ALL], Probe: [ALL] });
assert.deepEqual(quiet((d) => idle.slice(0, 1).concat(idle[2]).forEach((a) => setApp(d.stations[1], a, flows[a.id], ports[a.id], true)))?.stations[0].access, { Air: [ALL], Probe: [ALL] });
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
const b = bodyOf(moved, base, state, apps, flows, ports);
assert.deepEqual([b?.rooms, b?.stations.map((s) => [s.id, s.room])], [['Z', 'A'], [['1', 'Z']]]);
assert.deepEqual(setsAfter([{ name: 'A', items: ['x'] }, { name: 'B', items: ['y'] }], moved), [{ name: 'Z', items: ['x'] }, { name: 'A', items: ['x'] }]);
moved.rooms[1].name = 'Z';
assert.equal(bodyOf(moved, base, state, apps, flows, ports), null);
console.log('stations ok');

// Préparation et antenne : deux droits par canal, relié ou non.
{
  const lamps = apps.map((a) => (a.id === 'Air' ? { ...a, prep: ['outputs' as const] } : a));
  const p = allPorts(g, lamps, flows);
  assert.deepEqual(p.Air.map((x) => [x.key, x.levels, x.flows.length]), [['i:1', false, 1], ['o:A', true, 1], ['o:B', true, 2], ['o:C', true, 0]]);
  const st: StationsState = { ...state, others: {} };
  const was = docOf(st, lamps, flows, p, 'Autres');
  const at = (d: typeof was, i: number) => p.Air.slice(1).map((x) => levelOf(d.stations[i], 'Air', x)).map((l) => `${l.p ? 'p' : ''}${l.a ? 'a' : ''}`);
  // Pas encore réglé : tout se prépare, l'antenne suit les flux (C, que rien ne relie, aussi).
  assert.deepEqual([at(was, 0), at(was, 1)], [['pa', 'pa', 'pa'], ['pa', 'p', 'pa']]);
  assert.deepEqual(was.stations[0].access[0].flows.map((f) => f.id), ['s:cam']);
  const go = (fn: (d: typeof was) => void) => {
    const d = structuredClone(was);
    fn(d);
    return bodyOf(d, was, st, lamps, flows, p);
  };
  const air = lamps[0];
  const set = (d: typeof was, i: number, port: number, l: { p: boolean; a: boolean }) => setLevel(d.stations[i], air, flows.Air, p.Air, p.Air[port], l);
  assert.deepEqual(go(() => undefined)?.stations, []);
  // Un droit retiré puis remis : rien à écrire.
  assert.deepEqual(go((d) => (set(d, 0, 1, { p: true, a: false }), set(d, 0, 1, { p: true, a: true })))?.stations, []);
  // L'antenne s'écrit canal par canal ; ce qui n'a pas bougé reste entier.
  assert.deepEqual(go((d) => set(d, 0, 1, { p: true, a: false }))?.stations[0].access.Air, { flows: [ALL], prep: [ALL], air: ['o:B', 'o:C'] });
  assert.deepEqual(go((d) => set(d, 0, 1, { p: false, a: true }))?.stations[0].access.Air, { flows: [ALL], prep: ['o:B', 'o:C'], air: [ALL] });
  assert.deepEqual(go((d) => set(d, 1, 2, { p: true, a: true }))?.stations[0].access.Air, { flows: ['d:pgm', 'd:old'], prep: [ALL], air: ['o:A', 'o:B', 'o:C'] });
  // Un plugin donné : tout se prépare, rien à l'antenne. Un canal d'un plugin sans accès : lui seul.
  assert.deepEqual(go((d) => setApp(d.stations[2], air, flows.Air, p.Air, true))?.others, { Air: { flows: [ALL], prep: [ALL], air: [] } });
  assert.deepEqual(go((d) => set(d, 2, 3, { p: false, a: true }))?.others, { Air: { flows: [ALL], prep: [], air: ['o:C'] } });
}
