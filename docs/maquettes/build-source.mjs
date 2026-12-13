// Construit docs/maquettes/source.html (un seul fichier, sans rien à charger) depuis src/source.html :
// le CSS commun (et celui du Core) de Strata (packages/ui : jetons, base, composants, police Inter), le F de la
// signature et les icônes lucide nommées dans la maquette (prises de lucide-react, déjà installé).
// Usage : node docs/maquettes/build-source.mjs
import fs from 'node:fs';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const root = path.resolve(here, '..', '..');
const styles = path.join(root, 'packages/ui/src/styles');
const icons = path.join(root, 'web/node_modules/lucide-react/dist/esm/icons');

let html = fs.readFileSync(path.join(here, 'src', 'source.html'), 'utf8');

let css = ['fonts.css', 'tokens.css', 'base.css', 'components.css', 'media.css'].map((f) => fs.readFileSync(path.join(styles, f), 'utf8')).join('\n');
// Les classes propres au Core (core-*), comme dans ses réglages.
css += '\n' + fs.readFileSync(path.join(root, 'web/src/core.css'), 'utf8');
css = css.replace(/url\('\.\/fonts\/(inter-\d+\.woff2)'\)/g, (_, f) => `url(data:font/woff2;base64,${fs.readFileSync(path.join(styles, 'fonts', f)).toString('base64')})`);
html = html.replace('/*CSS*/', () => css);

const F = fs.readFileSync(path.join(root, 'packages/ui/src/components/Brand.tsx'), 'utf8').match(/const F = '([^']+)'/)[1];
html = html.replace('/*F*/', F);

// Icônes : tout 'nom-en-minuscules' de la maquette qui existe dans lucide.
const names = new Set([...html.matchAll(/'([a-z0-9]+(?:-[a-z0-9]+)*)'/g)].map((m) => m[1]).filter((n) => fs.existsSync(path.join(icons, `${n}.mjs`))));
const map = {};
for (const n of names) {
  let src = fs.readFileSync(path.join(icons, `${n}.mjs`), 'utf8');
  const alias = src.match(/export \{ default \} from '\.\/([a-z0-9-]+)\.mjs'/);
  if (alias) src = fs.readFileSync(path.join(icons, `${alias[1]}.mjs`), 'utf8');
  const { node } = new Function(`return ${src.match(/const __iconData = (\{[\s\S]*?\n\});/)[1]}`)();
  map[n] = node.map(([tag, attrs]) => `<${tag} ${Object.entries(attrs).filter(([k]) => k !== 'key').map(([k, v]) => `${k}="${v}"`).join(' ')}/>`).join('');
}
html = html.replace('/*ICONS*/{}', JSON.stringify(map));

fs.writeFileSync(path.join(here, 'source.html'), html);
console.log(`source.html : ${names.size} icônes, ${(html.length / 1024).toFixed(0)} Ko`);
