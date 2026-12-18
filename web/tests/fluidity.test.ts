// La ligne Fluidité (src/settings/hardware/fluidity.ts) : `npm test`.
import assert from 'node:assert';
import { fluidityDetail, fluidityParts, fluidityWarn, type Fluidity } from '../src/settings/hardware/fluidity.ts';

const t = (k: string, v?: Record<string, string | number>) => k.replace(/\{(\w+)\}/g, (_, n) => String(v?.[n] ?? ''));
const calm: Fluidity = {
  read: { repeated: 0, skipped: 0, late: 0, tooOld: 0, holes: 0, ahead: 0, resyncs: 0, empty: 0, latency: 3, lag: 3, ring: 12 },
  wake: { maxUs: 420, p99Us: 100, over: 0, realtime: true },
  device: { queue: 3, queueMin: 2, late: 0, dropped: 0, repeats: 0, refused: 0, missedTicks: 0, referenceLocked: true, driftPpm: 0.04 },
  slips: 0,
  recent: 0,
  history: [0],
};
assert.deepEqual(fluidityParts(calm, t), ['0 slips', 'latency 3', 'queue 3', 'wake 0,4 ms', '0 ppm']);
assert.equal(fluidityDetail(calm, t), '');
assert.equal(fluidityWarn(calm), false);

const rough: Fluidity = {
  ...calm,
  read: { ...calm.read!, repeated: 9, late: 4, holes: 5, skipped: 2 },
  device: { ...calm.device!, repeats: 3, referenceLocked: false, driftPpm: -12.3 },
  slips: 14,
  recent: 8,
};
assert.deepEqual(fluidityParts(rough, t), ['14 slips', '8 in 10 min', 'latency 3', 'queue 3', 'wake 0,4 ms', '-12,3 ppm', 'REF lost']);
assert.equal(fluidityDetail(rough, t), 'source late : 4 · writer holes : 5 · skipped : 2 · card: repeated : 3');
assert.equal(fluidityWarn(rough), true);
// Une entrée : sa file, ce qu'elle perd.
const input: Fluidity = { input: { lost: 2, dropped: 1, holes: 0, repeated: 0, queue: 1, driftPpm: 14 }, slips: 3, recent: 0, history: [] };
assert.deepEqual(fluidityParts(input, t), ['3 slips', 'queue 1', '14 ppm']);
assert.equal(fluidityDetail(input, t), 'lost : 2 · dropped (source fast) : 1');
console.log('fluidity: ok');
