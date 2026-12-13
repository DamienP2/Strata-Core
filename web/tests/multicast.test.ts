// La convention multicast (src/settings/hardware/multicast.ts) : `npm test`.
import assert from 'node:assert';
import { DEFAULT_CONVENTION as C, address, badFields, firstNum, issues, legsFor, manualLegs, secondBytes } from '../src/settings/hardware/multicast.ts';

// Équipement 23, flux 1 : vidéo sur A et B, port 20000 ; son 2 ; ANC.
assert.equal(address(C, 'video', 20, 'a', 23, 1), '239.21.23.1:20000');
assert.equal(address(C, 'video', 20, 'b', 23, 1), '239.22.23.1:20000');
assert.equal(address(C, 'audio2', 30, 'a', 23, 1), '239.31.23.2:30000');
assert.equal(address(C, 'anc', 40, 'a', 23, 1), '239.41.23.1:40000');
assert.equal(address(C, 'video', 22, 'a', 23, 2), '239.21.23.2:22000');
// Au-delà de 254 : l'ID suivant.
assert.equal(address(C, 'video', 20, 'a', 30, 254), '239.21.30.254:20000');
assert.equal(address(C, 'video', 20, 'a', 30, 255), '239.21.31.1:20000');
assert.equal(address(C, 'audio1', 30, 'a', 30, 300), '239.31.32.91:30000');
assert.equal(address(C, 'video', 20, 'a', 254, 255), null);
assert.deepEqual(secondBytes(C), [21, 22, 31, 32, 41, 42]);
assert.deepEqual(legsFor(C, 'audio1', 30, 'b', 2), { red: '239.32.1.3:30000', blue: null });

// Validation.
assert.deepEqual(issues(C), []);
const bad = (f: (c: typeof C) => void) => {
  const c = structuredClone(C);
  f(c);
  return { issues: issues(c), fields: badFields(c) };
};
assert.ok(bad((c) => (c.prefix = 240)).fields.has('prefix'));
assert.ok(bad((c) => (c.r.b = 1)).fields.has('r.a'));
assert.ok(bad((c) => (c.e.audio = 2)).fields.has('e.video'));
assert.ok(bad((c) => (c.ports['30'] = 30001)).issues.includes('A port is odd'));
assert.ok(bad((c) => (c.ports['22'] = 20000)).fields.has('ports.20'));
assert.ok(bad((c) => (c.ids = [10, 5])).fields.has('ids.0'));
assert.ok(bad((c) => (c.core = 255)).fields.has('core'));
assert.equal(bad((c) => (c.core = 7)).fields.size, 0);

// Une adresse saisie à la main : son écart, avec l'adresse prévue.
const flow = (id: string, essence: 'video' | 'audio' | 'data', red: string, blue: string) => ({ id, name: 'PGM', group: 'pgm', direction: 'output', essence, red, blue, num: 1 }) as never;
const g = [flow('v', 'video', '239.21.1.1:20000', '239.22.1.1:20000'), flow('a1', 'audio', '239.31.1.50:30000', '239.32.1.1:30000'), flow('a2', 'audio', '239.31.1.2:30000', '239.32.1.2:30000')];
assert.deepEqual(manualLegs(C, g, g[0]), {});
assert.deepEqual(manualLegs(C, g, g[1]), { red: '239.31.1.1:30000' });
assert.equal(firstNum(g), 2);
console.log('multicast : ok');
