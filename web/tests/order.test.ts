// Les réponses arrivées dans le désordre (src/order.ts) : `npm test`.
import { inOrder } from '../src/order.ts';
import assert from 'node:assert';

// Une lecture lente, partie avant, arrive après la récente : elle ne la remplace pas.
let shown = '';
const turn = inOrder();
const read = async (value: string, after: Promise<unknown>) => {
  const mine = turn();
  await after;
  if (mine()) shown = value;
};
let free = () => {};
const slow = read('ancienne', new Promise<void>((r) => (free = r)));
await read('récente', Promise.resolve());
assert.equal(shown, 'récente');
free();
await slow;
assert.equal(shown, 'récente');

// Dans l'ordre : toutes comptent, chacune une fois.
const a = turn();
const b = turn();
assert.equal(a(), true);
assert.equal(b(), true);
assert.equal(b(), false);

// Une valeur posée (la réponse d'une écriture) : les lectures parties avant ne comptent plus.
const before = turn();
turn()();
assert.equal(before(), false);
assert.equal(turn()(), true);

console.log('order: ok');
