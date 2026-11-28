// Les scopes de la sonde, en temps réel : calculés dans le navigateur sur chaque image affichée
// par la balise vidéo (l'image vue, à sa cadence), dessinés en haute définition (à la densité de
// l'écran) avec leurs graticules : forme d'onde en Y, parade YCbCr ou RGB (échelle en % et en mV,
// limites légales), vecteurscope BT.709 (cercle gradué, cibles à 75 ou 100 % avec leurs
// tolérances, ligne des carnations, trace verte ou en couleur, loupe ×2). Le gamut et les niveaux
// légaux restent mesurés par le Core sur l'image 10 bits d'origine.
import { useEffect, type RefObject } from 'react';

export type WaveMode = 'Y' | 'YCbCr' | 'RGB';

export interface ScopeOpts {
  mode: WaveMode;
  /** Les cibles du vecteurscope : 75 % ou 100 %. */
  scale: 0.75 | 1;
  /** L'intensité de la trace (0,3 à 3). */
  gain: number;
  /** La trace du vecteurscope dans les couleurs de l'image. */
  color: boolean;
  /** La loupe du vecteurscope (×2 : les faibles saturations). */
  zoom: 1 | 2;
}

const SW = 384; // largeur échantillonnée
const SH = 216; // hauteur échantillonnée
const LV = 256; // niveaux de la forme d'onde
const VS = 256; // côté du vecteurscope

const COLORS: Record<WaveMode, [number, number, number][]> = {
  Y: [[120, 255, 170]],
  YCbCr: [[200, 255, 215], [110, 160, 255], [255, 120, 140]],
  RGB: [[255, 90, 90], [90, 255, 140], [100, 150, 255]],
};
const LABELS: Record<WaveMode, string[]> = { Y: ['Y'], YCbCr: ['Y', 'Cb', 'Cr'], RGB: ['R', 'G', 'B'] };

/** Les cibles du vecteurscope (R, Mg, B, Cy, G, Yl) : Pb, Pr entre −0,5 et 0,5. */
export function targets(level: number): { name: string; pb: number; pr: number }[] {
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
    return { name, pb: (B - y) / 1.8556, pr: (R - y) / 1.5748 };
  });
}

/** Le canevas à la taille où il est affiché, à la densité de l'écran. */
function fit(c: HTMLCanvasElement): [number, number, number] {
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  const w = Math.max(1, Math.round(c.clientWidth * dpr));
  const h = Math.max(1, Math.round(c.clientHeight * dpr));
  if (c.width !== w || c.height !== h) {
    c.width = w;
    c.height = h;
  }
  return [w, h, dpr];
}

/** La trace : des comptes en intensité (logarithmique), dans une couleur. */
function phosphor(img: ImageData, counts: Uint32Array, cols: number, rows: number, x0: number, rgb: [number, number, number], gain: number, max: number, tint?: Float32Array, spot = false) {
  const d = img.data;
  const norm = Math.log1p(Math.max(4, max * 0.35));
  for (let x = 0; x < cols; x++) {
    for (let y = 0; y < rows; y++) {
      const n = counts[x * rows + y];
      if (!n) continue;
      const a = Math.min(1, (0.3 + Math.log1p(n) / norm) * gain);
      const o = ((rows - 1 - y) * img.width + x0 + x) * 4;
      let [r, g, b] = rgb;
      if (tint) {
        const k = (x * rows + y) * 3;
        r = tint[k] / n;
        g = tint[k + 1] / n;
        b = tint[k + 2] / n;
        // La couleur de l'image, éclaircie pour rester lisible sur le fond noir.
        const m = Math.max(r, g, b, 1);
        const lift = 255 / m;
        r = Math.min(255, r * lift * 0.85 + 30);
        g = Math.min(255, g * lift * 0.85 + 30);
        b = Math.min(255, b * lift * 0.85 + 30);
      }
      d[o] = Math.min(255, d[o] + r * a);
      d[o + 1] = Math.min(255, d[o + 1] + g * a);
      d[o + 2] = Math.min(255, d[o + 2] + b * a);
      d[o + 3] = 255;
      if (spot) {
        // Le spot du vecteurscope : un point d'une case s'étale un peu sur ses voisines.
        const row = rows - 1 - y;
        for (const [dx, dy] of [
          [1, 0],
          [-1, 0],
          [0, 1],
          [0, -1],
        ]) {
          const xx = x0 + x + dx;
          const yy = row + dy;
          if (xx < 0 || yy < 0 || xx >= img.width || yy >= rows) continue;
          const q = (yy * img.width + xx) * 4;
          d[q] = Math.min(255, d[q] + r * a * 0.55);
          d[q + 1] = Math.min(255, d[q + 1] + g * a * 0.55);
          d[q + 2] = Math.min(255, d[q + 2] + b * a * 0.55);
          d[q + 3] = 255;
        }
      }
    }
  }
}

