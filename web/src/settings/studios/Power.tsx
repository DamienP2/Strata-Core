// « Allumage et fin » : ce que fait chaque appareil du studio quand on l'allume et quand on l'éteint, et
// l'extinction automatique.
import { Clapperboard, HardDrive, Lightbulb, Mic, Monitor, MonitorPlay, Power as PowerIcon, SlidersHorizontal, Video } from 'lucide-react';
import { Dropdown, Switch, t, tn } from '@strata/ui';
import { CHOICES } from './data';
import type { Live, Moment, StudioDoc } from './model';

type Edit = (fn: (s: StudioDoc) => void) => void;
type Row = { k: keyof Moment; label: string; icon: typeof Mic; on: string[]; off: string[] };
const MINUTES = [5, 10, 15, 30, 45, 60, 120, 240];

export function PowerTab({ s, edit, live }: { s: StudioDoc; edit: Edit; live: Live | null }) {
  const now = live?.studios[s.id];
  const scenes = s.lights.scenes.map((x) => x.id);
  const rows: Row[] = [
    ...(s.lights.kind ? [{ k: 'lights', label: t('Lights'), icon: Lightbulb, on: ['show', ...scenes], off: ['off', ...scenes] } as Row] : []),
    { k: 'cameras', label: t('Cameras'), icon: Video, on: ['on'], off: ['standby', 'home'] },
    ...(s.mixer.kind ? [{ k: 'mixer', label: t('Mixer'), icon: SlidersHorizontal, on: [], off: [] } as Row] : []),
    { k: 'mics', label: t('Microphones'), icon: Mic, on: ['open'], off: ['cut'] },
    { k: 'recorders', label: 'Recorders', icon: HardDrive, on: ['check'], off: ['copy', 'stop'] },
    ...(s.players.length ? [{ k: 'players', label: 'Players', icon: Clapperboard, on: ['cue'], off: ['stop'] } as Row] : []),
    // Les écrans du plateau qui se commandent par le réseau.
    ...(s.set.screens.some((x) => x.net?.on) ? [{ k: 'walls', label: t('Set screens'), icon: MonitorPlay, on: ['on'], off: ['off'] } as Row] : []),
    { k: 'screen', label: t('Return screen'), icon: Monitor, on: ['on'], off: ['off'] },
  ];
  const name = (k: string, v: string) => s.lights.scenes.find((x) => x.id === v)?.name ?? (CHOICES[`${k}.${v}`] ?? CHOICES[v])?.() ?? v;
  const cell = (r: Row, at: 'on' | 'off') => {
    const v = s.power[at][r.k];
    const set = (x: string) => edit((d) => void (d.power[at][r.k] = x));
    if (r.k === 'mixer' && s.mixer.kind === 'vmix') return <input aria-label={r.label} placeholder={t('Preset file of vMix')} title={t('The full path on the vMix computer')} value={v} maxLength={300} onChange={(e) => set(e.target.value)} />;
    const macros = (now?.mixer?.macros ?? []).map((m) => ({ value: String(m.n), label: m.name || `Macro ${m.n + 1}` }));
    if (v && r.k === 'mixer' && !macros.some((m) => m.value === v)) macros.push({ value: v, label: `Macro ${Number(v) + 1}` });
    const options = r.k === 'mixer' ? macros : r[at].map((x) => ({ value: x, label: name(r.k, x) }));
    return <Dropdown value={v} options={[{ value: '', label: t('Nothing') }, ...options]} onChange={set} />;
  };
  return (
    <div className="sd-power">
      <div className="sd-power-h">
        <span />
        <b>
          <PowerIcon size={15} />
          {t('When it is turned on')}
        </b>
        <b>
          <PowerIcon size={15} />
          {t('At the end')}
        </b>
      </div>
      {rows.map((r) => (
        <div key={r.k}>
          <span>
            <r.icon size={17} />
            <b>{r.label}</b>
          </span>
          {cell(r, 'on')}
          {cell(r, 'off')}
        </div>
      ))}
      <div className="sd-auto">
        <Switch checked={s.power.auto} title={t('Turn off by itself')} onChange={(on) => edit((d) => void (d.power.auto = on))} />
        <span>
          <b>{t('Turn off by itself')}</b>
          <small>{t('When no show is being prepared or recorded')}</small>
        </span>
        <Dropdown value={String(s.power.minutes)} disabled={!s.power.auto} options={[...new Set([...MINUTES, s.power.minutes])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: tn(n, 'After {n} minute', 'After {n} minutes') }))} onChange={(v) => edit((d) => void (d.power.minutes = Number(v)))} />
      </div>
    </div>
  );
}
