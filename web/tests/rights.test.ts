// Les droits d'un plugin par rubrique : l'accès d'une rubrique, et celui de l'appli entière.
import assert from 'node:assert/strict';
import { rubricsOf } from '../src/settings/rubrics.ts';

const r = (id: string, group: string, name = id) => ({ id, group, name });

// Une seule rubrique : son accès est à part (il suit celui du groupe).
let q = rubricsOf([r('a.access', 'A', 'Accès'), r('a.do', 'A')]);
assert.deepEqual(q.map((x) => [x.name, x.access?.id, x.list.length]), [['A', 'a.access', 1]]);

// Plusieurs rubriques, l'accès de l'appli sans rubrique : il n'en fait pas une.
q = rubricsOf([{ id: 'a.access', name: 'Accès' }, r('a.play', 'Antenne'), r('a.lib', 'Sons')]);
assert.deepEqual(q.map((x) => [x.name, x.access?.id]), [['Antenne', undefined], ['Sons', undefined]]);

// Plusieurs rubriques, chacune son accès : il la commande.
q = rubricsOf([r('cut.access', 'Extraction', 'Accès'), r('cut.make', 'Extraction'), r('set', 'Réglages')]);
assert.deepEqual(q.map((x) => [x.name, x.access?.id]), [['Extraction', 'cut.access'], ['Réglages', undefined]]);

console.log('rights: ok');