function drawWave(c: HTMLCanvasElement, counts: Uint32Array[], per: number, mode: WaveMode, gain: number, buf: { img?: ImageData; tmp?: HTMLCanvasElement }) {
  const [W, H, dpr] = fit(c);
  const ctx = c.getContext('2d');
  if (!ctx) return;
  const L = 36 * dpr;
  const R = 44 * dpr;
  const T = 10 * dpr;
  const B = 10 * dpr;
  const pw = W - L - R;
  const ph = H - T - B;
  // −5 % à 110 % à l'écran.
  const yOf = (v: number) => T + ((1.1 - v) / 1.15) * ph;
  ctx.fillStyle = '#030405';
  ctx.fillRect(0, 0, W, H);
  // La trace, dans une image des comptes, puis étirée sur la zone 0–100 %.
  const sections = counts.length;
  const iw = per * sections;
  if (!buf.img || buf.img.width !== iw) buf.img = new ImageData(iw, LV);
  const img = buf.img;
  img.data.fill(0);
  let max = 1;
  for (const cnt of counts) for (let i = 0; i < cnt.length; i++) if (cnt[i] > max) max = cnt[i];
  counts.forEach((cnt, s) => phosphor(img, cnt, per, LV, s * per, COLORS[mode][s], gain, max));
  if (!buf.tmp) buf.tmp = document.createElement('canvas');
  const tmp = buf.tmp;
  if (tmp.width !== iw || tmp.height !== LV) {
    tmp.width = iw;
    tmp.height = LV;
  }
  tmp.getContext('2d')?.putImageData(img, 0, 0);
  ctx.imageSmoothingEnabled = true;
  ctx.globalCompositeOperation = 'lighter';
  const gap = sections > 1 ? 6 * dpr : 0;
  const sw = (pw - gap * (sections - 1)) / sections;
  // Un halo (la trace floutée, ajoutée) puis la trace nette : l'aspect d'un tube à phosphore.
  for (const pass of [0, 1]) {
    ctx.filter = pass === 0 ? `blur(${1.6 * dpr}px)` : 'none';
    ctx.globalAlpha = pass === 0 ? 0.85 : 1;
    for (let s = 0; s < sections; s++) ctx.drawImage(tmp, s * per, 0, per, LV, L + s * (sw + gap), yOf(1), sw, yOf(0) - yOf(1));
  }
  ctx.filter = 'none';
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = 'source-over';
  // Le graticule : tous les 10 %, plus marqué tous les 25 % ; les limites légales en pointillé.
  ctx.font = `${10 * dpr}px "JetBrains Mono", ui-monospace, monospace`;
  ctx.textBaseline = 'middle';
  for (let p = 0; p <= 100; p += 10) {
    const y = Math.round(yOf(p / 100)) + 0.5;
    const major = p % 25 === 0 || p === 100;
    ctx.strokeStyle = major ? 'rgba(170, 200, 180, 0.28)' : 'rgba(170, 200, 180, 0.10)';
    ctx.lineWidth = dpr;
    ctx.beginPath();
    ctx.moveTo(L, y);
    ctx.lineTo(L + pw, y);
    ctx.stroke();
    if (major || p % 20 === 0) {
      ctx.fillStyle = 'rgba(190, 210, 200, 0.75)';
      ctx.textAlign = 'right';
      ctx.fillText(String(p), L - 6 * dpr, y);
      ctx.textAlign = 'left';
      ctx.fillStyle = 'rgba(190, 210, 200, 0.5)';
      ctx.fillText(`${Math.round(p * 7)}`, L + pw + 6 * dpr, y);
    }
  }
  ctx.setLineDash([4 * dpr, 4 * dpr]);
  ctx.strokeStyle = 'rgba(255, 176, 32, 0.55)';
  for (const v of [0, 1]) {
    const y = Math.round(yOf(v)) + 0.5;
    ctx.beginPath();
    ctx.moveTo(L, y);
    ctx.lineTo(L + pw, y);
    ctx.stroke();
  }
  ctx.setLineDash([]);
  ctx.fillStyle = 'rgba(190, 210, 200, 0.45)';
  ctx.textAlign = 'left';
  ctx.fillText('mV', L + pw + 6 * dpr, T + 2 * dpr);
  ctx.textAlign = 'right';
  ctx.fillText('%', L - 6 * dpr, T + 2 * dpr);
  // Les sections de la parade, nommées.
  if (sections > 1) {
    ctx.font = `600 ${11 * dpr}px Inter, system-ui, sans-serif`;
    ctx.textAlign = 'left';
    for (let s = 0; s < sections; s++) {
      const x = L + s * (sw + gap);
      const [r, g, b] = COLORS[mode][s];
      ctx.fillStyle = `rgba(${r}, ${g}, ${b}, 0.85)`;
      ctx.fillText(LABELS[mode][s], x + 6 * dpr, T + 10 * dpr);
      if (s > 0) {
        ctx.fillStyle = 'rgba(255,255,255,0.06)';
        ctx.fillRect(x - gap, T, gap, ph);
      }
    }
  }
}

