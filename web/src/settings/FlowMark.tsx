// Le logo d'un type de flux (2110, SDI, NDI, IP, mire, AES67, MXL) : trois traits inclinés de plus en
// plus larges, puis une plaque inclinée où le nom est en réserve. De la couleur du texte.
import { useId } from 'react';
import { KIND_LABEL } from './routing/model';

/** La largeur de la plaque, d'après le nom écrit dedans (Inter 800 italique, 11,5 px). */
const PLATE: Record<string, number> = { '2110': 47, sdi: 38, ndi: 38, ip: 28, mire: 53, audio: 55, mxl: 42 };
const BARS = [1.4, 3, 5.4];
const H = 16;
const LEAN = 3.4;

/** Un trait incliné, de `x` à `x + w`. */
const slab = (x: number, w: number) => `M${x + LEAN} 0H${x + w + LEAN}L${x + w} ${H}H${x}Z`;

export function FlowMark({ kind, height = H }: { kind: string; height?: number }) {
  const id = `fm${useId().replace(/\W/g, '')}`;
  const name = KIND_LABEL[kind] ?? kind;
  const w = PLATE[kind] ?? 14 + name.length * 8.5;
  let x = 0;
  const bars = BARS.map((b) => {
    const d = slab(x, b);
    x += b + 2;
    return d;
  }).join('');
  const all = x + w + LEAN;
  return (
    <svg className="core-fmark" width={(all * height) / H} height={height} viewBox={`0 0 ${all} ${H}`} fill="currentColor" role="img" aria-label={name}>
      <mask id={id} maskUnits="userSpaceOnUse" x="0" y="0" width={all} height={H}>
        <rect width={all} height={H} fill="white" />
        <text transform={`translate(${x + (w + LEAN) / 2} 12.1) skewX(-12) scale(1.12 1)`} textAnchor="middle" fill="black">
          {name.toUpperCase()}
        </text>
      </mask>
      <path d={bars} />
      <path d={slab(x, w)} mask={`url(#${id})`} />
    </svg>
  );
}
