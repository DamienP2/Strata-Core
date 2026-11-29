// Réglages › Santé › Mires et analyse. Générateur · envoyé : des mires (image, son, timecode)
// envoyées par le Core vers une sortie SDI, un flux ST 2110, une destination NDI, un flux réseau ou
// un flux MXL pour les applis. Analyseur · reçu : vérifier n'importe quelle source.
import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { Pencil, Plus, Trash2, TvMinimal } from 'lucide-react';
import { Badge, Dropdown, Empty, Field, FieldGrid, Modal, PageHead, Segmented, Switch, confirmDialog, t, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { usePoll } from '../../poll';
import { Preview, Tile } from '../hardware/Inputs';

const Probe = lazy(() => import('./probe/Probe').then((m) => ({ default: m.Probe })));

export interface Generator {
  id: string;
  name: string;
  enabled: boolean;
  target: string;
  format: string;
  pattern: string;
  color: string;
  ident: string;
  burnTc: boolean;
  clock: boolean;
  marker: boolean;
  tone: string;
  level: number;
  channels: number;
  channelIdent: boolean;
  tonePerChannel: boolean;
  atc: boolean;
  /** Des sous-titres de test CEA-608 dans le flux de données (ST 2110-40). */
  testCaptions?: boolean;
  /** Les incrustations placées librement ; absentes : celles des anciens réglages. */
  overlays?: Overlay[] | null;
}

/** Une incrustation : texte (`{name}`, `{format}`), timecode maison ou heure ; centrée en (x, y)
 *  (part de l'image), haute de `size` (part de la hauteur). */
export interface Overlay {
  kind: 'text' | 'timecode' | 'clock';
  text: string;
  x: number;
  y: number;
  size: number;
}

/** Les incrustations d'un générateur : les siennes, ou celles de ses anciens réglages (comme le Core). */
function overlaysOf(g: Generator): Overlay[] {
  if (g.overlays) return g.overlays;
  const v: Overlay[] = [];
  if (g.ident) v.push({ kind: 'text', text: g.ident, x: 0.5, y: g.pattern === 'avsync' ? 0.18 : 0.5, size: 1 / 15 });
  if (g.burnTc) v.push({ kind: 'timecode', text: '', x: 0.5, y: 0.83, size: 1 / 16 });
  if (g.clock) v.push({ kind: 'clock', text: '', x: 0.88, y: 0.08, size: 1 / 22 });
  return v;
}

interface GenStatus {
  state: 'starting' | 'running' | 'error';
  format?: string | null;
  frames: number;
  error?: string | null;
}

interface Target {
  target: string;
  label: string;
  kind: 'sdi' | '2110' | 'ndi' | 'stream' | 'mxl';
  format?: string | null;
  channels?: number | null;
}

interface View {
  generators: (Generator & { status?: GenStatus | null; flow?: string | null })[];
  targets: Target[];
  mxl: boolean;
}

const enc = encodeURIComponent;
const PATTERNS: [string, string][] = [
  ['bars75', 'Bars 75 %'],
  ['bars100', 'Bars 100 %'],
  ['smpte', 'SMPTE RP 219'],
  ['ramp', 'Ramp'],
  ['checker', 'Checkerboard'],
  ['zoneplate', 'Zone plate'],
  ['solid', 'Solid colour'],
  ['black', 'Black'],
  ['lipsync', 'Lip sync'],
  ['avsync', 'AV sync (per channel)'],
  ['syncdial', 'Sync dial'],
];
const TONES: [string, string][] = [
  ['1k', '1 kHz'],
  ['400', '400 Hz'],
  ['pink', 'Pink noise'],
  ['silence', 'Silence'],
];
const FORMATS = ['1080i50', '1080p25', '1080p50', '720p50', '1080i59.94', '1080p29.97', '1080p59.94', '720p59.94', '1080p23.98', '1080p24', '2160p23.98', '2160p24', '2160p25', '2160p29.97', '2160p50', '2160p59.94', '576i50'];
const KIND_LABEL: Record<Target['kind'], string> = { sdi: 'SDI output', '2110': 'ST 2110 flow', ndi: 'NDI destination', stream: 'Network stream', mxl: 'MXL flow' };

const patternName = (p: string) => t(PATTERNS.find(([k]) => k === p)?.[1] ?? p);
const toneName = (p: string) => t(TONES.find(([k]) => k === p)?.[1] ?? p);

/** Un identifiant d'après le nom : « Mire régie » → « mire-regie ». */
function slug(name: string, taken: string[]): string {
  const base =
    name
      .normalize('NFD')
      .replace(/[̀-ͯ]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 40) || 'mire';
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** Santé › Sonde : vérifier n'importe quelle source ou flux. */
export function ProbePage() {
  return (
    <>
      <PageHead title={t('Probe')} sub={t('Check any source, or any flow an app sends: picture, sound, timing, network.')} />
      <Suspense fallback={null}>
        <Probe />
      </Suspense>
    </>
  );
}

/** Santé › Générateur de mire : des mires (image, son, timecode) vers un flux MXL ou une sortie de test. */
export function TestPatternsPage() {
  const data = usePoll<View>('/api/testgen', 2000);
  const latest = useRef<View | null>(null);
  latest.current = data;
  const [editing, setEditing] = useState<Generator | null>(null);
  const [saving, setSaving] = useState(false);
  const save = async (generators: Generator[]) => {
    setSaving(true);
    try {
      await api('PUT', '/api/testgen', { generators: generators.map(({ status: _s, flow: _f, ...g }: Generator & { status?: unknown; flow?: unknown }) => g) });
      return true;
    } catch (e) {
      toast(friendly(e), 'error');
      return false;
    } finally {
      setSaving(false);
    }
  };
  const gens = data?.generators ?? [];
  const targetOf = (g: Generator) => (g.target === 'mxl' ? { label: `testgen/${g.id}`, kind: 'mxl' as const } : data?.targets.find((x) => x.target === g.target));
  const fresh: Generator = { id: '', name: '', enabled: true, target: 'mxl', format: '', pattern: 'bars75', color: '#336699', ident: '', burnTc: true, clock: false, marker: true, tone: '1k', level: -18, channels: 8, channelIdent: false, tonePerChannel: false, atc: true };

  return (
    <>
      <PageHead title={t('Test pattern generator')} sub={t('Test patterns (picture, sound, timecode) as an MXL flow for the apps, or on an output for a test.')}>
        <button type="button" className="st-btn primary" onClick={() => setEditing({ ...fresh, name: '' })}>
          <Plus size={14} /> {t('New generator')}
        </button>
      </PageHead>
      {data && !data.mxl && <p className="core-warn">{t('MXL is not available: the test patterns need it.')}</p>}
      {(gens.length === 0 ? (
          <Empty icon={TvMinimal} text={t('No test pattern generator')} />
        ) : (
          <div className="core-inputs">
            {gens.map((g) => {
              const st = g.status;
              const tg = targetOf(g);
              const sub = [tg ? `${t(KIND_LABEL[tg.kind])} · ${tg.label}` : t('Destination gone'), st?.format].filter(Boolean).join(' · ');
              return (
                <Tile
                  key={g.id}
                  pic={<Preview src={`/api/testgen/${enc(g.id)}/preview.jpg`} on={st?.state === 'running'} empty={g.enabled ? t('No picture') : t('Off')} />}
                  head={
                    <>
                      <strong className="core-input-wire">{g.name}</strong>
                      {!g.enabled ? <Badge>{t('Off')}</Badge> : st?.state === 'running' ? <Badge tone="ok">{t('On air')}</Badge> : st?.state === 'error' ? <Badge tone="bad">{t('Error')}</Badge> : <Badge>{t('Starting…')}</Badge>}
                    </>
                  }
                  sub={sub}
                  error={g.enabled ? st?.error : null}
                  foot={
                    <div className="core-stream-foot">
                      <span className="st-muted">
                        {patternName(g.pattern)}
                        {g.ident ? ` · « ${g.ident} »` : ''} · {g.tone === 'silence' ? t('Silence') : `${toneName(g.tone)} ${g.level} dBFS`}
                      </span>
                      <span className="core-stream-actions">
                        <Switch
                          checked={g.enabled}
                          onChange={(on) => {
                            const cur = latest.current?.generators ?? [];
                            void save(cur.map((x) => (x.id === g.id ? { ...x, enabled: on } : x)));
                          }}
                        />
                        <button type="button" className="st-icon-btn ghost" title={t('Edit')} onClick={() => setEditing(g)}>
                          <Pencil size={14} />
                        </button>
                        <button
                          type="button"
                          className="st-icon-btn ghost"
                          title={t('Delete')}
                          onClick={async () => {
                            if (await confirmDialog({ title: t('Delete {name}?', { name: g.name }), confirm: t('Delete'), danger: true })) {
                              const cur = latest.current?.generators ?? [];
                              await save(cur.filter((x) => x.id !== g.id));
                            }
                          }}
                        >
                          <Trash2 size={14} />
                        </button>
                      </span>
                    </div>
                  }
                />
              );
            })}
          </div>
        ))}
      {editing && data && (
        <Editor
          value={editing}
          view={data}
          busy={saving}
          onClose={() => setEditing(null)}
          onSave={async (v) => {
            const cur = latest.current?.generators ?? [];
            const list = [...cur];
            const item = { ...v, id: v.id || slug(v.name, cur.map((x) => x.id)) };
            const k = editing.id ? list.findIndex((x) => x.id === editing.id) : -1;
            if (k < 0) list.push(item);
            else list[k] = item;
            if (await save(list)) setEditing(null);
          }}
        />
      )}
    </>
  );
}

function Editor({ value, view, busy, onClose, onSave }: { value: Generator; view: View; busy: boolean; onClose: () => void; onSave: (v: Generator) => void }) {
  const [v, setV] = useState<Generator>(() => ({ ...value, overlays: overlaysOf(value) }));
  const set = <K extends keyof Generator>(k: K, x: Generator[K]) => setV({ ...v, [k]: x });
  const [sel, setSel] = useState<number | null>(null);
  const overlays = v.overlays ?? [];
  const setOverlays = (o: Overlay[]) => setV((cur) => ({ ...cur, overlays: o }));
  const target = view.targets.find((x) => x.target === v.target);
  const forcedFormat = target?.format ?? null;
  const forcedChannels = target?.channels ?? null;
  const taken = new Set(view.generators.filter((g) => g.enabled && g.id !== value.id && g.target !== 'mxl').map((g) => g.target));
  const valid = v.name.trim().length > 0;
  return (
    <Modal
      title={value.name ? t('Edit {name}', { name: value.name }) : t('New generator')}
      icon={<TvMinimal size={16} />}
      wide
      onClose={onClose}
      onSubmit={() => valid && onSave({ ...v, name: v.name.trim() })}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || !valid}>
            {t('OK')}
          </button>
        </>
      }
    >
      <div className="core-gen-edit">
      <div className="core-gen-form">
      <FieldGrid two>
        <Field label={t('Name')}>
          <input value={v.name} placeholder={t('Control room test pattern')} onChange={(e) => set('name', e.target.value)} />
        </Field>
        <Field label={t('Where it goes')} group>
          <Dropdown
            value={v.target}
            options={[
              { value: 'mxl', label: t('MXL flow for the apps') },
              ...view.targets.map((x) => ({ value: x.target, label: `${t(KIND_LABEL[x.kind])} · ${x.label}`, disabled: taken.has(x.target) })),
            ]}
            onChange={(x) => set('target', x)}
          />
        </Field>
        <Field label={t('Format')} hint={forcedFormat ? t('Set by the ST 2110 flow.') : undefined} group>
          {forcedFormat ? (
            <input value={forcedFormat} disabled />
          ) : (
            <Dropdown value={v.format} options={[{ value: '', label: t('As the destination (else the default format)') }, ...FORMATS.map((f) => ({ value: f, label: f }))]} onChange={(x) => set('format', x)} />
          )}
        </Field>
      </FieldGrid>
      <Field label={t('Picture')} group>
        <div className="core-chips">
          {PATTERNS.map(([k, label]) => (
            <button key={k} type="button" className={`core-chip${v.pattern === k ? ' on' : ''}`} aria-pressed={v.pattern === k} onClick={() => set('pattern', k)}>
              {t(label)}
            </button>
          ))}
        </div>
      </Field>
      {v.pattern === 'solid' && (
        <Field label={t('Colour')}>
          <input type="color" value={v.color} onChange={(e) => set('color', e.target.value)} />
        </Field>
      )}
      {v.pattern === 'lipsync' && <p className="st-muted core-note">{t('A white flash and a cut in the tone once a second, at the same instant: the analyzer measures the lip sync with it.')}</p>}
      {v.pattern === 'syncdial' && <p className="st-muted core-note">{t('A dial on colour bars, from −500 ms (sound early, on the left) to +500 ms (sound late, on the right): the needle crosses 0 at the top when the beep sounds on every channel and the centre turns white. By eye, read on the dial where the needle is when you hear the beep; the analyzer measures each channel.')}</p>}
      {v.pattern === 'avsync' && <p className="st-muted core-note">{t('A cursor sweeps a ±500 ms scale and reaches 0 at the white flash, with a short beep on every channel at the same instant: by eye, the cursor shows where the beep is heard; the analyzer measures each channel.')}</p>}
      <div className="core-switches">
        <Switch checked={v.marker} onChange={(x) => set('marker', x)} label={t('Moving marker (a frozen picture shows)')} />
      </div>
      <Field label={t('Sound')} group>
        <Segmented value={v.tone} options={TONES.map(([k, label]) => ({ value: k, label: t(label) }))} onChange={(x) => set('tone', x)} />
      </Field>
      <FieldGrid two>
        <Field label={t('Level')} group>
          <Dropdown
            value={String(v.level)}
            options={[
              { value: '-18', label: '−18 dBFS (EBU)' },
              { value: '-20', label: '−20 dBFS (SMPTE)' },
              { value: '-12', label: '−12 dBFS' },
              { value: '0', label: '0 dBFS' },
            ]}
            onChange={(x) => set('level', Number(x))}
          />
        </Field>
        <Field label={t('Channels')} hint={forcedChannels ? t('Set by the ST 2110 audio flows.') : undefined} group>
          {forcedChannels ? (
            <input value={forcedChannels} disabled />
          ) : (
            <Dropdown value={String(v.channels)} options={[2, 4, 8, 16].map((n) => ({ value: String(n), label: String(n) }))} onChange={(x) => set('channels', Number(x))} />
          )}
        </Field>
      </FieldGrid>
      <div className="core-switches">
        <Switch checked={v.channelIdent} onChange={(x) => set('channelIdent', x)} label={t('Channel identification (channel n cut n times every 4 s)')} />
        <Switch checked={v.tonePerChannel} onChange={(x) => set('tonePerChannel', x)} label={t('One frequency per channel (channel n at n times the tone)')} />
        {target?.kind === '2110' && <Switch checked={v.atc} onChange={(x) => set('atc', x)} label={t('House timecode in the data flow (ATC)')} />}
        {target?.kind === '2110' && <Switch checked={!!v.testCaptions} onChange={(x) => set('testCaptions', x)} label={t('Test captions in the data flow (CEA-608): the time, a line every 2 s')} />}
      </div>
      </div>
      <aside className="core-gen-preview" aria-label={t('Preview')}>
        <Still g={v} overlays={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />
        <p className="st-muted">{t('The picture as it will go out, at the format of its destination. Drag a text to move it, its corner to resize it.')}</p>
        <OverlayList list={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />
      </aside>
      </div>
    </Modal>
  );
}

/** L'aperçu d'un réglage pas encore enregistré : une image rendue par le Core (la même que
 *  celle qui partira), refaite à chaque changement et toutes les 2 s (timecode, heure). */
function Still({ g, overlays, sel, setSel, onChange }: { g: Generator; overlays: Overlay[]; sel: number | null; setSel: (i: number | null) => void; onChange: (o: Overlay[]) => void }) {
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const body = JSON.stringify(g);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setTick((x) => x + 1), 2000);
    return () => clearInterval(id);
  }, []);
  useEffect(() => {
    let dead = false;
    const timer = setTimeout(async () => {
      try {
        const res = await fetch('/api/testgen/still.jpg', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' }, body });
        if (!res.ok) throw new Error(await res.text());
        const blob = await res.blob();
        if (dead) return;
        setError(null);
        setUrl((old) => {
          if (old) URL.revokeObjectURL(old);
          return URL.createObjectURL(blob);
        });
      } catch (e) {
        if (!dead) setError(friendly(e));
      }
    }, 250);
    return () => {
      dead = true;
      clearTimeout(timer);
    };
  }, [body, tick]);
  useEffect(() => () => {
    setUrl((old) => {
      if (old) URL.revokeObjectURL(old);
      return null;
    });
  }, []);
  return (
    <div className="core-gen-still">
      {url ? <img src={url} alt={t('Preview of the test pattern')} /> : <span className="st-muted">{error ?? t('Loading…')}</span>}
      <OverlayBoxes list={overlays} sel={sel} setSel={setSel} onChange={onChange} />
    </div>
  );
}

