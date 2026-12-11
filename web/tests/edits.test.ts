// Les changements champ par champ des formulaires (src/edits.ts) : `npm test`.
import { applyEdits, conflictsOf, dropConflicts, recordEdits, pruneEdits, diffPaths } from '../src/edits.ts';
import assert from 'node:assert';
const server = { ptp: { domain: 127, logSync: -3 }, flows: [{ id: 'a', red: '1', enabled: true }, { id: 'b', red: '2' }], ntp: ['x'], cards: [{ id: 'c', connectors: [{ name: '', function: 'input' }, { name: '', function: 'output' }] }] };
let view = structuredClone(server);
let next = structuredClone(view); next.ptp.logSync = -2; next.flows[1].red = '9'; next.cards[0].connectors[1].name = 'Out';
let e = recordEdits(server, [], view, next);
assert.equal(e.length, 3, JSON.stringify(e));
// Un autre change le domaine PTP et le flux a : pas de conflit, son changement reste.
const other = structuredClone(server); other.ptp.domain = 5; other.flows[0].enabled = false;
assert.equal(conflictsOf(other, e).length, 0);
const sent = applyEdits(other, e);
assert.equal(sent.ptp.domain, 5); assert.equal(sent.ptp.logSync, -2); assert.equal(sent.flows[0].enabled, false); assert.equal(sent.flows[1].red, '9'); assert.equal(sent.cards[0].connectors[1].name, 'Out');
// Les deux changent le même champ : conflit.
const other2 = structuredClone(server); other2.ptp.logSync = -4;
assert.equal(conflictsOf(other2, e).length, 1);
assert.equal(dropConflicts(other2, e).length, 2);
// Revenir à la valeur du serveur : plus un changement.
view = applyEdits(server, e); next = structuredClone(view); next.ptp.logSync = -3;
e = recordEdits(server, e, view, next); assert.equal(e.length, 2);
// Ajout puis retrait d'un flux.
view = applyEdits(server, e); next = structuredClone(view); next.flows.push({ id: 'n', red: '3' });
e = recordEdits(server, e, view, next); assert.equal(e.length, 3);
view = applyEdits(server, e); next = structuredClone(view); next.flows.find(f=>f.id==='n').red = '4';
e = recordEdits(server, e, view, next); assert.equal(e.length, 3); assert.equal(applyEdits(server, e).flows[2].red, '4');
view = applyEdits(server, e); next = structuredClone(view); next.flows = next.flows.filter(f=>f.id!=='b');
e = recordEdits(server, e, view, next); assert.equal(e.length, 3, JSON.stringify(e)); assert.equal(applyEdits(server, e).flows.length, 2);
// Liste de chaînes : un seul champ.
view = applyEdits(server, e); next = structuredClone(view); next.ntp.push('y');
e = recordEdits(server, e, view, next); assert.deepEqual(applyEdits(server, e).ntp, ['x','y']);
// Le serveur a pris les changements : plus rien.
assert.equal(pruneEdits(applyEdits(server, e), e).length, 0);
assert.equal(diffPaths({a:1,b:2},{b:2,a:1}).length, 0);
console.log('ok');
