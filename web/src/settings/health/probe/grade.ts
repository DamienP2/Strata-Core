// L'image de la sonde retravaillée dans le navigateur (WebGL), par-dessus la vidéo : le
// « tone mapping » d'une source HDR (PQ, HLG, S-Log3) vers un écran SDR, la conversion de gamut
// Rec. 2020 → Rec. 709, et les fausses couleurs (l'exposition lue en bandes de couleur).
// Rien n'est dessiné tant qu'aucun outil n'est actif : la vidéo reste telle quelle.
import { useEffect, type RefObject } from 'react';

export type Transfer = 'sdr' | 'hlg' | 'pq' | 'slog3';
export type Gamut = '601' | '709' | '2020';

export interface Grade {
  /** La courbe de la source. */
  transfer: Transfer;
  gamut: Gamut;
  /** Ramener la source à un écran SDR Rec. 709. */
  toneMap: boolean;
  falseColor: boolean;
}

const VERT = `attribute vec2 p; varying vec2 uv;
void main() { uv = vec2((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5); gl_Position = vec4(p, 0.0, 1.0); }`;

const FRAG = `precision highp float;
varying vec2 uv;
uniform sampler2D tex;
uniform int transfer; // 0 SDR, 1 HLG, 2 PQ, 3 S-Log3
uniform int toneMap;
uniform int wide;     // Rec. 2020 → Rec. 709
uniform int falseColor;

vec3 pqToNits(vec3 e) {
  float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
  vec3 p = pow(max(e, 0.0), vec3(1.0 / m2));
  return 10000.0 * pow(max(p - c1, 0.0) / (c2 - c3 * p), vec3(1.0 / m1));
}
vec3 hlgToNits(vec3 e) {
  float a = 0.17883277, b = 0.28466892, c = 0.55991073;
  vec3 lo = e * e / 3.0;
  vec3 hi = (exp((e - c) / a) + b) / 12.0;
  vec3 s = mix(lo, hi, step(0.5, e));
  // OOTF (écran 1000 cd/m², gamma 1,2 sur la luminance).
  float y = dot(s, vec3(0.2627, 0.6780, 0.0593));
  return 1000.0 * s * pow(max(y, 1e-6), 0.2);
}
vec3 slog3ToLinear(vec3 e) {
  vec3 v = e * 1023.0;
  vec3 hi = pow(vec3(10.0), (v - 420.0) / 261.5) * 0.19 - 0.01;
  vec3 lo = (v - 95.0) * 0.01125 / (171.2102946929 - 95.0);
  return mix(lo, hi, step(171.2102946929, v));
}
vec3 toDisplay(vec3 lin) {
  // Une courbe douce (Reinhard étendu) : le blanc de référence à 0,75, les hautes lumières tassées.
  vec3 x = lin;
  vec3 m = x * (1.0 + x / 16.0) / (1.0 + x);
  return pow(clamp(m, 0.0, 1.0), vec3(1.0 / 2.4));
}

void main() {
  vec3 c = texture2D(tex, uv).rgb;
  if (falseColor == 1) {
    float y = dot(c, vec3(0.2126, 0.7152, 0.0722)) * 100.0;
    vec3 g = vec3(dot(c, vec3(0.2126, 0.7152, 0.0722)));
    vec3 o = g;
    if (y < 2.5) o = vec3(0.5, 0.0, 0.6);
    else if (y < 4.0) o = vec3(0.0, 0.35, 1.0);
    else if (y >= 38.0 && y < 42.0) o = vec3(0.1, 0.8, 0.2);
    else if (y >= 52.0 && y < 56.0) o = vec3(1.0, 0.55, 0.65);
    else if (y >= 97.0 && y < 99.0) o = vec3(1.0, 0.9, 0.0);
    else if (y >= 99.0) o = vec3(1.0, 0.1, 0.1);
    gl_FragColor = vec4(o, 1.0);
    return;
  }
  if (toneMap == 1) {
    vec3 lin;
    if (transfer == 2) lin = pqToNits(c) / 203.0;
    else if (transfer == 1) lin = hlgToNits(c) / 203.0;
    else if (transfer == 3) lin = slog3ToLinear(c) * 2.0;
    else lin = pow(c, vec3(2.4));
    if (wide == 1) {
      lin = mat3(1.6605, -0.1246, -0.0182, -0.5876, 1.1329, -0.1006, -0.0728, -0.0083, 1.1187) * lin;
    }
    c = transfer == 0 && wide == 0 ? c : toDisplay(max(lin, 0.0));
  }
  gl_FragColor = vec4(c, 1.0);
}`;

/** Dessine `video` dans `canvas` avec le réglage `g` tant qu'un outil est actif. */
export function useGrade(video: RefObject<HTMLVideoElement | null>, canvas: RefObject<HTMLCanvasElement | null>, g: Grade, on: boolean) {
  const active = on && (g.falseColor || (g.toneMap && (g.transfer !== 'sdr' || g.gamut === '2020')));
  useEffect(() => {
    const v = video.current;
    const cv = canvas.current;
    if (!active || !v || !cv) return;
    const gl = cv.getContext('webgl', { premultipliedAlpha: false, preserveDrawingBuffer: false });
    if (!gl) return;
    const sh = (kind: number, src: string) => {
      const s = gl.createShader(kind)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      return s;
    };
    const prog = gl.createProgram()!;
    gl.attachShader(prog, sh(gl.VERTEX_SHADER, VERT));
    gl.attachShader(prog, sh(gl.FRAGMENT_SHADER, FRAG));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return;
    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'p');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const u = (n: string) => gl.getUniformLocation(prog, n);
    gl.uniform1i(u('transfer'), { sdr: 0, hlg: 1, pq: 2, slog3: 3 }[g.transfer]);
    gl.uniform1i(u('toneMap'), g.toneMap ? 1 : 0);
    gl.uniform1i(u('wide'), g.gamut === '2020' ? 1 : 0);
    gl.uniform1i(u('falseColor'), g.falseColor ? 1 : 0);
    let id = 0;
    const draw = () => {
      id = requestAnimationFrame(draw);
      if (v.readyState < 2 || !v.videoWidth) return;
      if (cv.width !== v.videoWidth || cv.height !== v.videoHeight) {
        cv.width = v.videoWidth;
        cv.height = v.videoHeight;
        gl.viewport(0, 0, cv.width, cv.height);
      }
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, v);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    };
    draw();
    return () => {
      cancelAnimationFrame(id);
      gl.deleteTexture(tex);
      gl.deleteBuffer(buf);
      gl.deleteProgram(prog);
    };
  }, [active, video, canvas, g.transfer, g.gamut, g.toneMap, g.falseColor]);
  return active;
}
