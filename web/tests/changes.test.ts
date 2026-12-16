// Le récapitulatif des changements en attente (src/changes/describe.ts) : `npm test`.
import { linesOf, show, where } from '../src/changes/describe.ts';
import { applyEdits, recordEdits } from '../src/edits.ts';
import assert from 'node:assert';

const server = { flows: [{ id: 'cam1', name: 'CAM 1', red: '239.1.1.1:20000' }, { id: 'cam2', name: 'CAM 2', red: '239.1.1.2:20000' }], ptp: { domain: 127 } };
const view = structuredClone(server);
const next = structuredClone(view);
next.flows[0].red = '239.1.1.9:20000';
next.flows = next.flows.filter((f) => f.id !== 'cam2');
next.ptp.domain = 5;
const edits = recordEdits(server, [], view, next);
assert.equal(edits.length, 3, JSON.stringify(edits));
const docs = [applyEdits(server, edits), server];
const lines = linesOf(edits, docs);
const red = lines.find((l) => l.where.includes('Network A'));
assert.ok(red, JSON.stringify(lines));
assert.deepEqual(red.where, ['« CAM 1 »', 'Network A']);
assert.equal(red.from, '239.1.1.1:20000');
assert.equal(red.to, '239.1.1.9:20000');
assert.equal(red.what, 'set');
// Un objet retiré : nommé par le serveur.
const gone = lines.find((l) => l.what === 'remove');
assert.ok(gone);
assert.deepEqual(gone.where, ['« CAM 2 »']);
// Une essence d'un flux 2110 : son genre et son rang.
assert.deepEqual(where([{ id: 'x-audio2' }], [[{ id: 'x-audio2', name: 'X', essence: 'audio' }]]), ['« X · Audio 2 »']);
// Un champ inconnu : son nom lisible.
assert.deepEqual(where(['logSyncRate'], []), ['log sync rate']);
// Supprimé : la ligne le dit, sans valeurs.
const del = linesOf([{ path: ['$delete'], base: undefined, value: true }], []);
assert.equal(del[0].what, 'delete');
assert.equal(del[0].from, '');
// Les valeurs, courtes.
assert.equal(show(true), 'Yes');
assert.equal(show(''), '—');
assert.equal(show('data:image/png;base64,xx'), 'Image');
assert.equal(show([{ id: 'a', name: 'A' }, 'b']), 'A, b');
console.log('changes: ok');
