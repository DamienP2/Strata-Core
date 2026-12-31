// L'onglet Lumières d'un studio : un node DMX piloté directement (son plan d'adressage, ses ambiances), ou les
// ambiances déjà faites dans grandMA3 onPC ou CueCore. Ce qu'on règle peut s'essayer sur le plateau avant
// d'enregistrer (`POST /api/studios/lights`).
import { useEffect, useRef, useState } from 'react';
import { Lightbulb, Palette, Play, Plus, Thermometer, Trash2, X, Zap } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, Segmented, Switch, t, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { canColor, canWhite, COLOR, CUSTOM, last, lookOf, misplaced, MODELS, modelOf, noLights, pieces, range, room, shade, tint, universes } from './fixtures';
import { Seen } from './parts';
import { decorUrl, extras, looksAt, Metres } from './Set';
import { kindOf, lampSpot, modelOf as setOf, moodOf, placedLamps } from './plateau/set';
import { Stage3D } from './plateau/Stage3D';
import { newId, type Fixture, type Lights, type Live, type Look, type Scene, type StudioDoc } from './model';

type Set = (fn: (l: Lights) => void) => void;
type Say = (what: 'scene' | 'look' | 'locate' | 'stop', id?: string) => Promise<boolean>;
interface Props {
  s: StudioDoc;
  edit: (fn: (s: StudioDoc) => void) => void;
  live: Live | null;
}

export function LightsTab({ s, edit, live }: Props) {
  const l = s.lights;
  const set: Set = (fn) => edit((x) => fn(x.lights));
  const say: Say = async (what, id = '') => {
    try {
      await api('POST', '/api/studios/lights', { studio: s.id, lights: l, do: what, id });
      return true;
    } catch (e) {
      if (what !== 'stop') toast(friendly(e), 'error');
      return false;
    }
  };
  const pick = (kind: Lights['kind']) =>
    set((x) => {
      if (kind === x.kind) return;
      // Une cue et un réglage de projecteurs n'ont rien en commun : les ambiances repartent, pas leurs noms.
      const scenes = x.scenes.map((y, i) => ({ ...y, sequence: 1, cue: String(i + 1), fade: y.fade || 2000 }));
      Object.assign(x, noLights(), { kind, address: x.address, fixtures: x.fixtures, scenes, off: kind === 'cuecore' ? 'all' : '' });
    });
  return (
    <div className="lx">
      <div className="lx-h">
        <Segmented
          value={l.kind}
          onChange={pick}
          options={[
            { value: 'node', label: 'Node' },
            { value: 'ma3', label: 'grandMA3 onPC' },
            { value: 'cuecore', label: 'CueCore' },
            { value: '', label: t('lights|None') },
          ]}
        />
        {l.kind && l.kind !== 'ma3' && l.address && <Seen plug={live?.studios[s.id]?.lights} />}
      </div>
      {l.kind === 'node' && <Node s={s} l={l} set={set} say={say} />}
      {(l.kind === 'ma3' || l.kind === 'cuecore') && <Console l={l} set={set} say={say} />}
    </div>
  );
}

/** Un nombre qu'on tape : le champ peut rester vide un instant. */
function Num({ value, onChange, label, max, bad, placeholder }: { value: number; onChange: (n: number) => void; label: string; max: number; bad?: boolean; placeholder?: string }) {
  const [text, setText] = useState<string | null>(null);
  return (
    <input
      className="st-mono"
      aria-label={label}
      aria-invalid={bad || undefined}
      inputMode="numeric"
      maxLength={5}
      placeholder={placeholder}
      value={text ?? (value || '')}
      onChange={(e) => {
        const v = e.target.value.replace(/\D/g, '');
        setText(v);
        if (placeholder || Number(v) > 0) onChange(Math.min(max, Number(v)));
      }}
      onBlur={() => setText(null)}
    />
  );
}

