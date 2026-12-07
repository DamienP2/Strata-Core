// Une petite courbe des 10 dernières minutes, sans axes : une ou deux séries, une seule échelle.

export interface Series {
  /** Une couleur de série (jamais une couleur d'état). */
  color: string;
  values: number[];
}

const W = 200;
const H = 34;

/** `max` : le haut de l'échelle (sinon la plus grande valeur, avec une marge). */
export function Spark({ series, max }: { series: Series[]; max?: number }) {
  const n = Math.max(...series.map((s) => s.values.length), 0);
  const top = max ?? Math.max(1, ...series.flatMap((s) => s.values)) * 1.15;
  const x = (i: number) => (n <= 1 ? W : (i / (n - 1)) * W);
  const y = (v: number) => 1 + (1 - Math.min(v, top) / top) * (H - 2);
  return (
    <svg className="core-spark" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
      {n > 1 &&
        series.map((s, k) => (
          <path key={k} d={s.values.map((v, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`).join('')} fill="none" stroke={s.color} strokeWidth={1.6} vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
        ))}
    </svg>
  );
}
