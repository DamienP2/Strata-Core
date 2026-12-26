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
// Le droit d'un poste sur un canal se nomme.
assert.deepEqual(where(['stations', { id: '1' }, 'access', { id: 'air' }, 'prep', { id: 'o:1' }], []), ['« 1 »', '« air »', 'Preparation', '« o:1 »']);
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

// ↺ sur un champ : seul ce champ revient à la valeur du serveur.
{
  const { revertPath } = await import('../src/edits.ts');
  const base = { name: 'A', port: 1, flows: [{ id: 'f1', name: 'F1', red: '1' }] };
  const v = structuredClone(base);
  const n = structuredClone(v);
  n.name = 'B';
  n.port = 2;
  n.flows[0].red = '9';
  const es = recordEdits(base, [], v, n);
  assert.equal(es.length, 3);
  const r1 = revertPath(base, es, ['port']);
  assert.equal(r1.length, 2);
  assert.ok(!r1.some((e) => e.path[0] === 'port'));
  assert.equal(applyEdits(base, r1).name, 'B');
  // Un champ dans un objet d'une liste (par son id).
  const r2 = revertPath(base, es, ['flows', { id: 'f1' }, 'red']);
  assert.equal(applyEdits(base, r2).flows[0].red, '1');
  assert.equal(r2.length, 2);
  // Un changement qui l'englobe (un objet ajouté entier) : ce champ y reprend la valeur du serveur.
  const whole = [{ path: ['flows', { id: 'f1' }], base: base.flows[0], value: { id: 'f1', name: 'X', red: '9' } }];
  const r3 = revertPath(base, whole, ['flows', { id: 'f1' }, 'red']);
  assert.equal(r3.length, 1);
  assert.deepEqual(r3[0].value, { id: 'f1', name: 'X', red: '1' });
  // Revenu pareil au serveur : plus de changement.
  assert.equal(revertPath(base, r3, ['flows', { id: 'f1' }, 'name']).length, 0);
}
console.log('revert: ok');

// Un flux supprimé tout de suite, face aux brouillons ; un flux créé, pas encore enregistré.
{
  const { draftsOf, flowAt, withoutFlow } = await import('../src/changes/flows.ts');
  const { conflictsOf } = await import('../src/edits.ts');
  const rx = (id: string, group: string, name: string) => ({ id, group, name, direction: 'input', essence: id.includes('audio') ? 'audio' : 'video', red: '239.0.0.1:20000' });
  const hw = {
    flows: [rx('cam1', 'cam1', 'CAM 1'), rx('cam1-audio', 'cam1', 'CAM 1'), rx('cam2', 'cam2', 'CAM 2')],
    ndiInputs: [{ id: 'PC (A)' }],
    ndiOutputs: [{ id: 'pgm', name: 'PGM' }],
  };
  const change = (kind: string, key: string, edits: ReturnType<typeof recordEdits>) => ({ kind, key, page: '/', edits, at: 1 });
  const drafted = structuredClone(hw);
  drafted.flows[0].name = 'CAM 1 bis';
  drafted.flows[1].red = '239.0.0.9:20000';
  drafted.flows[2].name = 'CAM 2 bis';
  drafted.flows.push({ ...rx('neuf', 'neuf', 'Neuf'), red: '0.0.0.0:0' }, rx('neuf-audio', 'neuf', 'Neuf'));
  drafted.ndiInputs.push({ id: 'PC (B)' });
  drafted.ndiOutputs[0].name = 'Programme';
  const list = [change('hardware', '', recordEdits(hw, [], hw, drafted)), change('source.meta', '2110in/cam1', [{ path: ['label'], base: '', value: 'Plateau' }]), change('source.meta', '2110in/cam2', [{ path: ['label'], base: '', value: 'Cour' }])];

  // Créés, pas encore enregistrés : dans la liste.
  assert.deepEqual(
    draftsOf(list).map((d) => [d.node, d.kind, d.label, d.audioOnly]),
    [
      ['s:2110in/neuf', '2110', 'Neuf', false],
      ['s:ndi-in/PC (B)', 'ndi', 'PC (B)', false],
    ],
  );
  const made = (kind: string, before: object, after: object) => draftsOf([change(kind, '', recordEdits(before, [], before, after))]).map((d) => d.node);
  assert.deepEqual(made('streams', { inputs: [], outputs: [] }, { inputs: [{ id: 'lyon', name: 'Lyon' }], outputs: [{ id: 'yt', name: 'YT' }] }), ['s:stream-in/lyon', 'd:yt']);
  assert.deepEqual(made('patterns', { generators: [] }, { generators: [{ id: 'bars', name: 'Bars' }] }), ['s:pattern/bars']);
  assert.deepEqual(made('hardware', { flows: [] }, { flows: [], ndiOutputs: [{ id: 'n', name: 'N' }] }), ['d:ndi:n'], 'a list the server did not have');

  // CAM 1 supprimée sur le serveur : ses brouillons partent (ses essences, son libellé), pas les autres.
  const left = withoutFlow(list, 's:2110in/cam1', hw.flows);
  assert.equal(left.length, 2);
  assert.equal(left[1].key, '2110in/cam2');
  const now = { ...hw, flows: hw.flows.filter((f) => f.group !== 'cam1') };
  assert.equal(conflictsOf(now, left[0].edits).length, 0);
  const saved = applyEdits(now, left[0].edits);
  assert.deepEqual(saved.flows.map((f) => f.name), ['CAM 2 bis', 'Neuf', 'Neuf']);
  assert.equal(saved.ndiOutputs[0].name, 'Programme');
  // Un brouillon plus ancien (un autre onglet, qui la vise encore) ne la fait pas revenir.
  assert.ok(conflictsOf(now, list[0].edits).length > 0, 'refused: changed elsewhere');
  assert.ok(!applyEdits(now, list[0].edits).flows.some((f) => f.group === 'cam1'));

  // Un flux du brouillon : retiré du brouillon seulement.
  const dropped = withoutFlow(list, 's:2110in/neuf', hw.flows);
  assert.deepEqual(applyEdits(hw, dropped[0].edits).flows.map((f) => f.id), ['cam1', 'cam1-audio', 'cam2']);
  assert.deepEqual(draftsOf(dropped).map((d) => d.node), ['s:ndi-in/PC (B)']);
  assert.deepEqual(applyEdits(hw, withoutFlow(list, 's:ndi-in/PC (B)')[0].edits).ndiInputs, [{ id: 'PC (A)' }]);
  // Toute la liste changée d'un bloc : sans lui, avant et après.
  const whole = [change('hardware', '', [{ path: ['ndiInputs'], base: undefined, value: [{ id: 'X' }, { id: 'Y' }] }])];
  assert.deepEqual(withoutFlow(whole, 's:ndi-in/X')[0].edits[0].value, [{ id: 'Y' }]);
  assert.deepEqual(withoutFlow(withoutFlow(whole, 's:ndi-in/X'), 's:ndi-in/Y'), []);
  // Rien ne le vise : rien ne change.
  assert.equal(withoutFlow(list, 'd:yt'), list);
  // Ce qui ne se supprime pas.
  for (const n of ['s:sdi/c/1', 'd:sdi:c/1', 's:aes67/239.1.1.1:5004', 's:mxl/x', 'o:air/ch:A']) assert.equal(flowAt(n), null, n);
}
console.log('flows: ok');
