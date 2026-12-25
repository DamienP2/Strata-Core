// Ce qui se réunit sans rien écraser : la fenêtre d'un flux 2110 et les réglages du moment
// (hardware/flowMerge.ts), le journal lu et ses lignes en direct (health/merge.ts) : `npm test`.
import { mergeForm, undoForm } from '../src/settings/hardware/flowMerge.ts';
import { mergeLines, pushedOut } from '../src/settings/health/merge.ts';
import assert from 'node:assert';

interface F {
  id: string;
  name?: string;
  red?: string;
  enabled?: boolean;
  feed?: string;
  setBy?: string;
  label?: string;
}

// Le nom changé ici ; NMOS a branché le flux et le Routage changé sa source entre-temps : gardés.
const was: F[] = [{ id: 'cam', name: 'CAM', red: '239.0.0.1:1', enabled: true, feed: 'a' }];
const form: F[] = [{ id: 'cam', name: 'CAM 1', red: '239.0.0.1:1', enabled: true, label: '' }];
const now: F[] = [{ id: 'cam', name: 'CAM', red: '239.0.0.9:1', enabled: true, feed: 'b', setBy: 'nmos' }];
const put = mergeForm(now, was, form, []);
assert.deepEqual(put, [{ id: 'cam', name: 'CAM 1', red: '239.0.0.9:1', enabled: true, feed: 'b', setBy: 'nmos' }]);
// Annuler : seul le nom revient.
assert.deepEqual(undoForm(put, was, form), now);
// Remis à la main comme à l'ouverture : plus changé.
assert.deepEqual(mergeForm(put, was, [{ ...form[0], name: 'CAM' }], form), now);
// L'interrupteur d'un émetteur n'est pas au formulaire.
const cut: F[] = [{ ...was[0], enabled: false }];
assert.equal(mergeForm(cut, was, form, [], ['enabled'])[0].enabled, false);
assert.equal(undoForm(cut, was, form, ['enabled'])[0].enabled, false);
// Une essence ajoutée par la fenêtre, une autre retirée ; Annuler remet les deux.
const two: F[] = [{ id: 'v', name: 'X' }, { id: 'a', name: 'X' }];
const want: F[] = [{ id: 'v', name: 'X' }, { id: 'anc', name: 'X' }];
const mixed = mergeForm(two, two, want, []);
assert.deepEqual(mixed.map((x) => x.id), ['v', 'anc']);
assert.deepEqual(undoForm(mixed, two, want), two);
// Ajoutée ailleurs : gardée des deux côtés ; retirée ailleurs : elle ne revient pas.
const more = [...two, { id: 'b', name: 'X' }];
assert.deepEqual(mergeForm(more, two, two, []).map((x) => x.id), ['v', 'a', 'b']);
assert.deepEqual(undoForm(more, two, two).map((x) => x.id), ['v', 'a', 'b']);
assert.deepEqual(undoForm([two[0]], two, two).map((x) => x.id), ['v']);

// Le journal : une ligne arrivée pendant la lecture, déjà dedans ou pas.
const key = (x: { at: number; m: string }) => `${x.at}|${x.m}`;
const page = [{ at: 5, m: 'e' }, { at: 3, m: 'c' }, { at: 1, m: 'a' }];
assert.equal(mergeLines(page, [], key), page);
assert.equal(mergeLines(page, [{ at: 5, m: 'e' }], key), page);
assert.deepEqual(mergeLines(page, [{ at: 6, m: 'f' }, { at: 5, m: 'e' }, { at: 4, m: 'd' }], key).map((x) => x.m), ['f', 'e', 'd', 'c', 'a']);
assert.deepEqual(mergeLines([], page, key), page);
// Deux lignes pareilles restent deux.
assert.equal(mergeLines(page, [{ at: 5, m: 'e' }, { at: 5, m: 'e' }], key).length, 4);
// Une nouvelle action en pousse une autre hors de la page.
assert.deepEqual(pushedOut(page, [{ at: 7, m: 'g' }, { at: 5, m: 'e' }, { at: 3, m: 'c' }], key), [{ at: 1, m: 'a' }]);
assert.deepEqual(pushedOut(page, page, key), []);

console.log('merge: ok');
