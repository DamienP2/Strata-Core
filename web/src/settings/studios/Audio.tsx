// L'onglet Audio d'un studio : ses entrées son (la source, les voies dont il se sert) et le micro de chaque place,
// avec leur niveau.
import { useEffect, useState } from 'react';
import { Dropdown, t } from '@strata/ui';
import { api } from '../../api';
import type { Graph } from '../routing/model';
import { Link } from './Link';
import { linesOf, ranges, setMic, voices, type LineDoc, type StudioDoc } from './model';
import { soundOptions } from './sources';

type Levels = Record<string, number[]>;
const FLOOR = -60;

/** Le niveau de chaque voie (dBFS), quatre fois par seconde tant que l'onglet est là. */
function useLevels(studio: string, on: boolean): Levels {
  const [l, set] = useState<Levels>({});
  useEffect(() => {
    if (!on) return;
    let timer: ReturnType<typeof setTimeout>;
    let live = true;
    const read = async () => {
      const r = document.hidden ? null : await api<{ inputs: Levels }>('GET', `/api/studios/levels?studio=${encodeURIComponent(studio)}`).catch(() => ({ inputs: {} }));
      if (!live) return;
      if (r) set(r.inputs);
      timer = setTimeout(read, 250);
    };
    void read();
    return () => ((live = false), clearTimeout(timer));
  }, [studio, on]);
  return l;
}

function Vu({ l, first = 0, last = 0 }: { l?: number[]; first?: number; last?: number }) {
  const db = Math.max(FLOOR, ...(first ? (l ?? []).slice(first - 1, last) : (l ?? [])));
  return (
    <span className="au-vu" role="meter" aria-label={t('Level')} aria-valuemin={FLOOR} aria-valuemax={0} aria-valuenow={Math.round(db)}>
      <i style={{ clipPath: `inset(0 ${(-db / -FLOOR) * 100}% 0 0)` }} />
    </span>
  );
}

const said = ([a, b]: [number, number]) => (a === b ? t('Channel {n}', { n: a }) : b === a + 1 ? t('{a} and {b}', { a, b }) : t('{a} to {b}', { a, b }));

export function AudioTab({ s, edit, g, saved }: { s: StudioDoc; edit: (fn: (s: StudioDoc) => void) => void; g: Graph; saved: boolean }) {
  const levels = useLevels(s.id, saved);
  const rows = linesOf(s, 'audio');
  const set = (id: string, fn: (l: LineDoc) => void) => edit((x) => x.lines?.filter((l) => l.id === id).forEach(fn));
  const every = { value: '0', label: t('voices|All') };
  // Un micro : une entrée son, ou le son d'une caméra.
  const from = [{ value: '', label: t('None') }, ...rows.map((l) => ({ value: l.id, label: l.name })), ...s.cameras.map((c) => ({ value: c.id, label: c.name, sub: t('Sound of the camera') }))];
  return (
    <>
      <section>
        <h3 className="sd-h">{t('Audio inputs')}</h3>
        {!rows.length && <p className="st-muted">{t('No audio input. Their number is in Settings.')}</p>}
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
        <h3 className="sd-h">{t('Microphones of the places')}</h3>
        <div className="au-mics">
          {s.set.table.places.map((_, i) => {
            const m = s.mics[i] ?? { input: '', channel: 0 };
            const line = rows.find((l) => l.id === m.input);
            const list = voices(line ?? { first: 0, last: 0 }, levels[m.input]?.length ?? 0).map((n) => ({ value: String(n), label: t('Channel {n}', { n }) }));
            return (
              <article key={i} className="sd-box au-mic">
                <b>{t('Place {n}', { n: i + 1 })}</b>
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
    </>
  );
}
