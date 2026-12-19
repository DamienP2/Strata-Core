// Construit docs/maquettes/liens.html (un seul fichier, sans rien à charger) depuis web/maquettes/ :
// Exploitation › Routage en liens (Sources | Destinations ; variantes A à 2 colonnes et B à 3 colonnes, grille) ; faite avec les vrais composants et leur vrai CSS.
// Usage : node docs/maquettes/build-liens.mjs
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const web = path.resolve(here, '..', '..', 'web');
const out = fs.mkdtempSync(path.join(os.tmpdir(), 'maquette-'));
execFileSync('npx', ['vite', 'build', '--config', 'maquettes/vite.config.ts', '--logLevel', 'warn'], { cwd: web, stdio: 'inherit', env: { ...process.env, MAQUETTE: 'liens', MAQUETTE_OUT: out } });

let html = fs.readFileSync(path.join(out, 'liens.html'), 'utf8');
const read = (ref) => fs.readFileSync(path.join(out, ref.replace(/^\.\//, '')), 'utf8');
html = html.replace(/<link rel="stylesheet"[^>]*href="([^"]+)"[^>]*>/g, (_, ref) => `<style>${read(ref)}</style>`);
// Le script à la fin du corps (il cherche #root dès son chargement).
let js = '';
html = html.replace(/<script type="module"[^>]*src="([^"]+)"[^>]*><\/script>/g, (_, ref) => ((js += read(ref).replace(/<\/script/g, '<\\/script')), ''));
html = html.replace('</body>', () => `<script type="module">${js}</script></body>`);
fs.writeFileSync(path.join(here, 'liens.html'), html);
fs.rmSync(out, { recursive: true, force: true });
console.log(`liens.html : ${(html.length / 1024).toFixed(0)} Ko`);
