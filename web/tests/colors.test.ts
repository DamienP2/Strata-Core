// Aucune couleur écrite en dur hors des jetons (packages/ui/src/styles/tokens.css) : `npm test`.
// Les feuilles et le code de l'interface n'emploient que var(--…). Exceptions : le rendu 3D (three.js)
// et les valeurs de données (couleur par défaut d'un générateur, d'un fond), listées ci-dessous.
import assert from 'node:assert';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const root = join(import.meta.dirname, '..', '..');
const dirs = ['web/src', 'packages/ui/src'];
const skip = new Set(['packages/ui/src/styles/tokens.css', 'web/src/settings/hardware/render3d.ts', 'web/src/settings/studios/plateau/plateau.ts']);
// Des données, pas du style : la couleur proposée pour une nouvelle mire, le fond noir par défaut, une lampe.
const allowed = new Set(["web/src/settings/Patterns.tsx:'#336699'", "web/src/settings/streams/windows.tsx:'#000000'", "web/src/settings/studios/fixtures.ts:'#5f6dff'", "web/src/settings/studios/plateau/set.ts:'#ffedd2'", "web/src/settings/studios/plateau/set.ts:'#ffe2c4'"]);

const css = /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|oklch|lab|lch)\(/g;
const code = /['"`]#[0-9a-fA-F]{3,8}['"`]|\b(?:rgba?|hsla?)\(/g;

function* files(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) yield* files(p);
    else if (/\.(css|tsx?)$/.test(name)) yield p;
  }
}

const found: string[] = [];
for (const d of dirs) {
  for (const f of files(join(root, d))) {
    const rel = relative(root, f);
    if (skip.has(rel)) continue;
    const isCss = rel.endsWith('.css');
    readFileSync(f, 'utf8')
      .split('\n')
      .forEach((line, i) => {
        // Les commentaires CSS ne comptent pas (une ligne entière en /* … */).
        const l = isCss ? line.replace(/\/\*.*?\*\//g, '') : line;
        for (const m of l.matchAll(isCss ? css : code)) {
          const v = m[0].replace(/"/g, "'");
          if (allowed.has(`${rel}:${v}`)) continue;
          found.push(`${rel}:${i + 1} ${m[0]}`);
        }
      });
  }
}

assert.deepEqual(found, [], `Couleurs en dur (utiliser un jeton de tokens.css) :\n${found.join('\n')}`);
console.log('colors: ok');
