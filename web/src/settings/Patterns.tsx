// Réglages › Flux › Mire : les mires (image, son, timecode) faites par le Core, des sources comme
// les autres (une sortie peut en prendre une). En bandeaux comme les autres pages de Flux : un clic
// ouvre sa fenêtre (SourceWindow), qui la règle directement, l'aperçu suivant les réglages.
import { useEffect, useMemo, useRef, useState } from 'react';
import { Plus, Rainbow, Trash2, TvMinimal } from 'lucide-react';
import { Dropdown, Field, FieldGrid, Modal, Segmented, Switch, t, tn, toast } from '@strata/ui';
import { FlowHead, NoFlow } from './FlowHead';
import { useAsked } from './flowAsk';
import { api } from '../api';
import { friendly } from '../errors';
import { useResource } from '../resource';
import { freshIds, touchedIds, usePending } from '../changes/store';
import { Marked, windowMarks } from '../changes/Marks';
import { Preview } from './hardware/Inputs';
import { Plugins } from './FlowCard';
import { Band, Bands, Lane, withGone } from './FlowBand';
import { refreshSources, useSource } from './SourceIdentity';
import { SourceName, SourceWindow } from './SourceWindow';


export interface Generator {
  id: string;
  name: string;
  enabled: boolean;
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

interface View {
  generators: (Generator & { status?: GenStatus | null; source?: string | null })[];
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

/** Sources › Mires. */
export function PatternsPage({ bare }: { bare?: boolean } = {}) {
  // Relue aussitôt quand une mire change ailleurs, et toutes les 2 s (leur état).
  const res = useResource<View>('/api/patterns', 'patterns', { ms: 2000 });
  // Les réglages des mires attendent l'enregistrement (en haut) ; leur état suit le serveur.
  const server = useMemo(() => (res.data ? { generators: res.data.generators.map(({ status: _s, source: _f, ...g }: Generator & { status?: unknown; source?: unknown }) => g as Generator) } : null), [res.data]);
  const d = usePending<{ generators: Generator[] }>('patterns', '', server);
  const data = useMemo(() => {
    const v = res.data;
    if (!v || !d.view || d.view === server) return v;
    return { ...v, generators: d.view.generators.map((g) => ({ ...v.generators.find((x) => x.id === g.id), ...g })) };
  }, [res.data, d.view, server]);
  const changedIds = touchedIds(d.edits);
  const newIds = freshIds(d.edits);
  const [editing, setEditing] = useState<Generator | null>(null);
  const saving = false;
  // Les interrupteurs en cours d'envoi : montrés tout de suite dans leur nouvel état.
  const [pending, setPending] = useState<Record<string, boolean>>({});
  /** Change la liste à partir de ce que dit le serveur maintenant (rien d'un autre n'est écrasé). */
  const change = async (fn: (list: Generator[]) => Generator[]) => {
    const fresh = await res.reload();
    await api('PUT', '/api/patterns', { generators: fn(fresh.generators).map(({ status: _s, source: _f, ...g }: Generator & { status?: unknown; source?: unknown }) => g) });
    await res.reload().catch(() => {});
    void refreshSources();
  };
  const toggle = async (id: string, on: boolean) => {
    setPending((p) => ({ ...p, [id]: on }));
    try {
      await change((list) => list.map((x) => (x.id === id ? { ...x, enabled: on } : x)));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setPending(({ [id]: _, ...rest }) => rest);
    }
  };
  /** Un changement en attente (enregistré en haut). */
  const save = async (fn: (list: Generator[]) => Generator[]) => {
    d.edit((x) => void (x.generators = fn(x.generators)));
    return true;
  };
  const gens = data?.generators ?? [];
  // Les mires supprimées en attente restent, barrées (Rétablir les remet comme sur le serveur).
  const rows = withGone(res.data?.generators ?? [], gens, (g) => g.id);
  const remove = (id: string) => {
    setOpened(null);
    void save((list) => list.filter((x) => x.id !== id));
  };
  const restore = (id: string) =>
    d.edit((x) => {
      const back = server?.generators.find((g) => g.id === id);
      if (back && !x.generators.some((g) => g.id === id)) x.generators.push(structuredClone(back));
    });
  // La mire ouverte, par son id : la liste est relue toutes les 2 s.
  const [opened, setOpened] = useState<string | null>(null);
  const open = gens.find((x) => x.id === opened);
  const fresh: Generator = { id: '', name: '', enabled: false, format: '', pattern: 'bars75', color: '#336699', ident: '', burnTc: true, clock: false, marker: true, tone: '1k', level: -18, channels: 8, channelIdent: false, tonePerChannel: false };
  // Entrées : une mire à ouvrir, ou une nouvelle, demandée par la liste.
  useAsked('mires', 'in', (a) => (a.add ? setEditing({ ...fresh, name: '' }) : a.id && setOpened(a.id)));

  return (
    <>
      {!bare && (
        <FlowHead kind="mire">
          <button type="button" className="st-btn primary" onClick={() => setEditing({ ...fresh, name: '' })}>
            <Plus size={14} /> {t('New test pattern')}
          </button>
        </FlowHead>
      )}
      {!bare && data && !data.mxl && <p className="core-warn">{t('Test patterns are unavailable on this server.')}</p>}
      {bare ? null : rows.length === 0 ? (
        <NoFlow icon={Rainbow} />
      ) : (
        <Bands>
          {rows.map(({ x: g, gone }) => (
            <PatternBand key={g.id} g={g} dirty={changedIds.has(g.id)} fresh={newIds.has(g.id)} gone={gone} on={pending[g.id] ?? g.enabled} busy={g.id in pending} onToggle={(on) => void toggle(g.id, on)} onOpen={() => setOpened(g.id)} onDelete={() => remove(g.id)} onRestore={() => restore(g.id)} />
          ))}
        </Bands>
      )}
      {open && !editing && (
        <PatternWindow
          key={open.id}
          g={open}
          base={server?.generators.find((x) => x.id === open.id)}
          on={pending[open.id] ?? open.enabled}
          busy={open.id in pending}
          onToggle={(on) => void toggle(open.id, on)}
          onClose={() => setOpened(null)}
          onSave={(v) => save((list) => list.map((x) => (x.id === v.id ? { ...v, enabled: x.enabled } : x)))}
          onDelete={() => remove(open.id)}
        />
      )}
      {editing && data && (
        <Editor
          value={editing}
          busy={saving}
          onClose={() => setEditing(null)}
          onSave={async (v) => {
            const ok = await save((cur) => {
              const list = [...cur];
              const item = { ...v, id: v.id || slug(v.name, cur.map((x) => x.id)) };
              const k = editing.id ? list.findIndex((x) => x.id === editing.id) : -1;
              if (k < 0) list.push(item);
              else list[k] = item;
              return list;
            });
            if (ok) {
              setEditing(null);
              setOpened(null);
            }
          }}
        />
      )}
    </>
  );
}

type Gen = Generator & { status?: GenStatus | null };

/** Ce qu'une mire montre : son état, son aperçu, ce qu'elle fait (image, son). */
function genView(g: Gen, on: boolean) {
  const st = g.status;
  const state: { tone?: 'ok' | 'warn' | 'bad'; text: string } = !on
    ? { text: t('Cut') }
    : st?.state === 'running'
      ? { tone: 'ok', text: t('Running') }
      : st?.state === 'error'
        ? { tone: 'bad', text: t('Error') }
        : { text: t('Starting…') };
  const pic = <Preview src={`/api/sources/preview.jpg?source=${enc(`pattern/${g.id}`)}`} on={st?.state === 'running'} empty={on ? t('No picture') : t('Cut')} />;
  const video = [patternName(g.pattern), g.ident ? `« ${g.ident} »` : null].filter(Boolean).join(' · ');
  const audio = [tn(g.channels, '{n} audio channel', '{n} audio channels'), g.tone === 'silence' ? t('Silence') : `${toneName(g.tone)} · ${g.level} dBFS`].join(' · ');
  return { st, state, pic, video, audio, error: on && st?.error ? friendly(st.error) : null };
}

function PatternBand({ g, dirty, fresh, gone, on, busy, onToggle, onOpen, onDelete, onRestore }: { g: Gen; dirty?: boolean; fresh?: boolean; gone: boolean; on: boolean; busy: boolean; onToggle: (on: boolean) => void; onOpen: () => void; onDelete: () => void; onRestore: () => void }) {
  const v = genView(g, on);
  const s = useSource(`pattern/${g.id}`);
  return (
    <Band
      pic={v.pic}
      src={`pattern/${g.id}`}
      name={<SourceName k={`pattern/${g.id}`} name={g.name} />}
      from={v.st?.format || g.format || undefined}
      tone={v.state.tone}
      state={v.state.text}
      use={<Plugins list={(s?.usedBy ?? []).map((id) => ({ id }))} none="—" />}
      dirty={dirty}
      fresh={fresh}
      gone={gone}
      onDelete={onDelete}
      onRestore={onRestore}
      on={on}
      lanes={
        <>
          <Lane title={t('Video')} what={v.video} />
          <Lane title={t('Audio')} what={v.audio} />
        </>
      }
      sw={<Switch checked={on} disabled={busy} onChange={onToggle} />}
      onOpen={onOpen}
    />
  );
}

/** La fenêtre d'une mire : l'aperçu suit ses réglages à mesure qu'on les change (comme il partira). */
function PatternWindow({ g, base, on, busy, onToggle, onClose, onSave, onDelete }: { g: Gen; base?: Generator; on: boolean; busy: boolean; onToggle: (on: boolean) => void; onClose: () => void; onSave: (v: Generator) => Promise<boolean>; onDelete: () => void }) {
  const st = genView(g, on);
  const [v, setV] = useState<Generator>(() => ({ ...g, overlays: overlaysOf(g) }));
  const set = <K extends keyof Generator>(k: K, x: Generator[K]) => setV((cur) => ({ ...cur, [k]: x }));
  const [sel, setSel] = useState<number | null>(null);
  const overlays = v.overlays ?? [];
  const setOverlays = (o: Overlay[]) => setV((cur) => ({ ...cur, overlays: o }));
  const ch = windowMarks<Generator>(v, base && { ...base, overlays: overlaysOf(base) }, set);
  const label = (list: [string, string][]) => (k: string) => t(list.find(([x]) => x === k)?.[1] ?? k);
  return (
    <SourceWindow
      k={`pattern/${g.id}`}
      name={g.name}
      tag={t('Test pattern')}
      tone={st.state.tone}
      state={st.state.text}
      sw={<Switch checked={on} disabled={busy} onChange={onToggle} />}
      media={
        <Still g={v} overlays={overlays} sel={sel} setSel={setSel} onChange={setOverlays}>
          {(v.format || st.st?.format) && <span className="core-fm-fmt">{v.format || st.st?.format}</span>}
        </Still>
      }
      info={st.error && <p className="core-warn core-fm-err">{st.error}</p>}
      onSave={() => onSave(v)}
      onDelete={onDelete}
      onClose={onClose}
    >
      <h3 className="core-src-h">{t('Picture')}</h3>
      <FieldGrid two>
        <Field group label={t('Pattern')} changed={ch('pattern', label(PATTERNS))}>
          <Dropdown value={v.pattern} options={PATTERNS.map(([k, label]) => ({ value: k, label: t(label) }))} onChange={(x) => set('pattern', x)} />
        </Field>
        <Field group label={t('Format')} changed={ch('format', (f) => f || t("The server's format"))}>
          <Dropdown value={v.format} options={[{ value: '', label: t("The server's format") }, ...FORMATS.map((f) => ({ value: f, label: f }))]} onChange={(x) => set('format', x)} />
        </Field>
        {v.pattern === 'solid' && (
          <Field label={t('Colour')} changed={ch('color')}>
            <input type="color" value={v.color} onChange={(e) => set('color', e.target.value)} />
          </Field>
        )}
        <div className="core-fm-full core-fm-sws">
          <Marked changed={ch('marker')}>
            <Switch checked={v.marker} onChange={(x) => set('marker', x)} label={t('Moving marker')} title={t('Moving marker (a frozen picture shows)')} />
          </Marked>
        </div>
      </FieldGrid>
      <Marked changed={ch('overlays', (o) => tn((o ?? []).length, '{n} overlay', '{n} overlays'))}>
        <OverlayList list={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />
      </Marked>
      <h3 className="core-src-h">{t('Sound')}</h3>
      <FieldGrid two>
        <Field group label={t('Signal')} changed={ch('tone', label(TONES))}>
          <Dropdown value={v.tone} options={TONES.map(([k, label]) => ({ value: k, label: t(label) }))} onChange={(x) => set('tone', x)} />
        </Field>
        <Field group label={t('Level')} changed={ch('level', (n) => `${String(n).replace('-', '−')} dBFS`)}>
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
        <Field group label={t('Channels')} changed={ch('channels')}>
          <Dropdown value={String(v.channels)} options={[2, 4, 8, 16].map((n) => ({ value: String(n), label: String(n) }))} onChange={(x) => set('channels', Number(x))} />
        </Field>
        <div className="core-fm-full core-fm-sws">
          <Marked changed={ch('channelIdent')}>
            <Switch checked={v.channelIdent} onChange={(x) => set('channelIdent', x)} label={t('Identify the channels')} title={t('Channel identification (channel n cut n times every 4 s)')} />
          </Marked>
          <Marked changed={ch('tonePerChannel')}>
            <Switch checked={v.tonePerChannel} onChange={(x) => set('tonePerChannel', x)} label={t('One frequency per channel')} title={t('One frequency per channel (channel n at n times the tone)')} />
          </Marked>
        </div>
      </FieldGrid>
    </SourceWindow>
  );
}

function Editor({ value, busy, onClose, onSave }: { value: Generator; busy: boolean; onClose: () => void; onSave: (v: Generator) => void }) {
  const [v, setV] = useState<Generator>(() => ({ ...value, overlays: overlaysOf(value) }));
  const set = <K extends keyof Generator>(k: K, x: Generator[K]) => setV({ ...v, [k]: x });
  const [sel, setSel] = useState<number | null>(null);
  const overlays = v.overlays ?? [];
  const setOverlays = (o: Overlay[]) => setV((cur) => ({ ...cur, overlays: o }));
  const forcedFormat: string | null = null;
  const forcedChannels: number | null = null;
  const valid = v.name.trim().length > 0;
  return (
    <Modal
      title={value.name ? t('Edit {name}', { name: value.name }) : t('New test pattern')}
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
            {value.name ? t('Save') : t('Create')}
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
        <Field label={t('Format')} hint={forcedFormat ? t('Set by the ST 2110 flow.') : undefined} group>
          {forcedFormat ? (
            <input value={forcedFormat} disabled />
          ) : (
            <Dropdown value={v.format} options={[{ value: '', label: t('The server\'s format') }, ...FORMATS.map((f) => ({ value: f, label: f }))]} onChange={(x) => set('format', x)} />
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
      </div>
      </div>
      <aside className="core-gen-preview" aria-label={t('Preview')}>
        <Still g={v} overlays={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />

        <OverlayList list={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />
      </aside>
      </div>
    </Modal>
  );
}

/** L'aperçu d'un réglage pas encore enregistré : une image rendue par le Core (la même que
 *  celle qui partira), refaite à chaque changement et toutes les 2 s (timecode, heure). */
function Still({ g, overlays, sel, setSel, onChange, children }: { g: Generator; overlays: Overlay[]; sel: number | null; setSel: (i: number | null) => void; onChange: (o: Overlay[]) => void; children?: React.ReactNode }) {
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
        const res = await fetch('/api/patterns/still.jpg', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' }, body });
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
      {url && children}
      <OverlayBoxes list={overlays} sel={sel} setSel={setSel} onChange={onChange} />
    </div>
  );
}

const SAMPLE: Record<Overlay['kind'], string> = { text: '', timecode: '00:00:00:00', clock: '00:00:00' };
let measurer: CanvasRenderingContext2D | null = null;
/** La largeur d'un texte (px) dans la police du générateur, pour la boîte de l'aperçu. Le timecode et
 *  l'heure sont en JetBrains Mono (chasse fixe : 0,6 em par signe), dessinée par le serveur. */
function textWidth(o: Overlay, px: number): number {
  if (o.kind !== 'text') return SAMPLE[o.kind].length * px * 0.6;
  measurer ??= document.createElement('canvas').getContext('2d');
  if (!measurer) return px * 6;
  measurer.font = `600 ${px}px Inter, system-ui, sans-serif`;
  return measurer.measureText(o.text || ' ').width;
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
