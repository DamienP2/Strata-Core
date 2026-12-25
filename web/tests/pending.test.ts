// Les changements en attente : gardés sur le serveur pour chaque personne (src/changes/sync.ts), et
// leurs conflits, par chemin (src/edits.ts) : `npm test`.
import { pendingSync, type Synced } from '../src/changes/sync.ts';
import { conflictsOf, hasPath, type Edit } from '../src/edits.ts';
import assert from 'node:assert';

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Un onglet, et ce que le serveur garde pour chaque personne (`session` : la sienne). */
function tab() {
  const kept: Record<string, string[]> = { ana: [], bob: ['à bob'] };
  const w = { session: 'ana', writes: [] as string[], refuse: false, hold: null as Promise<void> | null };
  let state: Synced<string> = { list: [], loaded: false, dirty: false };
  const sync = pendingSync<string>({
    get: () => state,
    set: (x) => (state = { ...state, ...x }),
    read: async () => {
      const who = w.session;
      await w.hold;
      return [...kept[who]];
    },
    write: async (list) => {
      const who = w.session;
      w.writes.push(`${who}:${list.join('+')}`);
      await w.hold;
      if (w.refuse) throw new Error('401');
      kept[who] = [...list];
    },
    delay: { send: 5, retry: 5 },
  });
  const change = (list: string[]) => {
    state = { ...state, list };
    sync.schedule();
  };
  return { w, kept, sync, change, state: () => state };
}

// Changé, puis envoyé ; relu dans un autre onglet.
{
  const x = tab();
  x.sync.setUser('ana');
  await x.sync.load();
  assert.equal(x.state().loaded, true);
  x.change(['un']);
  assert.equal(x.state().dirty, true);
  await wait(20);
  assert.deepEqual(x.kept.ana, ['un']);
  assert.equal(x.state().dirty, false);
  x.kept.ana = ['un', 'deux'];
  await x.sync.load();
  assert.deepEqual(x.state().list, ['un', 'deux']);
}

// Une autre personne dans le même onglet : rien de la première n'est montré ni envoyé.
{
  const x = tab();
  x.sync.setUser('ana');
  x.w.refuse = true;
  x.change(['secret']);
  await wait(12);
  assert.ok(x.w.writes.length >= 1);
  // La session finie : plus d'essais.
  x.sync.setUser(null);
  await wait(10);
  const tries = x.w.writes.length;
  await wait(20);
  assert.equal(x.w.writes.length, tries);
  assert.deepEqual(x.state().list, ['secret']);
  x.w.refuse = false;
  x.w.session = 'bob';
  x.sync.setUser('bob');
  assert.deepEqual(x.state(), { list: [], loaded: false, dirty: false });
  await x.sync.load();
  assert.deepEqual(x.state().list, ['à bob']);
  await wait(20);
  assert.deepEqual(x.kept.bob, ['à bob']);
  assert.equal(x.w.writes.length, tries);
}

// La même personne revient : ce qui n'était pas parti part.
{
  const x = tab();
  x.sync.setUser('ana');
  x.change(['un']);
  x.sync.setUser(null);
  await wait(15);
  assert.deepEqual(x.w.writes, []);
  x.sync.setUser('ana');
  await wait(20);
  assert.deepEqual(x.kept.ana, ['un']);
}

// Une lecture de la première encore en route quand l'autre arrive : ignorée.
{
  const x = tab();
  x.kept.ana = ['à ana'];
  let free = () => {};
  x.w.hold = new Promise<void>((r) => (free = r));
  x.sync.setUser('ana');
  const reading = x.sync.load();
  x.sync.setUser('bob');
  free();
  await reading;
  assert.deepEqual(x.state().list, []);
  assert.equal(x.state().loaded, false);
}

// Les conflits : reconnus par le champ, pas par son rang. La première ligne retirée, la seconde
// est encore dite changée ailleurs.
{
  const edits: Edit[] = [
    { path: ['name'], base: 'A', value: 'B' },
    { path: ['flows', { id: 'cam1' }, 'red'], base: '1', value: '2' },
    { path: ['flows', { id: 'cam2' }, 'red'], base: '1', value: '2' },
  ];
  const server = { name: 'A', flows: [{ id: 'cam1', red: '9' }, { id: 'cam2', red: '1' }] };
  const bad = conflictsOf(server, edits).map((e) => e.path);
  const flagged = (list: Edit[]) => list.map((e) => hasPath(bad, e.path));
  assert.deepEqual(flagged(edits), [false, true, false]);
  assert.deepEqual(flagged(structuredClone(edits.slice(1))), [true, false]);
  // Le début du chemin ne suffit pas.
  assert.equal(hasPath(bad, ['flows', { id: 'cam1' }]), false);
}

console.log('pending: ok');
