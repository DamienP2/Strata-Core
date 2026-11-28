// Les scopes de la sonde, en temps réel : calculés dans le navigateur sur chaque image affichée
// par la balise vidéo (l'image vue, à sa cadence). La forme d'onde (Y, parade YCbCr ou RGB) et le
// vecteurscope (Cb, Cr en BT.709). Le gamut et les niveaux légaux restent mesurés par le Core sur
// l'image 10 bits d'origine.
import { useEffect, type RefObject } from 'react';

export type WaveMode = 'Y' | 'YCbCr' | 'RGB';

const SW = 256; // largeur échantillonnée
const SH = 144; // hauteur échantillonnée
const LV = 128; // niveaux de la forme d'onde
const VS = 128; // côté du vecteurscope

/** Les cibles du vecteurscope (R, Mg, B, Cy, G, Yl) à 75 % ou 100 %, en coordonnées 0..1. */
export function targets(level: number): { name: string; x: number; y: number }[] {
  const cols: [string, number, number, number][] = [
    ['R', 1, 0, 0],
    ['Mg', 1, 0, 1],
    ['B', 0, 0, 1],
    ['Cy', 0, 1, 1],
    ['G', 0, 1, 0],
    ['Yl', 1, 1, 0],
  ];
  return cols.map(([name, r, g, b]) => {
    const [R, G, B] = [r * level, g * level, b * level];
    const y = 0.2126 * R + 0.7152 * G + 0.0722 * B;
    const pb = (B - y) / 1.8556;
    const pr = (R - y) / 1.5748;
    return { name, x: 0.5 + pb, y: 0.5 - pr };
  });
}

function draw(ctx: CanvasRenderingContext2D, counts: Uint32Array[], colors: [number, number, number][], w: number, h: number, sections: number, img: ImageData) {
  const d = img.data;
  d.fill(0);
  for (let i = 3; i < d.length; i += 4) d[i] = 255;
  let max = 1;
  for (const c of counts) for (let i = 0; i < c.length; i++) if (c[i] > max) max = c[i];
  const norm = Math.log1p(max * 0.5);
  const colW = Math.floor(w / sections);
  counts.forEach((c, s) => {
    const [cr, cg, cb] = colors[s];
    const cols = c.length / h;
    for (let x = 0; x < cols; x++) {
      for (let y = 0; y < h; y++) {
        const n = c[x * h + y];
        if (!n) continue;
        const a = Math.min(1, 0.25 + Math.log1p(n) / norm);
        const px = s * colW + Math.floor((x * colW) / cols);
        const py = h - 1 - y;
        const o = (py * w + px) * 4;
        d[o] = Math.min(255, d[o] + cr * a);
        d[o + 1] = Math.min(255, d[o + 1] + cg * a);
        d[o + 2] = Math.min(255, d[o + 2] + cb * a);
      }
    }
  });
  ctx.putImageData(img, 0, 0);
}

/** Calcule et dessine les scopes de `video` dans les deux canevas, à chaque image. */
export function useScopes(video: RefObject<HTMLVideoElement | null>, wave: RefObject<HTMLCanvasElement | null>, vec: RefObject<HTMLCanvasElement | null>, mode: WaveMode, on: boolean, overlay?: RefObject<HTMLCanvasElement | null>) {
  useEffect(() => {
    if (!on) return;
    const v = video.current;
    if (!v) return;
    const grab = document.createElement('canvas');
    grab.width = SW;
    grab.height = SH;
    const g = grab.getContext('2d', { willReadFrequently: true });
    if (!g) return;
    let stop = false;
    let handle = 0;
    let last = 0;
    const W = 256;
    const sections = mode === 'Y' ? 1 : 3;
    const colors: [number, number, number][] = mode === 'Y' ? [[93, 255, 155]] : mode === 'RGB' ? [[255, 107, 107], [93, 255, 155], [107, 168, 255]] : [[93, 255, 155], [201, 162, 255], [255, 194, 122]];
    const per = mode === 'Y' ? W : Math.floor(W / 3);
    const counts = Array.from({ length: sections }, () => new Uint32Array(per * LV));
    const vcount = new Uint32Array(VS * VS);
    let wimg: ImageData | null = null;
    let vimg: ImageData | null = null;
    const frame = () => {
      if (stop) return;
      const now = performance.now();
      const wc = wave.current;
      const vc = vec.current;
      if (v.readyState >= 2 && v.videoWidth && now - last > 30 && (wc || vc)) {
        last = now;
        g.drawImage(v, 0, 0, SW, SH);
        const px = g.getImageData(0, 0, SW, SH).data;
        counts.forEach((c) => c.fill(0));
        vcount.fill(0);
        for (let y = 0; y < SH; y++) {
          for (let x = 0; x < SW; x++) {
            const o = (y * SW + x) * 4;
            const r = px[o] / 255;
            const gg = px[o + 1] / 255;
            const b = px[o + 2] / 255;
            const Y = 0.2126 * r + 0.7152 * gg + 0.0722 * b;
            const pb = (b - Y) / 1.8556;
            const pr = (r - Y) / 1.5748;
            const col = Math.floor((x * per) / SW);
            const lv = (u: number) => Math.min(LV - 1, Math.max(0, Math.round(u * (LV - 1))));
            if (mode === 'Y') counts[0][col * LV + lv(Y)]++;
            else if (mode === 'RGB') {
              counts[0][col * LV + lv(r)]++;
              counts[1][col * LV + lv(gg)]++;
              counts[2][col * LV + lv(b)]++;
            } else {
              counts[0][col * LV + lv(Y)]++;
              counts[1][col * LV + lv(pb + 0.5)]++;
              counts[2][col * LV + lv(pr + 0.5)]++;
            }
            const vx = Math.min(VS - 1, Math.max(0, Math.round((pb + 0.5) * (VS - 1))));
            const vy = Math.min(VS - 1, Math.max(0, Math.round((0.5 - pr) * (VS - 1))));
            vcount[vy * VS + vx]++;
          }
        }
        if (wc) {
          const ctx = wc.getContext('2d');
          if (ctx) {
            if (!wimg || wimg.width !== W) wimg = ctx.createImageData(W, LV);
            draw(ctx, counts, colors, W, LV, sections, wimg);
            // La forme d'onde aussi sur l'image, si on l'y a mise.
            const oc = overlay?.current;
            const octx = oc?.getContext('2d');
            if (oc && octx) {
              octx.clearRect(0, 0, oc.width, oc.height);
              octx.drawImage(wc, 0, 0, oc.width, oc.height);
            }
          }
        }
        if (vc) {
          const ctx = vc.getContext('2d');
          if (ctx) {
            if (!vimg) vimg = ctx.createImageData(VS, VS);
            // Le vecteurscope : une seule section, les lignes déjà dans le bon sens.
            const rows = new Uint32Array(VS * VS);
            for (let x = 0; x < VS; x++) for (let y = 0; y < VS; y++) rows[x * VS + (VS - 1 - y)] = vcount[y * VS + x];
            draw(ctx, [rows], [[93, 255, 155]], VS, VS, 1, vimg);
          }
        }
      }
      const rv = v as HTMLVideoElement & { requestVideoFrameCallback?: (cb: () => void) => number };
      handle = rv.requestVideoFrameCallback ? rv.requestVideoFrameCallback(frame) : requestAnimationFrame(frame);
    };
    frame();
    return () => {
      stop = true;
      cancelAnimationFrame(handle);
    };
  }, [video, wave, vec, mode, on, overlay]);
}

export const WAVE_SIZE = { w: 256, h: LV };
export const VEC_SIZE = VS;
