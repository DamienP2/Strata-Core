// La fluidité d'une sortie ou d'une entrée (`fluidity` de son état, `GET /api/hardware/fluidity`) :
// ce qui se répète, se saute ou se perd, compté par le Core là où cela arrive.

export interface Fluidity {
  read?: {
    repeated: number;
    skipped: number;
    late: number;
    tooOld: number;
    holes: number;
    ahead: number;
    resyncs: number;
    empty: number;
    latency: number;
    lag?: number | null;
    ring: number;
  } | null;
  wake?: { maxUs: number; p99Us: number; over: number; realtime: boolean } | null;
  device?: {
    queue?: number | null;
    queueMin?: number | null;
    late: number;
    dropped: number;
    repeats: number;
    refused: number;
    missedTicks: number;
    /** La profondeur de la file ; les images rattrapées après un réveil en retard du fil. */
    depth?: number | null;
    catchUps?: number;
    catchUpOk?: boolean | null;
    referenceLocked?: boolean | null;
    driftPpm?: number | null;
  } | null;
  input?: { lost: number; dropped: number; holes: number; repeated: number; queue?: number | null; driftPpm?: number | null } | null;
  slips: number;
  recent: number;
  history: number[];
}

type T = (key: string, vars?: Record<string, string | number>) => string;

const num = (v: number, d = 1) => (Math.round(v * 10 ** d) / 10 ** d).toString().replace('.', ',');

/** La ligne courte : glissements, latence, file, réveil le plus tardif, dérive, REF. */
export function fluidityParts(p: Fluidity, t: T): string[] {
  const out = [t('{n} slips', { n: p.slips })];
  if (p.recent) out.push(t('{n} in 10 min', { n: p.recent }));
  if (p.read?.lag != null) out.push(t('latency {n}', { n: p.read.lag }));
  if (p.device?.queue != null) out.push(t('queue {n}', { n: p.device.queue }));
  else if (p.input?.queue != null) out.push(t('queue {n}', { n: p.input.queue }));
  if (p.wake) out.push(`${t('wake')} ${num(p.wake.maxUs / 1000)} ms`);
  const drift = p.device?.driftPpm ?? p.input?.driftPpm;
  if (drift != null) out.push(`${num(drift)} ppm`);
  if (p.device?.referenceLocked === false) out.push(t('REF lost'));
  return out;
}

/** Le détail par cause (l'infobulle) : seulement ce qui n'est pas nul. */
export function fluidityDetail(p: Fluidity, t: T): string {
  const rows: [string, number | undefined][] = [
    [t('source late'), p.read?.late],
    [t('writer holes'), p.read?.holes],
    [t('overwritten'), p.read?.tooOld],
    [t('clock drift'), p.read?.ahead],
    [t('skipped'), p.read?.skipped],
    [t('resyncs'), p.read?.resyncs],
    [t('card: late'), p.device?.late],
    [t('card: dropped'), p.device?.dropped],
    [t('card: repeated'), p.device?.repeats],
    [t('card: refused'), p.device?.refused],
    [t('missed ticks'), p.device?.missedTicks],
    [t('caught up'), p.device?.catchUps],
    [t('lost'), p.input?.lost],
    [t('dropped (source fast)'), p.input?.dropped],
    [t('holes (source slow)'), p.input?.holes],
    [t('repeated'), p.input?.repeated],
    [t('late wake-ups'), p.wake?.over],
  ];
  return rows
    .filter(([, n]) => n)
    .map(([k, n]) => `${k} : ${n}`)
    .join(' · ');
}

/** Ça glisse en ce moment, la sortie dérive, ou la REF est perdue. */
export function fluidityWarn(p: Fluidity): boolean {
  const drift = p.device?.driftPpm;
  return p.recent > 5 || (drift != null && Math.abs(drift) > 5) || p.device?.referenceLocked === false;
}
