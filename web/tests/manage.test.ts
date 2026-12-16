// Les adresses de Flux › Gestion des flux (src/settings/manage.ts) : `npm test`.
import assert from 'node:assert';
import { destKindOf, kindOfDest, managePath, resolveManage, type ManageKind } from '../src/settings/manage.ts';

const all: ManageKind[] = ['all', '2110', 'sdi', 'ndi', 'ip', 'mire'];
assert.equal(managePath('in', 'sdi'), '/reglages/flux/gestion/entrees/sdi');
assert.equal(managePath('out', '2110'), '/reglages/flux/gestion/sorties/2110');
assert.equal(managePath('in', 'all'), '/reglages/flux/gestion/entrees/tous');

// Une page : son sens et son type.
assert.deepEqual(resolveManage('flux/gestion/entrees/mire', all), { side: 'in', kind: 'mire' });
assert.deepEqual(resolveManage('flux/gestion/sorties/ip', all), { side: 'out', kind: 'ip' });
// « Tous » : tous les types.
assert.deepEqual(resolveManage('flux/gestion/sorties/tous', all), { side: 'out', kind: 'all' });
assert.deepEqual(resolveManage('flux/gestion/entrees/all', all), { redirect: '/reglages/flux/gestion/entrees/tous' });
// Une mire n'est qu'une entrée ; un type dont la fonction est coupée n'a pas d'onglet.
assert.deepEqual(resolveManage('flux/gestion/sorties/mire', all), { redirect: '/reglages/flux/gestion/sorties/tous' });
assert.deepEqual(resolveManage('flux/gestion/entrees/2110', ['all', 'sdi', 'mire']), { redirect: '/reglages/flux/gestion/entrees/tous' });
// Incomplète : le sens et le type laissés.
assert.deepEqual(resolveManage('flux/gestion', all), { redirect: '/reglages/flux/gestion/entrees/tous' });
assert.deepEqual(resolveManage('flux/gestion', all, { side: 'out', out: 'ndi' }), { redirect: '/reglages/flux/gestion/sorties/ndi' });
assert.deepEqual(resolveManage('flux/gestion/entrees', all, { in: 'ip' }), { redirect: '/reglages/flux/gestion/entrees/ip' });
assert.deepEqual(resolveManage('flux/gestion/entrees', all, { in: 'gone' }), { redirect: '/reglages/flux/gestion/entrees/tous' });
// L'ancienne page Sorties : Gestion des flux › Sorties.
assert.deepEqual(resolveManage('flux/sorties', all), { redirect: '/reglages/flux/gestion/sorties/tous' });
assert.deepEqual(resolveManage('flux/sorties', all, { out: 'sdi' }), { redirect: '/reglages/flux/gestion/sorties/sdi' });
// Les autres pages : rien.
assert.equal(resolveManage('flux/sdi/in', all), null);
assert.equal(resolveManage('flux/gestionnaire', all), null);
// Les types des sorties de /api/destinations.
assert.equal(kindOfDest('stream'), 'ip');
assert.equal(kindOfDest('2110'), '2110');
assert.equal(destKindOf('ip'), 'stream');
console.log('manage : ok');