const SAMPLE: Record<Overlay['kind'], string> = { text: '', timecode: '00:00:00:00', clock: '00:00:00' };
let measurer: CanvasRenderingContext2D | null = null;
/** La largeur d'un texte (px) dans la police que le Core utilise, pour la boîte de l'aperçu. */
function textWidth(o: Overlay, px: number): number {
  measurer ??= document.createElement('canvas').getContext('2d');
  if (!measurer) return px * 6;
  measurer.font = o.kind === 'text' ? `600 ${px}px Inter, system-ui, sans-serif` : `700 ${px}px "JetBrains Mono", monospace`;
  return measurer.measureText(o.kind === 'text' ? o.text || ' ' : SAMPLE[o.kind]).width;
}

/** Les incrustations sur l'aperçu : on les déplace en les tirant, on les agrandit par leur coin. */
function OverlayBoxes({ list, sel, setSel, onChange }: { list: Overlay[]; sel: number | null; setSel: (i: number | null) => void; onChange: (o: Overlay[]) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [drag, setDrag] = useState<{ i: number; o: Overlay } | null>(null);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const start = (e: React.PointerEvent, i: number, resize: boolean) => {
    e.preventDefault();
    e.stopPropagation();
    setSel(i);
    const o0 = list[i];
    const x0 = e.clientX;
    const y0 = e.clientY;
    let cur = o0;
    const move = (ev: PointerEvent) => {
      const dx = (ev.clientX - x0) / Math.max(1, size.w);
      const dy = (ev.clientY - y0) / Math.max(1, size.h);
      cur = resize ? { ...o0, size: Math.min(0.3, Math.max(0.015, o0.size + dy)) } : { ...o0, x: Math.min(1, Math.max(0, o0.x + dx)), y: Math.min(1, Math.max(0, o0.y + dy)) };
      setDrag({ i, o: cur });
    };
    const up = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', up);
      setDrag(null);
      onChange(list.map((x, k) => (k === i ? cur : x)));
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', up);
  };
  return (
    <div ref={box} className="core-gen-boxes" onPointerDown={() => setSel(null)}>
      {size.h > 0 &&
        list.map((o0, i) => {
          const o = drag?.i === i ? drag.o : o0;
          const px = o.size * size.h;
          const w = textWidth(o, px) + px * 0.67;
          return (
            <div
              key={i}
              className={`core-gen-box${sel === i ? ' on' : ''}`}
              style={{ left: o.x * size.w - w / 2, top: o.y * size.h - px * 0.62, width: w, height: px * 1.24 }}
              title={o.kind === 'text' ? o.text : o.kind === 'timecode' ? t('House timecode') : t('Server time')}
              onPointerDown={(e) => start(e, i, false)}
            >
              <i className="core-gen-handle" onPointerDown={(e) => start(e, i, true)} />
            </div>
          );
        })}
    </div>
  );
}

/** La liste des incrustations : leur texte, leur taille, et de quoi en ajouter ou en retirer. */
function OverlayList({ list, sel, setSel, onChange }: { list: Overlay[]; sel: number | null; setSel: (i: number | null) => void; onChange: (o: Overlay[]) => void }) {
  const add = (o: Overlay) => {
    onChange([...list, o]);
    setSel(list.length);
  };
  const put = (i: number, o: Partial<Overlay>) => onChange(list.map((x, k) => (k === i ? { ...x, ...o } : x)));
  const KIND: Record<Overlay['kind'], string> = { text: t('Text'), timecode: t('Timecode'), clock: t('Time') };
  return (
    <div className="core-gen-overlays">
      <div className="core-gen-ovhead">
        <strong>{t('Burnt-in texts')}</strong>
        <span className="core-grow" />
        <button type="button" className="st-btn small" disabled={list.length >= 12} onClick={() => add({ kind: 'text', text: '{name}', x: 0.5, y: 0.15, size: 0.06 })}>
          <Plus size={13} /> {t('Text')}
        </button>
        <button type="button" className="st-btn small" disabled={list.length >= 12} onClick={() => add({ kind: 'timecode', text: '', x: 0.5, y: 0.85, size: 0.06 })}>
          <Plus size={13} /> {t('Timecode')}
        </button>
        <button type="button" className="st-btn small" disabled={list.length >= 12} onClick={() => add({ kind: 'clock', text: '', x: 0.88, y: 0.08, size: 0.045 })}>
          <Plus size={13} /> {t('Time')}
        </button>
        <button type="button" className="st-btn small" disabled={list.length >= 12} onClick={() => add({ kind: 'text', text: '{format} · YCbCr 4:2:2 10 bits', x: 0.2, y: 0.9, size: 0.035 })}>
          <Plus size={13} /> {t('Format info')}
        </button>
      </div>
      {list.length === 0 && <p className="st-muted">{t('No overlay.')}</p>}
      {list.map((o, i) => (
        <div key={i} className={`core-gen-ovrow${sel === i ? ' on' : ''}`} onFocus={() => setSel(i)} onClick={() => setSel(i)}>
          <span className="core-gen-ovkind">{KIND[o.kind]}</span>
          {o.kind === 'text' ? (
            <input value={o.text} maxLength={80} placeholder="{name} · {format}" onChange={(e) => put(i, { text: e.target.value })} aria-label={t('Text')} />
          ) : (
            <span className="st-muted core-grow">{o.kind === 'timecode' ? t('House timecode') : t('Server time')}</span>
          )}
          <input type="range" min={1.5} max={30} step={0.5} value={Math.round(o.size * 200) / 2} onChange={(e) => put(i, { size: Number(e.target.value) / 100 })} aria-label={t('Size')} title={t('Size')} />
          <button type="button" className="st-icon-btn ghost" title={t('Remove')} onClick={() => onChange(list.filter((_, k) => k !== i))}>
            <Trash2 size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