const Address = ({ l, set }: { l: Lights; set: Set }) => (
  <Field label={l.multicast ? t('Address of the node (network card)') : t('Address')}>
    <input className="st-mono" placeholder="10.0.0.40" value={l.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
  </Field>
);

const sure = (name: string) => confirmDialog({ title: t('Remove {name}?', { name }), confirm: t('Remove'), danger: true });

// ---------- Un node ----------

type NodeTab = 'fixtures' | 'scenes' | 'plan';
function Node({ s, l, set, say }: { s: StudioDoc; l: Lights; set: Set; say: Say }) {
  const [tab, setTab] = useState<NodeTab>('fixtures');
  const two = <Two tab={tab} setTab={setTab} />;
  return (
    <>
      <div className="lx-four">
        <Field label={t('Protocol')}>
          <Dropdown
            value={l.protocol || 'sacn'}
            options={[
              { value: 'sacn', label: 'sACN' },
              { value: 'artnet', label: 'Art-Net' },
            ]}
            onChange={(v) => set((x) => ((x.protocol = v as Lights['protocol']), v === 'artnet' && (x.multicast = false)))}
          />
        </Field>
        {l.protocol !== 'artnet' && (
          <Field label={t('Sending')}>
            <Dropdown
              value={l.multicast ? 'multi' : 'uni'}
              options={[
                { value: 'uni', label: t('To the node') },
                { value: 'multi', label: 'Multicast' },
              ]}
              onChange={(v) => set((x) => void (x.multicast = v === 'multi'))}
            />
          </Field>
        )}
        <Address l={l} set={set} />
        {l.protocol !== 'artnet' && (
          <Field label={t('Priority')}>
            <Num label={t('Priority')} max={200} value={l.priority} onChange={(n) => set((x) => void (x.priority = n))} />
          </Field>
        )}
      </div>
      {tab === 'fixtures' && <Fixtures l={l} set={set} say={say} tab={two} />}
      {tab === 'scenes' && <Scenes l={l} set={set} say={say} tab={two} />}
      {tab === 'plan' && <Plan s={s} l={l} set={set} say={say} tab={two} />}
    </>
  );
}

const Two = ({ tab, setTab }: { tab: NodeTab; setTab: (v: NodeTab) => void }) => (
  <Segmented
    value={tab}
    onChange={setTab}
    options={[
      { value: 'fixtures', label: t('Fixtures') },
      { value: 'scenes', label: t('Ambiances') },
      { value: 'plan', label: t('Plan') },
    ]}
  />
);

const COLS = 32;
const WORDS: Record<string, () => string> = {
  dim: () => t('Intensity'),
  cct: () => t('Temperature'),
  gm: () => t('Green-magenta'),
  x: () => t('White to colour'),
  r: () => t('Red'),
  g: () => t('Green'),
  b: () => t('Blue'),
  w: () => t('White'),
  '0': () => t('Unused'),
};

/** Ajoute un projecteur, comme `from`, à la première place libre à partir de cet univers. */
function addFixture(l: Lights, set: Set, uni: number, from?: Fixture): { id: string; universe: number } {
  const base = from ?? { model: MODELS[''][1].name, channels: MODELS[''][1].channels, white: MODELS[''][1].white! };
  let n = l.fixtures.length + 1;
  while (l.fixtures.some((f) => f.name === t('Fixture {n}', { n }))) n++;
  let universe = uni;
  let address = room(l.fixtures, universe, base.channels.length);
  while (!address) address = room(l.fixtures, ++universe, base.channels.length);
  const id = newId('f');
  set((x) => void x.fixtures.push({ id, name: t('Fixture {n}', { n }), model: base.model, channels: [...base.channels], white: [...base.white], universe, address, shape: '', x: 0, y: 0, z: 0, aim: '' }));
  return { id, universe };
}

function Fixtures({ l, set, say, tab }: { l: Lights; set: Set; say: Say; tab: React.ReactNode }) {
  const [sel, setSel] = useState(l.fixtures[0]?.id ?? '');
  const [uni, setUni] = useState(l.fixtures[0]?.universe ?? 1);
  const all = universes(l.fixtures, uni);
  const here = l.fixtures.filter((f) => f.universe === uni);
  const change = (id: string, fn: (f: Fixture) => void) => set((x) => x.fixtures.filter((f) => f.id === id).forEach(fn));
  // La teinte d'un projecteur : celle de la première ambiance où il est allumé.
  const color = (f: Fixture) => shade(f, l.scenes.flatMap((x) => x.looks).find((x) => x.fixture === f.id && x.level > 0) ?? lookOf([], f));
  const add = () => {
    const f = addFixture(l, set, uni, l.fixtures.find((x) => x.id === sel) ?? l.fixtures[l.fixtures.length - 1]);
    setSel(f.id);
    setUni(f.universe);
  };
  const remove = async (f: Fixture) => {
    if (await sure(f.name)) set((x) => ((x.fixtures = x.fixtures.filter((y) => y.id !== f.id)), x.scenes.forEach((s) => (s.looks = s.looks.filter((y) => y.fixture !== f.id)))));
  };
  const rows = Math.max(4, ...here.flatMap((f) => pieces(f, COLS).map((p) => p.row + 1)));
  return (
    <>
      <div className="lx-bar">
        {tab}
        <span className="st-spacer" />
        <div className="lx-uni" role="group" aria-label={t('Universe')}>
          {all.map((n) => (
            <button key={n} type="button" className={n === uni ? 'on' : ''} aria-pressed={n === uni} onClick={() => setUni(n)}>
              {t('Universe {n}', { n })}
            </button>
          ))}
          <IconButton tip={t('Another universe')} ghost icon={<Plus size={14} />} onClick={() => setUni(all[all.length - 1] + 1)} />
        </div>
      </div>
      <div className="lx-map">
        <div className="lx-nums">{Array.from({ length: rows }, (_, i) => <span key={i}>{i * COLS + 1}</span>)}</div>
        <div className="lx-grid" style={{ height: rows * 32 }}>
          {here.flatMap((f) =>
            pieces(f, COLS).map((p, i) => (
              <button
                key={`${f.id}${i}`}
                type="button"
                title={`${f.name} · ${f.address}–${last(f)}`}
                className={`${f.id === sel ? 'on' : ''}${misplaced(f, l.fixtures) ? ' bad' : ''}`}
                style={{ left: `${(p.col / COLS) * 100}%`, width: `${(p.n / COLS) * 100}%`, top: p.row * 32 }}
                onClick={() => setSel(f.id)}
              >
                <i style={{ background: color(f) }} />
                {p.n > 2 && i === 0 && <span>{f.name}</span>}
              </button>
            )),
          )}
        </div>
      </div>
      <div className="lx-list">
        <div className="lx-row head">
          <span>{t('Fixture')}</span>
          <span>{t('Model')}</span>
          <span>{t('Universe')}</span>
          <span>{t('Address')}</span>
          <span>{t('Channels')}</span>
          <Button size="sm" icon={<Plus size={13} />} onClick={add}>
            {t('Fixture')}
          </Button>
        </div>
        {l.fixtures.map((f) => {
          const bad = misplaced(f, l.fixtures);
          return (
            <div key={f.id} className={f.id === sel ? 'on' : ''} onFocus={() => (setSel(f.id), f.universe !== uni && setUni(f.universe))}>
              <div className="lx-row">
                <span className="lx-name">
                  <i style={{ background: color(f) }} />
                  <input aria-label={t('Name')} value={f.name} maxLength={60} onChange={(e) => change(f.id, (x) => void (x.name = e.target.value))} />
                </span>
                <Dropdown value={modelOf(f.model) ? f.model : CUSTOM} options={modelOptions()} onChange={(v) => change(f.id, (x) => takeModel(x, v))} />
                <Num label={t('Universe')} max={63999} value={f.universe} onChange={(n) => (change(f.id, (x) => void (x.universe = n)), setUni(n))} />
                <Num label={t('Address')} max={512} bad={bad} value={f.address} onChange={(n) => change(f.id, (x) => void (x.address = n))} />
                <small className={bad ? 'bad' : ''}>{f.channels.length > 1 ? t('{a} to {b}', { a: f.address, b: last(f) }) : f.address}</small>
                <Button size="sm" variant="ghost" icon={<Zap size={13} />} title={t('It blinks on the set')} onClick={() => void say('locate', f.id)}>
                  {t('Locate')}
                </Button>
                <IconButton tip={t('Remove')} ghost icon={<Trash2 size={14} />} onClick={() => void remove(f)} />
              </div>
              {!modelOf(f.model) && <Custom f={f} set={(fn) => change(f.id, fn)} />}
            </div>
          );
        })}
      </div>
    </>
  );
}

const modelOptions = () => [...Object.values(MODELS).flat().map((m) => ({ value: m.name, label: t(m.name) })), { value: CUSTOM, label: t('Other model') }];
function takeModel(f: Fixture, v: string) {
  const m = modelOf(v);
  f.model = v;
  if (m) [f.channels, f.white] = [[...m.channels], m.white ?? [2700, 6500]];
}

/** Les canaux d'un projecteur qui n'est pas dans la liste, comme sa notice les donne. */
function Custom({ f, set }: { f: Fixture; set: (fn: (f: Fixture) => void) => void }) {
  const options = (now: string) => [...new Set([...Object.keys(WORDS), now])].map((k) => ({ value: k, label: WORDS[k]?.() ?? t('Fixed at {n}', { n: k }) }));
  return (
    <div className="lx-custom">
      {f.channels.map((c, i) => (
        <span key={i}>
          <b>{f.address + i}</b>
          <Dropdown value={c} options={options(c)} onChange={(v) => set((x) => void (x.channels[i] = v))} />
          {f.channels.length > 1 && <IconButton tip={t('Remove')} ghost icon={<X size={12} />} onClick={() => set((x) => void x.channels.splice(i, 1))} />}
        </span>
      ))}
      <Button size="sm" variant="ghost" icon={<Plus size={13} />} disabled={f.channels.length >= 64} onClick={() => set((x) => void x.channels.push('0'))}>
        {t('Channel')}
      </Button>
      {f.channels.includes('cct') &&
        ([0, 1] as const).map((i) => (
          <label key={i} className="lx-k">
            {i ? t('to') : t('White from')}
            <Num label={i ? t('to') : t('White from')} max={20000} value={f.white[i]} onChange={(n) => set((x) => void (x.white[i] = n))} />K
          </label>
        ))}
    </div>
  );
}

// ---------- Le plan : où est chaque projecteur ----------

function Plan({ s, l, set, say, tab }: { s: StudioDoc; l: Lights; set: Set; say: Say; tab: React.ReactNode }) {
  const [sel, setSel] = useState(l.fixtures[0]?.id ?? '');
  const [amb, setAmb] = useState(l.scenes.find((x) => x.looks.some((y) => y.level))?.id ?? l.scenes[0]?.id ?? '');
  const [drag, setDrag] = useState<{ id: string; x: number; z: number } | null>(null);
  const scene = l.scenes.find((x) => x.id === amb) ?? l.scenes[0];
  const lamps = placedLamps(s);
  const f = l.fixtures.find((x) => x.id === sel) ?? l.fixtures[0];
  const at = lamps.find((x) => x.id === f?.id);
  /** Un projecteur qu'on touche prend sa place d'usage, puis ce qu'on change. */
  const place = (id: string, v: Partial<Fixture>) =>
    set((x) => {
      const now = lamps.find((y) => y.id === id)!;
      for (const y of x.fixtures) if (y.id === id) Object.assign(y, { x: now.x, y: now.y, z: now.z, ...v });
    });
  const put = (v: Partial<Look>) => f && scene && set((x) => x.scenes.filter((y) => y.id === scene.id).forEach((y) => (y.looks = [...y.looks.filter((z) => z.fixture !== f.id), { ...lookOf(y.looks, f), ...v }])));
  const five = (v: number) => Math.round(v * 20) / 20;
  const shown: StudioDoc = drag ? { ...s, lights: { ...l, fixtures: l.fixtures.map((x) => (x.id === drag.id ? { ...x, ...drag, y: lamps.find((y) => y.id === x.id)!.y } : x)) } } : s;
  const look = f && lookOf(scene?.looks ?? [], f);
  const model = setOf(shown, extras(s), looksAt(s), decorUrl);
  const there = model.lamps.find((x) => x.id === f?.id);
  const white = f && look && canWhite(f) && !(look.color && canColor(f));
  return (
    <>
      <div className="lx-bar">
        {tab}
        <span className="st-spacer" />
        <div className="lx-uni" role="group" aria-label={t('Ambiances')}>
          {l.scenes.map((x) => (
            <button key={x.id} type="button" className={x === scene ? 'on' : ''} aria-pressed={x === scene} onClick={() => setAmb(x.id)}>
              {x.name}
            </button>
          ))}
        </div>
      </div>
      <div className="pl3">
        <Stage3D
          model={model}
          mood={moodOf(s, scene?.looks)}
          state={{ beams: true, pick: f?.id }}
          view={{ size: 6.7, tilt: 32, cy: -0.045 }}
          onPick={(h) => h?.kind === 'lamp' && setSel(h.id)}
          moves={['lamp']}
          onMove={(h, x, z, end) => (end ? (setDrag(null), place(h.id, { x: five(x), z: five(z) })) : setDrag({ id: h.id, x, z }))}
          tags={f && there ? [{ key: f.id, at: [there.x, there.y + (there.kind === 'tube' ? 0.9 : 0.34), there.z], node: <span className="s3d-tag on"><b>{f.name}</b></span> }] : []}
        />
        <aside>
          <section className="pl3-list">
            {l.fixtures.map((x) => {
              const k = lookOf(scene?.looks ?? [], x);
              return (
                <button key={x.id} type="button" className={x === f ? 'on' : ''} onClick={() => setSel(x.id)}>
                  <i style={{ background: shade(x, k), opacity: 0.25 + k.level * 0.0075 }} />
                  <b>{x.name}</b>
                  <small>
                    {x.universe}.{String(x.address).padStart(3, '0')}
                  </small>
                </button>
              );
            })}
            <button type="button" className="add" onClick={() => setSel(addFixture(l, set, f?.universe ?? 1, f).id)}>
              <Plus size={14} />
              {t('Fixture')}
            </button>
          </section>
          {f && at && look && (
            <section>
              <h3>
                {f.name}
                <IconButton tip={t('Locate')} ghost icon={<Zap size={15} />} onClick={() => void say('locate', f.id)} />
              </h3>
              <small className="pl3-sub">{t(f.model)}</small>
              {scene && (
                <label className="pl3-sl" style={{ '--c': shade(f, look), '--p': `${look.level}%` } as React.CSSProperties}>
                  <span>{t('Intensity')}</span>
                  <b>{look.level} %</b>
                  <input type="range" className="lx-level" min={0} max={100} value={look.level} onChange={(e) => put({ level: Number(e.target.value) })} />
                </label>
              )}
              {scene && white && (
                <label className="pl3-sl" style={{ '--warm': tint(range(f)[0]), '--mid': tint((range(f)[0] + range(f)[1]) / 2), '--cool': tint(range(f)[1]) } as React.CSSProperties}>
                  <span>{t('Temperature')}</span>
                  <b>{look.white} K</b>
                  <input type="range" className="lx-white" min={range(f)[0]} max={range(f)[1]} step={100} value={look.white} onChange={(e) => put({ white: Number(e.target.value) })} />
                </label>
              )}
              {scene && canColor(f) && !white && (
                <label className="pl3-sl">
                  <span>{t('Colour')}</span>
                  <input type="color" value={look.color || COLOR} onChange={(e) => put({ color: e.target.value })} />
                </label>
              )}
              <div className="pl3-two">
                <Field label={t('Type')}>
                  <Dropdown
                    value={kindOf(f)}
                    options={[
                      { value: 'panel', label: t('Panel') },
                      { value: 'spot', label: t('lights|Spot') },
                      { value: 'tube', label: t('Tube') },
                    ]}
                    onChange={(v) => place(f.id, { shape: v as Fixture['shape'], ...(f.y ? {} : lampSpot(v as 'panel', l.fixtures.filter((x) => x !== f && kindOf(x) === v).length)) })}
                  />
                </Field>
                <Field label={t('Lights up')}>
                  <Dropdown
                    value={f.aim}
                    options={[
                      { value: '', label: t('The table') },
                      ...s.set.table.places.map((_, i) => ({ value: String(i + 1), label: t('Place {n}', { n: i + 1 }) })),
                      { value: 'left', label: t('Left wall') },
                      { value: 'back', label: t('Right wall') },
                    ]}
                    onChange={(v) => place(f.id, { aim: v })}
                  />
                </Field>
              </div>
              <div className="pl3-three">
                <Metres label={t('Height')} value={at.y} min={0.1} max={15} onChange={(n) => place(f.id, { y: n })} />
                <Metres label="X" value={at.x} min={-30} onChange={(n) => place(f.id, { x: n })} />
                <Metres label="Z" value={at.z} min={-30} onChange={(n) => place(f.id, { z: n })} />
              </div>
            </section>
          )}
        </aside>
      </div>
    </>
  );
}

// ---------- Les ambiances d'un node ----------

/** Un petit plateau éclairé : les blancs sur les personnes, les couleurs sur le fond. */
function Stage({ l, looks }: { l: Lights; looks: Look[] }) {
  const lit = l.fixtures.map((f) => ({ f, x: lookOf(looks, f) }));
  const mix = (a: { c: string; o: number }[]) => a.reduce((m, y) => (y.o > m.o ? y : m), { c: 'none', o: 0 });
  const of = (color: boolean, n: number, k: number) =>
    mix(
      lit
        .filter(({ f, x }) => !!(x.color && canColor(f)) === color)
        .filter((_, i) => i % n === k)
        .map(({ f, x }) => ({ c: shade(f, x), o: x.level / 100 })),
    );
  const faces = [0, 1, 2].map((k) => of(false, 3, k));
  const back = [0, 1].map((k) => of(true, 2, k));
  return (
    <svg className="lx-stage" viewBox="0 0 192 108" aria-hidden="true">
      <rect width="192" height="108" className="bg" />
      {back.map((b, i) => (
        <ellipse key={i} cx={i ? 158 : 34} cy="36" rx="78" ry="62" fill={b.c} opacity={b.o * 0.75} className="blur" />
      ))}
      {faces.map((a, i) => {
        const x = 58 + i * 38;
        return (
          <g key={i}>
            <ellipse cx={x} cy="56" rx="26" ry="32" fill={a.c} opacity={a.o * 0.3} className="blur" />
            {[1, a.o * 0.85].map((o, k) => (
              <g key={k} fill={k ? a.c : undefined} className={k ? '' : 'who'} opacity={o}>
                <circle cx={x} cy="50" r="7.5" />
                <path d={`M${x - 15} 84c0-16 5-22 15-22s15 6 15 22z`} opacity={k ? 0.45 : 1} />
              </g>
            ))}
          </g>
        );
      })}
      <path d="M22 84h148l8 24H14z" className="table" />
    </svg>
  );
}

const FADES = [0, 500, 1000, 2000, 3000, 5000, 10000];

function Scenes({ l, set, say, tab }: { l: Lights; set: Set; say: Say; tab: React.ReactNode }) {
  const [sel, setSel] = useState(l.scenes[0]?.id ?? '');
  const [real, setReal] = useState(false);
  const s = l.scenes.find((x) => x.id === sel) ?? l.scenes[0];
  const go = useRef(say);
  go.current = say;
  // Le plateau suit ce qu'on règle, et revient à ce qu'il était quand on s'en va.
  const now = real && s ? JSON.stringify([s.id, s.looks, l.fixtures, l.address, l.protocol, l.multicast]) : '';
  useEffect(() => {
    if (!now) return;
    const id = JSON.parse(now)[0] as string;
    const send = () => void go.current('look', id).then((ok) => ok || setReal(false));
    const first = setTimeout(send, 120);
    const again = setInterval(send, 4000);
    return () => (clearTimeout(first), clearInterval(again));
  }, [now]);
  useEffect(() => {
    if (!real) return;
    return () => void go.current('stop');
  }, [real]);
  const add = () => {
    let n = l.scenes.length + 1;
    while (l.scenes.some((x) => x.name === t('Ambiance {n}', { n }))) n++;
    const id = newId('l');
    const looks = s?.looks.some((x) => x.level) ? structuredClone(s.looks) : l.fixtures.map((f) => ({ ...lookOf([], f), level: 75 }));
    set((x) => void x.scenes.push({ id, name: t('Ambiance {n}', { n }), sequence: 0, cue: '', fade: s?.fade ?? 2000, looks }));
    setSel(id);
  };
  const change = (fn: (x: Scene) => void) => set((x) => x.scenes.filter((y) => y.id === s?.id).forEach(fn));
  const put = (f: Fixture, v: Partial<Look>) =>
    change((x) => {
      const was = lookOf(x.looks, f);
      x.looks = [...x.looks.filter((y) => y.fixture !== f.id), { ...was, ...v }];
    });
  return (
    <>
      <div className="lx-bar">
        {tab}
        <span className="st-spacer" />
        {s && <Switch label={t('See it for real on the set')} checked={real} onChange={setReal} />}
      </div>
      <div className="lx-scenes">
        {l.scenes.map((x) => (
          <button key={x.id} type="button" className={x.id === s?.id ? 'on' : ''} aria-pressed={x.id === s?.id} onClick={() => setSel(x.id)}>
            <Stage l={l} looks={x.looks} />
            <b>{x.name}</b>
          </button>
        ))}
        <button type="button" className="add" disabled={!l.fixtures.length} onClick={add}>
          <Plus size={18} />
          <b>{t('Ambiance')}</b>
        </button>
      </div>
      {s && (
        <div className="lx-scene">
          <div className="lx-bar">
            <input className="lx-title" aria-label={t('Name')} value={s.name} maxLength={60} onChange={(e) => change((x) => void (x.name = e.target.value))} />
            <span className="st-spacer" />
            <span className="lx-fade">
              {t('Fade')}
              <Dropdown value={String(s.fade)} options={[...new Set([...FADES, s.fade])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: n ? t('{n} s', { n: String(n / 1000).replace('.', ',') }) : t('None') }))} onChange={(v) => change((x) => void (x.fade = Number(v)))} />
            </span>
            <IconButton
              tip={t('Remove')}
              ghost
              icon={<Trash2 size={15} />}
              onClick={async () => {
                if (await sure(s.name)) set((x) => void (x.scenes = x.scenes.filter((y) => y.id !== s.id)));
              }}
            />
          </div>
          <div className="lx-looks">
            {l.fixtures.map((f) => {
              const x = lookOf(s.looks, f);
              const colored = !!x.color && canColor(f);
              const [a, b] = range(f);
              return (
                <div key={f.id} style={{ '--c': shade(f, x) } as React.CSSProperties}>
                  <b>{f.name}</b>
                  <input type="range" className="lx-level" style={{ '--p': `${x.level}%` } as React.CSSProperties} min={0} max={100} value={x.level} aria-label={`${f.name}, ${t('Intensity')}`} onChange={(e) => put(f, { level: Number(e.target.value) })} />
                  <strong>{x.level} %</strong>
                  <span className="lx-tint">
                    {canColor(f) && canWhite(f) ? (
                      <IconButton tip={colored ? t('Back to white') : t('Choose a colour')} ghost icon={colored ? <Palette size={14} /> : <Thermometer size={14} />} onClick={() => put(f, { color: colored ? '' : COLOR })} />
                    ) : (
                      canWhite(f) && <Thermometer size={14} />
                    )}
                    {colored ? (
                      <input type="color" value={x.color} aria-label={`${f.name}, ${t('Colour')}`} onChange={(e) => put(f, { color: e.target.value })} />
                    ) : (
                      canWhite(f) && (
                        <>
                          <input type="range" className="lx-white" style={{ '--warm': tint(a), '--mid': tint((a + b) / 2), '--cool': tint(b) } as React.CSSProperties} min={a} max={b} step={100} value={x.white} aria-label={`${f.name}, ${t('Temperature')}`} onChange={(e) => put(f, { white: Number(e.target.value) })} />
                          <em>{x.white} K</em>
                        </>
                      )
                    )}
                  </span>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </>
  );
}

// ---------- grandMA3 onPC, CueCore ----------

function Console({ l, set, say }: { l: Lights; set: Set; say: Say }) {
  const core = l.kind === 'cuecore';
  const change = (id: string, fn: (x: Scene) => void) => set((x) => x.scenes.filter((y) => y.id === id).forEach(fn));
  const add = () =>
    set((x) => {
      const prev = x.scenes[x.scenes.length - 1];
      let n = x.scenes.length + 1;
      while (x.scenes.some((y) => y.name === t('Ambiance {n}', { n }))) n++;
      x.scenes.push({ id: newId('l'), name: t('Ambiance {n}', { n }), sequence: prev?.sequence || 1, cue: String(Math.floor(Number(prev?.cue) || 0) + 1), fade: 0, looks: [] });
    });
  return (
    <>
      <div className="lx-four">
        <Address l={l} set={set} />
        <Field label={core ? t('Port') : t('OSC port')}>
          <Num label={t('Port')} max={65535} placeholder={core ? '7000' : '8000'} value={l.port} onChange={(n) => set((x) => void (x.port = n))} />
        </Field>
      </div>
      <div className="lx-bar">
        <h3 className="sd-h">{t('Ambiances')}</h3>
        <span className="st-spacer" />
        <Button size="sm" icon={<Plus size={13} />} onClick={add}>
          {t('Ambiance')}
        </Button>
      </div>
      <div className="lx-cues">
        {l.scenes.map((x) => (
          <div key={x.id}>
            <Lightbulb size={16} />
            <Field label={t('Name')}>
              <input value={x.name} maxLength={60} onChange={(e) => change(x.id, (y) => void (y.name = e.target.value))} />
            </Field>
            <Field label={core ? 'Playback' : t('Sequence')}>
              <Num label={core ? 'Playback' : t('Sequence')} max={core ? 16 : 9999} value={x.sequence} onChange={(n) => change(x.id, (y) => void (y.sequence = n))} />
            </Field>
            <Field label="Cue">
              <input className="st-mono" inputMode="decimal" maxLength={8} value={x.cue} aria-invalid={!x.cue || undefined} onChange={(e) => change(x.id, (y) => void (y.cue = e.target.value.replace(',', '.').replace(core ? /\D/g : /[^\d.]/g, '')))} />
            </Field>
            <Button size="sm" variant="ghost" icon={<Play size={13} />} disabled={!l.address} onClick={() => void say('scene', x.id)}>
              {t('Try it')}
            </Button>
            <IconButton
              tip={t('Remove')}
              ghost
              icon={<Trash2 size={14} />}
              onClick={async () => {
                if (await sure(x.name)) set((y) => void (y.scenes = y.scenes.filter((z) => z.id !== x.id)));
              }}
            />
          </div>
        ))}
      </div>
      <div className="lx-four">
        <Field label={t('lights|Turn off')}>
          {core ? (
            <Dropdown
              value={l.off}
              options={[
                { value: 'all', label: t('Release every playback') },
                { value: '', label: t('Release those of the ambiances') },
              ]}
              onChange={(v) => set((x) => void (x.off = v))}
            />
          ) : (
            <input className="st-mono" maxLength={200} placeholder={[...new Set(l.scenes.map((x) => `Off Sequence ${x.sequence}`))].join(', ') || 'Off Sequence 1'} value={l.off} onChange={(e) => set((x) => void (x.off = e.target.value))} />
          )}
        </Field>
      </div>
    </>
  );
}
