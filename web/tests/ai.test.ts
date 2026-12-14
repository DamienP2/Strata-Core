// La place d'un modèle d'IA sur la carte (src/settings/ai.ts) : `npm test`.
import { fit, go, mo, shortGpu } from '../src/settings/ai.ts';
import assert from 'node:assert';

const gpu = { pci: '0000:01:00.0', name: 'NVIDIA RTX 4000 Ada Generation', memoryMb: 20475, freeMb: 1000 };
const none = { loaded: null };
// Sans carte ou sans estimation : on ne sait pas.
assert.deepEqual(fit({ id: 'a', gpuMb: 600 }, none, null), { kind: 'unknown' });
assert.deepEqual(fit({ id: 'a', gpuMb: undefined }, none, gpu), { kind: 'unknown' });
// Plus grand que la carte entière : incompatible.
assert.deepEqual(fit({ id: 'a', gpuMb: 30000 }, none, gpu), { kind: 'bad' });
// Tient dans ce qui est libre.
assert.deepEqual(fit({ id: 'a', gpuMb: 600 }, none, gpu), { kind: 'fits', room: 1000 });
// Ne tient pas…
assert.deepEqual(fit({ id: 'b', gpuMb: 1500 }, none, gpu), { kind: 'short', room: 1000, missing: 500 });
// …sauf en comptant la mémoire du modèle qu'il remplace.
assert.deepEqual(fit({ id: 'b', gpuMb: 1500 }, { loaded: { model: 'a', memoryMb: 600 } }, gpu), { kind: 'fits', room: 1600 });
// Le modèle déjà chargé.
assert.deepEqual(fit({ id: 'a', gpuMb: 600 }, { loaded: { model: 'a', memoryMb: 600 } }, gpu), { kind: 'loaded' });
// Mémoire libre inconnue.
assert.deepEqual(fit({ id: 'a', gpuMb: 600 }, none, { ...gpu, freeMb: null }), { kind: 'unknown' });

assert.equal(shortGpu('NVIDIA GeForce RTX 2080'), 'RTX 2080');
assert.equal(shortGpu('NVIDIA RTX 4000 Ada Generation'), 'RTX 4000 Ada');
assert.equal(mo(600), '600 Mo');
assert.equal(mo(1536, 'en'), '1.5 GB');
assert.equal(go(3482, 'en'), '3.4');
console.log('ai: ok');
