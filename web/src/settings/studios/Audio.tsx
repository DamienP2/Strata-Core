// L'onglet Audio d'un studio : ses canaux (la source, les voies dont il se sert), le micro de chaque place et
// l'oreillette du plateau, avec leur niveau.
import { useEffect, useRef, useState } from 'react';
import { Mic } from 'lucide-react';
import { Button, Dropdown, t, toast } from '@strata/ui';
import { api } from '../../api';
import { Link } from './Link';
import { linesOf, ranges, setMic, voices, type LineDoc } from './model';
import { Test, Top, type Tab } from './parts';
import { SendTo } from './Sends';
import { soundOptions } from './sources';

type Levels = Record<string, number[]>;
/** Ses entrées, et ce qu'il envoie (l'oreillette, les N-1). */
interface Heard {
  inputs: Levels;
  outputs: Levels;
}
const NONE: Heard = { inputs: {}, outputs: {} };
const FLOOR = -60;

/** Le niveau de chaque voie (dBFS), quatre fois par seconde tant que l'onglet est là. */
export function useLevels(studio: string, on: boolean): Heard {
  const [l, set] = useState<Heard>(NONE);
  useEffect(() => {
    if (!on) return;
    let timer: ReturnType<typeof setTimeout>;
    let live = true;
    const read = async () => {
      const r = document.hidden ? null : await api<Partial<Heard>>('GET', `/api/studios/levels?studio=${encodeURIComponent(studio)}`).catch((): Partial<Heard> => ({}));
      if (!live) return;
      if (r) set({ ...NONE, ...r });
      timer = setTimeout(read, 250);
    };
    void read();
    return () => ((live = false), clearTimeout(timer));
  }, [studio, on]);
  return l;
}

export function Vu({ l, first = 0, last = 0 }: { l?: number[]; first?: number; last?: number }) {
  const db = Math.max(FLOOR, ...(first ? (l ?? []).slice(first - 1, last) : (l ?? [])));
  return (
    <span className="au-vu" role="meter" aria-label={t('Level')} aria-valuemin={FLOOR} aria-valuemax={0} aria-valuenow={Math.round(db)}>
      <i style={{ clipPath: `inset(0 ${(-db / -FLOOR) * 100}% 0 0)` }} />
    </span>
  );
}

const said = ([a, b]: [number, number]) => (a === b ? t('Channel {n}', { n: a }) : b === a + 1 ? t('{a} and {b}', { a, b }) : t('{a} to {b}', { a, b }));

/** Trouver le micro d'une place : on y parle, la voix la plus forte et la plus nette est la sienne. */
function useFind(levels: Levels, inputs: string[]) {
  const [seat, setSeat] = useState<number | null>(null);
  const done = useRef<((m: { input: string; channel: number } | null) => void) | null>(null);
  const sum = useRef(new Map<string, number>());
  const start = (n: number, then: (m: { input: string; channel: number } | null) => void) => {
    sum.current = new Map();
    done.current = then;
    setSeat(n);
  };
  useEffect(() => {
    if (seat === null) return;
    const id = setTimeout(() => {
      const l = [...sum.current].sort((a, b) => b[1] - a[1]);
      const [first, second] = l;
      // Deux micros aussi forts : on ne devine pas.
      const clear = first && first[1] > 40 && (!second || first[1] > second[1] * 1.3);
      const [input, channel] = clear ? first[0].split('\n') : [];
      done.current?.(clear ? { input, channel: Number(channel) } : null);
      setSeat(null);
    }, 4000);
    return () => clearTimeout(id);
  }, [seat]);
  useEffect(() => {
    if (seat === null) return;
    for (const i of inputs)
      levels[i]?.forEach((db, c) => {
        const k = `${i}\n${c + 1}`;
        sum.current.set(k, (sum.current.get(k) ?? 0) + Math.max(0, db + 50));
      });
  }, [levels]); // eslint-disable-line react-hooks/exhaustive-deps
  return { seat, start };
}

