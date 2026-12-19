// Construit docs/maquettes/composants.html (un seul fichier, sans rien à charger) depuis web/maquettes/ : la
// page de choix des composants du Core (variantes par famille, en-têtes de page), faite avec les vrais
// composants et le vrai CSS du Core, plus les jetons proposés par l'audit UI.
// Usage : node docs/maquettes/build-composants.mjs
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const web = path.resolve(here, '..', '..', 'web');
const out = fs.mkdtempSync(path.join(os.tmpdir(), 'maquette-'));
execFileSync('npx', ['vite', 'build', '--config', 'maquettes/vite.config.ts', '--logLevel', 'warn'], { cwd: web, stdio: 'inherit', env: { ...process.env, MAQUETTE: 'composants', MAQUETTE_OUT: out } });

let html = fs.readFileSync(path.join(out, 'composants.html'), 'utf8');
const read = (ref) => fs.readFileSync(path.join(out, ref.replace(/^\.\//, '')), 'utf8');
html = html.replace(/<link rel="stylesheet"[^>]*href="([^"]+)"[^>]*>/g, (_, ref) => `<style>${read(ref)}</style>`);
// Le script à la fin du corps (il cherche #root dès son chargement).
let js = '';
html = html.replace(/<script type="module"[^>]*src="([^"]+)"[^>]*><\/script>/g, (_, ref) => ((js += read(ref).replace(/<\/script/g, '<\\/script')), ''));
html = html.replace('</body>', () => `<script type="module">${js}</script></body>`);
fs.writeFileSync(path.join(here, 'composants.html'), html);
fs.rmSync(out, { recursive: true, force: true });
console.log(`composants.html : ${(html.length / 1024).toFixed(0)} Ko`);
