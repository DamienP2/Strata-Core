// Construit docs/maquettes/synchro.html (un seul fichier, sans rien à charger) depuis web/maquettes/ : la
// page Synchro simplifiée (verdict, chaîne, obligations, réglages, surveillance), faite avec les vrais composants et leur vrai CSS.
// Usage : node docs/maquettes/build-synchro.mjs
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const web = path.resolve(here, '..', '..', 'web');
const out = fs.mkdtempSync(path.join(os.tmpdir(), 'maquette-'));
execFileSync('npx', ['vite', 'build', '--config', 'maquettes/vite.config.ts', '--logLevel', 'warn'], { cwd: web, stdio: 'inherit', env: { ...process.env, MAQUETTE: 'synchro', MAQUETTE_OUT: out } });

let html = fs.readFileSync(path.join(out, 'synchro.html'), 'utf8');
const read = (ref) => fs.readFileSync(path.join(out, ref.replace(/^\.\//, '')), 'utf8');
html = html.replace(/<link rel="stylesheet"[^>]*href="([^"]+)"[^>]*>/g, (_, ref) => `<style>${read(ref)}</style>`);
// Le script à la fin du corps (il cherche #root dès son chargement).
let js = '';
html = html.replace(/<script type="module"[^>]*src="([^"]+)"[^>]*><\/script>/g, (_, ref) => ((js += read(ref).replace(/<\/script/g, '<\\/script')), ''));
html = html.replace('</body>', () => `<script type="module">${js}</script></body>`);
fs.writeFileSync(path.join(here, 'synchro.html'), html);
fs.rmSync(out, { recursive: true, force: true });
console.log(`synchro.html : ${(html.length / 1024).toFixed(0)} Ko`);