export function AudioTab(tab: Tab) {
  const { s, edit, g, saved } = tab;
  const heard = useLevels(s.id, saved);
  const levels = heard.inputs;
  const rows = linesOf(s, 'audio');
  const set = (id: string, fn: (l: LineDoc) => void) => edit((x) => x.lines?.filter((l) => l.id === id).forEach(fn));
  const every = { value: '0', label: t('voices|All') };
  const find = useFind(levels, rows.map((l) => l.id));
  const look = (i: number) =>
    find.start(i, (m) => {
      if (!m) return toast(t('No microphone stood out: speak louder, alone'), 'error');
      edit((x) => setMic(x, i, m));
    });
  // Un micro : une entrée son, ou le son d'une caméra.
  const from = [{ value: '', label: t('None') }, ...rows.map((l) => ({ value: l.id, label: l.name })), ...s.cameras.map((c) => ({ value: c.id, label: c.name, sub: t('Sound of the camera') }))];
  return (
    <>
      <section>
        <Top title={t('Audio channels')} k="audio" tab={tab} />
        {rows.map((l, i) => {
          const now = l.first ? `${l.first}-${l.last}` : '0';
          const list = ranges(levels[l.id]?.length ?? 0).map((r) => ({ value: r.join('-'), label: said(r) }));
          if (l.first && !list.some((o) => o.value === now)) list.unshift({ value: now, label: said([l.first, l.last]) });
          return (
            <div key={l.id} className="au-row">
              <em className="sd-n">{i + 1}</em>
              <label>
                <span>{t('Name')}</span>
                <input value={l.name} maxLength={60} onChange={(e) => set(l.id, (x) => void (x.name = e.target.value))} />
              </label>
              <label>
                <span>{t('Source')}</span>
                <Dropdown value={l.source} placeholder={t('Choose a source')} options={soundOptions(g, l.source)} onChange={(v) => set(l.id, (x) => void (x.source = v))} />
              </label>
              <label>
                <span>{t('voices|Channels')}</span>
                <Dropdown
                  value={now}
                  options={[every, ...list]}
                  onChange={(v) => {
                    const [a, b = 0] = v.split('-').map(Number);
                    set(l.id, (x) => void ([x.first, x.last] = [a, b]));
                    // Un micro qui n'est plus dans ces voies prend la première.
                    edit((x) => x.mics.filter((m) => m.input === l.id && a && (m.channel < a || m.channel > b)).forEach((m) => void (m.channel = a)));
                  }}
                />
              </label>
              <Vu l={levels[l.id]} first={l.first} last={l.last} />
              <Link g={g} source={l.source} />
            </div>
          );
        })}
      </section>
      <section>
        <Top title={t('Microphones of the places')} />
        <div className="au-mics">
          {s.set.table.places.map((_, i) => {
            const m = s.mics[i] ?? { input: '', channel: 0 };
            const line = rows.find((l) => l.id === m.input);
            const list = voices(line ?? { first: 0, last: 0 }, levels[m.input]?.length ?? 0).map((n) => ({ value: String(n), label: t('Channel {n}', { n }) }));
            return (
              <article key={i} className="sd-box au-mic">
                <header>
                  <b>{t('Place {n}', { n: i + 1 })}</b>
                  <Button size="sm" icon={<Mic size={13} />} disabled={!saved || !rows.length || find.seat !== null} title={t('Speak at this place: its microphone is the one that hears you')} onClick={() => look(i)}>
                    {find.seat === i ? t('Speak…') : t('Find')}
                  </Button>
                </header>
                <label>
                  <span>{t('Input')}</span>
                  <Dropdown value={m.input} options={from} onChange={(v) => edit((x) => setMic(x, i, { input: v, channel: x.lines?.find((l) => l.id === v)?.first ?? 0 }))} />
                </label>
                <label>
                  <span>{t('voices|Channel')}</span>
                  <Dropdown value={String(m.channel)} disabled={!m.input} options={line?.first ? list : [every, ...list]} onChange={(v) => edit((x) => setMic(x, i, { input: m.input, channel: Number(v) }))} />
                </label>
                <Vu l={m.input ? levels[m.input] : []} first={m.channel} last={m.channel} />
              </article>
            );
          })}
        </div>
      </section>
      <section>
        <Top title={t('Earpiece of the set')} />
        <div className="au-ear">
          <SendTo tab={tab} ch="oreillette" label={t('Sent to')} />
          <Vu l={heard.outputs.oreillette} />
          <Test tab={tab} what="beep" label={t('Send a beep')} solo />
        </div>
      </section>
    </>
  );
}
