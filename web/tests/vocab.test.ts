// Un mot par chose (revue UI/UX) : le dictionnaire français et le code n'emploient plus les mots
// retirés. `npm test`.
import assert from 'node:assert';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const root = join(import.meta.dirname, '..');
const fr = readFileSync(join(root, 'src/fr.ts'), 'utf8');

// Les traductions (à droite des deux-points).
const values = [...fr.matchAll(/^\s*(?:'(?:[^'\\]|\\.)*'|"(?:[^"\\]|\\.)*"|[\w$]+):\s*(['"])((?:(?!\1)[^\\]|\\.)*)\1/gm)].map((m) => m[2]);
assert.ok(values.length > 1000, 'dictionary read');

const banned: [RegExp, string][] = [
  [/esclave/i, 'PTP et serveurs : Suiveur, Membre'],
  [/Alimentée par/, 'Source'],
  [/\bRouge\b|\bBleu\b|Ports? 1 et 2/, 'les ports : A et B'],
  [/Démarrage…/, 'Démarre…'],
  [/\w\(s\)/, 'les pluriels : tn()'],
];
for (const [re, why] of banned) {
  const hit = values.filter((v) => re.test(v));
  assert.deepEqual(hit, [], `${re} → ${why}`);
}

// Le code : plus de choix de source hors du Routage, plus d'« Alimentée par ».
function* files(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) yield* files(p);
    else if (/\.tsx?$/.test(name)) yield p;
  }
}
for (const f of files(join(root, 'src'))) {
  const rel = relative(root, f);
  const src = readFileSync(f, 'utf8');
  assert.ok(!/t\('Fed by'\)/.test(src), `${rel}: « Fed by » → Source`);
  assert.ok(!/\bSourcePick\b/.test(src), `${rel}: la source se choisit dans le Routage seulement`);
}
console.log('vocab: ok');
