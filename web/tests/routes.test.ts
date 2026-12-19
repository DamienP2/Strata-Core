// Le routage en attente (src/settings/routes.ts) : `npm test`.
import assert from 'node:assert';
import { inputId, outValue, parseChannel, parseInput, plan, routesDoc } from '../src/settings/routes.ts';

const doc = routesDoc(
  [
    { id: 'sdi:c0/1', name: 'SDI 1', plugin: '', channel: '', source: 'sdi/c0/2' },
    { id: 'sdi:c0/3', name: 'SDI 3', plugin: 'air', channel: 'a', source: '' },
    { id: 'yt', name: 'YouTube', plugin: '', channel: '', source: '' },
  ],
  [{ plugin: 'livecut', id: 'c1', name: 'Cam 1', source: '2110in/cam', kinds: [], relay: false, busy: true, locked: false }],
  {},
  (p) => (p === 'livecut' ? 'LiveCut' : p),
);
assert.deepEqual(doc.to, { 'sdi:c0/1': 's:sdi/c0/2', 'sdi:c0/3': 'p:air:a', yt: '', 'in:livecut/c1': 's:2110in/cam' });
assert.equal(doc.names['in:livecut/c1'], 'LiveCut · Cam 1');
assert.equal(inputId('air', 'r 1'), 'in:air/r 1');
assert.deepEqual(parseInput('in:air/r/1'), { plugin: 'air', input: 'r/1' });
assert.equal(parseInput('sdi:c0/1'), null);
assert.deepEqual(parseChannel('p:air:a:b'), { plugin: 'air', channel: 'a:b' });
assert.deepEqual(parseChannel('p:air:'), { plugin: 'air', channel: '' });
assert.equal(outValue({ plugin: 'air', channel: '', source: 'x' }), 'p:air:');

// Rien de changé : rien à envoyer.
assert.deepEqual(plan(doc.to, doc.to), []);
// SDI 3 prend la source de SDI 1, SDI 1 va au player A d'Air (avec SDI 3 retirée), YouTube aussi,
// Cam 1 est vidée.
const now = { ...doc.to, 'sdi:c0/3': 's:sdi/c0/2', 'sdi:c0/1': 'p:air:a', yt: 'p:air:a', 'in:livecut/c1': '' };
const calls = plan(doc.to, now);
assert.deepEqual(
  calls.map((c) => [c.path, c.body]),
  [
    ['/api/destinations/feed', { id: 'sdi:c0/3', source: 'sdi/c0/2', force: true }],
    ['/api/apps/livecut/inputs/c1', { source: '', force: true }],
    ['/api/apps/air/outputs', { channel: 'a', outputs: ['sdi:c0/1', 'yt'], force: true }],
  ],
);
// Une entrée qui prend une source : en dernier, après les canaux.
const later = plan(doc.to, { ...doc.to, 'in:livecut/c1': 's:sdi/c0/2', yt: 's:pattern/bars' });
assert.deepEqual(
  later.map((c) => c.path),
  ['/api/destinations/feed', '/api/apps/livecut/inputs/c1'],
);
console.log('routes : ok');
