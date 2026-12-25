// La lecture partagée d'une adresse (src/shared.ts) : `npm test`.
import { sharedReads } from '../src/shared.ts';
import assert from 'node:assert';

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
/** Attend que `ok` soit vrai (une seconde au plus). */
const until = async (ok: () => boolean, what: string) => {
  for (let i = 0; i < 200 && !ok(); i++) await wait(5);
  assert.ok(ok(), what);
};

const calls: Record<string, number> = {};
let flying = 0;
let most = 0;
let fail = false;
let value: unknown = { n: 1 };
const follow = sharedReads(async (path) => {
  calls[path] = (calls[path] ?? 0) + 1;
  most = Math.max(most, ++flying);
  await wait(5);
  flying--;
  if (fail) throw new Error('down');
  return structuredClone(value);
});

// Deux qui suivent la même adresse : une seule lecture, la même valeur.
const a: unknown[] = [];
const b: unknown[] = [];
const stopA = follow('/x', { ms: 10_000, got: (v) => a.push(v) });
const stopB = follow('/x', { ms: 10_000, got: (v) => b.push(v) });
await until(() => a.length > 0 && b.length > 0, 'les deux ont la réponse');
assert.equal(calls['/x'], 1);
assert.equal(a[0], b[0]);

// Un troisième arrive : la dernière valeur tout de suite, sans relire.
const c: unknown[] = [];
follow('/x', { ms: 10_000, got: (v) => c.push(v) })();
assert.deepEqual(c, [{ n: 1 }]);
assert.equal(calls['/x'], 1);

// Un quatrième, plus pressé : son délai vaut pour tous ; pareille, la valeur reste le même objet.
await wait(15);
const stopD = follow('/x', { ms: 10, got: () => {} });
await until(() => a.length >= 3, 'relue au délai le plus court');
assert.equal(a[a.length - 1], a[0]);
value = { n: 2 };
await until(() => (a[a.length - 1] as { n: number }).n === 2, 'la nouvelle valeur');
assert.equal(most, 1, 'une lecture à la fois');

// Une erreur : dite à chacun, et la lecture continue.
const errors: unknown[] = [];
const stopE = follow('/x', { ms: 10, got: () => {}, failed: (e) => errors.push(e) });
fail = true;
await until(() => errors.length >= 2, 'relue après une erreur');
fail = false;
const n = a.length;
await until(() => a.length > n, 'de nouveau lue');

// Plus personne : plus de lecture, et tout repart de zéro pour le suivant.
for (const stop of [stopA, stopB, stopD, stopE]) stop();
await wait(20);
const done = calls['/x'];
await wait(40);
assert.equal(calls['/x'], done);
const f: unknown[] = [];
const stopF = follow('/x', { ms: 10_000, got: (v) => f.push(v) });
assert.equal(f.length, 0);
await until(() => f.length === 1, 'relue');

// Parti pendant sa lecture : la réponse n'est donnée à personne.
const g: unknown[] = [];
follow('/y', { ms: 10, got: (v) => g.push(v) })();
await wait(20);
assert.deepEqual(g, []);
assert.equal(calls['/y'], 1);
stopF();

console.log('shared: ok');
