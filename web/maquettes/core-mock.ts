// Ce qu'il faut pour montrer les vraies pages du Core sans serveur : un faux `fetch` (les réponses de
// l'API, données par la maquette), l'adresse de la page tenue en mémoire (un fichier ouvert tel quel
// ne peut pas changer la sienne), les aperçus des flux dessinés sur place, et les changements en
// attente rangés sous la page montrée. Importé en premier par les maquettes qui s'en servent
// (st2110.tsx, sdi.tsx).
import { create } from 'zustand';
import { addTranslations, installEscape, installTooltips, setLang, setTheme } from '@strata/ui';
import { fr } from '../src/fr';
import { usePendingStore } from '../src/changes/store';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- L'adresse de la page ----------
export const useMockPath = create<{ path: string }>(() => ({ path: '/reglages' }));
const go = (url?: string | URL | null) => {
  if (url != null) useMockPath.setState({ path: String(url) });
};
history.pushState = (_s: unknown, _t: string, url?: string | URL | null) => go(url);
history.replaceState = (_s: unknown, _t: string, url?: string | URL | null) => go(url);

/** La page où un changement est noté (`/reglages/flux/st2110/reglages`), et celle de son récapitulatif. */
let notedAt = { edit: '/reglages', change: '/reglages' };
export function noteAt(edit: string, change = edit) {
  notedAt = { edit, change };
}
// Un changement porte l'adresse du fichier : il prend celle de la page montrée.
usePendingStore.subscribe((st) => {
  const off = (p?: string) => !!p && !p.startsWith('/reglages');
  if (!st.list.some((c) => off(c.page) || c.edits.some((e) => off(e.page)))) return;
  usePendingStore.setState({
    list: st.list.map((c) => ({ ...c, page: off(c.page) ? notedAt.change : c.page, edits: c.edits.map((e) => (off(e.page) ? { ...e, page: notedAt.edit } : e)) })),
  });
});

// ---------- Le faux serveur ----------
export type Route = (method: string, path: string, body: unknown) => unknown;
let route: Route = () => undefined;
export function serve(r: Route) {
  route = r;
}

const real = window.fetch.bind(window);
window.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
  const url = typeof input === 'string' ? input : input instanceof URL ? input.pathname + input.search : input.url;
  if (!url.startsWith('/api/')) return real(input, init);
  const method = (init?.method ?? 'GET').toUpperCase();
  const body = typeof init?.body === 'string' ? JSON.parse(init.body) : undefined;
  await new Promise((r) => setTimeout(r, method === 'GET' ? 20 : 250));
  let out: unknown;
  try {
    out = route(method, url, body) ?? common(method, url);
  } catch (e) {
    return new Response(String((e as Error).message ?? e), { status: 400 });
  }
  if (out === undefined) {
    console.warn('maquette : pas de réponse pour', method, url);
    return new Response('not found', { status: 404 });
  }
  return new Response(JSON.stringify(out), { status: 200, headers: { 'Content-Type': 'application/json' } });
};

function common(method: string, url: string): unknown {
  const path = url.split('?')[0];
  if (path === '/api/me/changes') return method === 'GET' ? { changes: [] } : {};
  if (path === '/api/apps') return { apps: APPS };
  if (path === '/api/sources') return { sources: [] };
  if (path === '/api/sources/usage') return { sources: [] };
  if (path === '/api/features') return { features: [] };
  if (path === '/api/destinations') return { destinations: [], plugins: [], channels: [], sources: [] };
  return undefined;
}

export const APPS = [
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid' },
  { id: 'recplay', name: 'RecPlay', icon: 'recplay' },
];

// ---------- Les aperçus ----------
/** L'image d'un aperçu (`/api/…/preview.jpg`) : dessinée par la maquette ; rien : pas d'image. */
let pictures: (path: string) => { hue: number; label: string } | null = () => null;
export function picture(fn: typeof pictures) {
  pictures = fn;
}
const cv = document.createElement('canvas');
cv.width = 320;
cv.height = 180;
function draw(hue: number, label: string): string {
  const g = cv.getContext('2d')!;
  const tm = Date.now() / 1000;
  const grad = g.createLinearGradient(0, 0, 320, 180);
  grad.addColorStop(0, `hsl(${hue} 45% 18%)`);
  grad.addColorStop(0.55, `hsl(${(hue + 40) % 360} 40% 34%)`);
  grad.addColorStop(1, `hsl(${(hue + 80) % 360} 55% 52%)`);
  g.fillStyle = grad;
  g.fillRect(0, 0, 320, 180);
  g.fillStyle = 'rgba(255,255,255,.12)';
  g.beginPath();
  g.arc(160 + Math.sin(tm / 2 + hue) * 90, 95 + Math.cos(tm / 3) * 22, 34, 0, Math.PI * 2);
  g.fill();
  g.fillStyle = 'rgba(0,0,0,.45)';
  g.fillRect(8, 148, 12 + label.length * 9, 24);
  g.fillStyle = '#fff';
  g.font = '600 15px system-ui, sans-serif';
  g.fillText(label, 14, 166);
  return cv.toDataURL('image/jpeg', 0.75);
}
function mapImg(src: string): string {
  if (!src.startsWith('/api/') || !src.includes('preview.jpg')) return src;
  const p = pictures(src.split('?')[0]);
  return p ? draw(p.hue, p.label) : src;
}
const desc = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, 'src')!;
Object.defineProperty(HTMLImageElement.prototype, 'src', {
  configurable: true,
  get() {
    return desc.get!.call(this);
  },
  set(v: string) {
    desc.set!.call(this, mapImg(String(v)));
  },
});
const setAttr = Element.prototype.setAttribute;
Element.prototype.setAttribute = function (name: string, value: string) {
  return setAttr.call(this, name, this instanceof HTMLImageElement && name === 'src' ? mapImg(String(value)) : value);
};

/** Une copie (les réponses ne partagent rien avec l'état du faux serveur). */
export const clone = <T,>(v: T): T => structuredClone(v);