function drawVector(c: HTMLCanvasElement, vcount: Uint32Array, tint: Float32Array | undefined, opts: ScopeOpts, buf: { img?: ImageData; tmp?: HTMLCanvasElement }) {
  const [W, H, dpr] = fit(c);
  const ctx = c.getContext('2d');
  if (!ctx) return;
  ctx.fillStyle = '#030405';
  ctx.fillRect(0, 0, W, H);
  const S = Math.min(W, H);
  const cx = W / 2;
  const cy = H / 2;
  const R = S * 0.44;
  // Pb, Pr (−0,5…0,5) à l'écran ; la loupe agrandit autour du centre.
  const at = (pb: number, pr: number): [number, number] => [cx + pb * 2 * R * opts.zoom, cy - pr * 2 * R * opts.zoom];
  // La trace.
  if (!buf.img) buf.img = new ImageData(VS, VS);
  const img = buf.img;
  img.data.fill(0);
  let max = 1;
  for (let i = 0; i < vcount.length; i++) if (vcount[i] > max) max = vcount[i];
  phosphor(img, vcount, VS, VS, 0, [120, 255, 170], opts.gain, max, tint, true);
  if (!buf.tmp) {
    buf.tmp = document.createElement('canvas');
    buf.tmp.width = VS;
    buf.tmp.height = VS;
  }
  buf.tmp.getContext('2d')?.putImageData(img, 0, 0);
  ctx.save();
  ctx.beginPath();
  ctx.arc(cx, cy, R * 1.12, 0, Math.PI * 2);
  ctx.clip();
  ctx.imageSmoothingEnabled = true;
  ctx.globalCompositeOperation = 'lighter';
  const span = 2 * R * opts.zoom;
  // Chaque teinte est un point : un halo large, un plus serré, puis le point net.
  for (const [blur, alpha] of [
    [4, 0.9],
    [1.6, 1],
    [0, 1],
  ]) {
    ctx.filter = blur ? `blur(${blur * dpr}px)` : 'none';
    ctx.globalAlpha = alpha;
    ctx.drawImage(buf.tmp, cx - span / 2, cy - span / 2, span, span);
  }
  ctx.filter = 'none';
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = 'source-over';
  ctx.restore();
  // Le graticule : le cercle gradué (tous les 2°, plus long tous les 10°), les axes.
  ctx.strokeStyle = 'rgba(170, 200, 180, 0.35)';
  ctx.lineWidth = dpr;
  ctx.beginPath();
  ctx.arc(cx, cy, R, 0, Math.PI * 2);
  ctx.stroke();
  for (let a = 0; a < 360; a += 2) {
    const r0 = a % 10 === 0 ? R * 0.955 : R * 0.978;
    const t = (a * Math.PI) / 180;
    ctx.strokeStyle = a % 10 === 0 ? 'rgba(170, 200, 180, 0.4)' : 'rgba(170, 200, 180, 0.2)';
    ctx.beginPath();
    ctx.moveTo(cx + Math.cos(t) * r0, cy - Math.sin(t) * r0);
    ctx.lineTo(cx + Math.cos(t) * R, cy - Math.sin(t) * R);
    ctx.stroke();
  }
  ctx.strokeStyle = 'rgba(170, 200, 180, 0.16)';
  ctx.beginPath();
  ctx.moveTo(cx - R, cy);
  ctx.lineTo(cx + R, cy);
  ctx.moveTo(cx, cy - R);
  ctx.lineTo(cx, cy + R);
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(cx, cy, R * 0.5, 0, Math.PI * 2);
  ctx.stroke();
  // La ligne des carnations (vers 123°, entre le rouge et le jaune).
  ctx.setLineDash([5 * dpr, 4 * dpr]);
  ctx.strokeStyle = 'rgba(230, 170, 110, 0.55)';
  const sk = (123 * Math.PI) / 180;
  ctx.beginPath();
  ctx.moveTo(cx, cy);
  ctx.lineTo(cx + Math.cos(sk) * R, cy - Math.sin(sk) * R);
  ctx.stroke();
  ctx.setLineDash([]);
  // Les cibles : un petit carré (±2,5 %) et l'équerre de tolérance (±10 % en saturation, ±10°).
  ctx.font = `600 ${10 * dpr}px Inter, system-ui, sans-serif`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  for (const g of targets(opts.scale)) {
    const [x, y] = at(g.pb, g.pr);
    const sat = Math.hypot(g.pb, g.pr);
    const ang = Math.atan2(g.pr, g.pb);
    const box = 0.025 * 2 * R * opts.zoom;
    ctx.strokeStyle = 'rgba(220, 230, 225, 0.8)';
    ctx.strokeRect(x - box / 2, y - box / 2, box, box);
    ctx.strokeStyle = 'rgba(220, 230, 225, 0.35)';
    // L'équerre de tolérance : ±10 % de saturation, ±10° de teinte.
    const d10 = (10 * Math.PI) / 180;
    const [r0, r1] = [sat * 0.9 * 2 * R * opts.zoom, sat * 1.1 * 2 * R * opts.zoom];
    ctx.beginPath();
    ctx.arc(cx, cy, r0, -ang - d10, -ang + d10);
    ctx.lineTo(cx + Math.cos(ang - d10) * r1, cy - Math.sin(ang - d10) * r1);
    ctx.arc(cx, cy, r1, -ang + d10, -ang - d10, true);
    ctx.closePath();
    ctx.stroke();
    const lx = cx + Math.cos(ang) * (sat * 2 * R * opts.zoom + 16 * dpr);
    const ly = cy - Math.sin(ang) * (sat * 2 * R * opts.zoom + 16 * dpr);
    ctx.fillStyle = 'rgba(210, 220, 215, 0.85)';
    ctx.fillText(g.name, lx, ly);
  }
  ctx.textAlign = 'left';
  ctx.fillStyle = 'rgba(190, 210, 200, 0.5)';
  ctx.font = `${10 * dpr}px "JetBrains Mono", ui-monospace, monospace`;
  ctx.fillText(`${opts.scale * 100} %${opts.zoom === 2 ? ' · ×2' : ''}`, 8 * dpr, 14 * dpr);
}

