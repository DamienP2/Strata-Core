// Les changements champ par champ des formulaires (src/edits.ts) : `npm test`.
import { applyEdits, conflictsOf, dropConflicts, recordEdits, pruneEdits, diffPaths, putEntry, setValue } from '../src/edits.ts';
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
// Un espace de stockage que le serveur n'a pas (place du Core, sans limite) : limite mise puis
// retirée, place changée puis remise : la page est pareille au serveur, plus aucun changement.
{
  const blank = { place: '', limitGb: 0 };
  const srv = { storage: {} as Record<string, { place: string; limitGb: number }>, sends: [] };
  let es: ReturnType<typeof recordEdits> = [];
  const put = (sid: string, patch: Partial<typeof blank>) => {
    const cur = applyEdits(srv, es); const nx = structuredClone(cur);
    nx.storage = putEntry(nx.storage, sid, { ...(nx.storage[sid] ?? blank), ...patch }, srv.storage, blank);
    es = recordEdits(srv, es, cur, nx);
  };
  put('loops', { limitGb: 120 }); assert.equal(es.length, 1);
  put('loops', { limitGb: 0 }); assert.equal(es.length, 0, JSON.stringify(es));
  put('clips', { place: '/mnt/data' }); put('clips', { place: '' }); assert.equal(es.length, 0, JSON.stringify(es));
  // Le serveur en a une : revenir à la sienne, pas d'entrée retirée.
  srv.storage.loops = { place: '', limitGb: 0 };
  put('loops', { limitGb: 50 }); put('loops', { limitGb: 0 }); assert.equal(es.length, 0, JSON.stringify(es));
  assert.deepEqual(applyEdits(srv, es).storage, { loops: { place: '', limitGb: 0 } });
}
// Les réglages propres d'une appli : une valeur remise comme sur le serveur n'est plus un changement.
{
  let v = setValue({}, 'clipsKeepDays', '7', '1'); assert.deepEqual(v, { clipsKeepDays: '7' });
  v = setValue(v, 'clipsKeepDays', '1', '1'); assert.deepEqual(v, {});
}
console.log('ok');