/** Calcule et dessine les scopes de `video` dans les deux canevas, à chaque image. */
export function useScopes(video: RefObject<HTMLVideoElement | null>, wave: RefObject<HTMLCanvasElement | null>, vec: RefObject<HTMLCanvasElement | null>, opts: ScopeOpts, on: boolean, overlay?: RefObject<HTMLCanvasElement | null>) {
  const { mode, scale, gain, color, zoom } = opts;
  useEffect(() => {
    if (!on) return;
    const v = video.current;
    if (!v) return;
    const grab = document.createElement('canvas');
    grab.width = SW;
    grab.height = SH;
    const g = grab.getContext('2d', { willReadFrequently: true });
    if (!g) return;
    const o: ScopeOpts = { mode, scale, gain, color, zoom };
    let stop = false;
    let handle = 0;
    let last = 0;
    const sections = mode === 'Y' ? 1 : 3;
    const per = mode === 'Y' ? SW : SW / 3;
    const counts = Array.from({ length: sections }, () => new Uint32Array(per * LV));
    const vcount = new Uint32Array(VS * VS);
    const tint = color ? new Float32Array(VS * VS * 3) : undefined;
    const wbuf: { img?: ImageData; tmp?: HTMLCanvasElement } = {};
    const vbuf: { img?: ImageData; tmp?: HTMLCanvasElement } = {};
    const lv = (u: number) => (u <= 0 ? 0 : u >= 1 ? LV - 1 : Math.round(u * (LV - 1)));
    const frame = () => {
      if (stop) return;
      const now = performance.now();
      const wc = wave.current;
      const vc = vec.current;
      if (v.readyState >= 2 && v.videoWidth && now - last > 30 && (wc || vc)) {
        last = now;
        g.drawImage(v, 0, 0, SW, SH);
        const px = g.getImageData(0, 0, SW, SH).data;
        for (const c of counts) c.fill(0);
        vcount.fill(0);
        tint?.fill(0);
        for (let y = 0; y < SH; y++) {
          for (let x = 0; x < SW; x++) {
            const i = (y * SW + x) * 4;
            const r8 = px[i];
            const g8 = px[i + 1];
            const b8 = px[i + 2];
            const r = r8 / 255;
            const gg = g8 / 255;
            const b = b8 / 255;
            const Y = 0.2126 * r + 0.7152 * gg + 0.0722 * b;
            const pb = (b - Y) / 1.8556;
            const pr = (r - Y) / 1.5748;
            const col = mode === 'Y' ? x : Math.floor(x / 3);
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
            const vx = Math.round((pb + 0.5) * (VS - 1));
            const vy = Math.round((pr + 0.5) * (VS - 1));
            if (vx >= 0 && vx < VS && vy >= 0 && vy < VS) {
              // Rangé colonne par colonne, de bas en haut (comme la forme d'onde).
              const k = vx * VS + vy;
              vcount[k]++;
              if (tint) {
                tint[k * 3] += r8;
                tint[k * 3 + 1] += g8;
                tint[k * 3 + 2] += b8;
              }
            }
          }
        }
        if (wc) drawWave(wc, counts, per, mode, gain, wbuf);
        if (vc) drawVector(vc, vcount, tint, o, vbuf);
        const oc = overlay?.current;
        if (oc && wc) {
          const [ow, oh] = fit(oc);
          const octx = oc.getContext('2d');
          if (octx) {
            octx.clearRect(0, 0, ow, oh);
            octx.drawImage(wc, 0, 0, ow, oh);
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
  }, [video, wave, vec, mode, scale, gain, color, zoom, on, overlay]);
}
