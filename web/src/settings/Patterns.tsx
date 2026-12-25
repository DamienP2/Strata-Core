// Exploitation › Mires : les mires (image, son, timecode) faites par le Core,
// des sources comme les autres (une sortie peut en prendre une). En bandeaux comme les autres pages de Flux : un clic
// ouvre sa fenêtre (SourceWindow), qui la règle directement, l'aperçu en direct suivant les réglages.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ImagePlus, Plus, Rainbow, Trash2, TvMinimal } from 'lucide-react';
import { Dropdown, Field, FieldGrid, Modal, Segmented, Switch, t, tn, toast } from '@strata/ui';
import { FlowHead, NoFlow } from './FlowHead';
import { useAsked } from './flowAsk';
import { api } from '../api';
import { friendly } from '../errors';
import { useResource } from '../resource';
import { freshIds, touchedIds, usePending } from '../changes/store';
import { Marked, windowMarks } from '../changes/Marks';
import { Preview, StreamImg } from './hardware/Inputs';
import { usePageVisible } from '../poll';
import { Plugins } from './FlowCard';
import { Band, Bands, Lane, withGone } from './FlowBand';
import { deleteFlow } from './deleteFlow';
import { refreshSources, useSource } from './SourceIdentity';
import { SourceName, SourceWindow } from './SourceWindow';


export interface Generator {
  id: string;
  name: string;
  enabled: boolean;
  format: string;
  pattern: string;
  color: string;
  /** Le fond du cadran. */
  ground: string;
  ident: string;
  burnTc: boolean;
  clock: boolean;
  marker: boolean;
  tone: string;
  level: number;
  channels: number;
  /** L'identification des canaux : le son passe d'un canal à l'autre. */
  channelIdent: boolean;
  /** Le son sur chaque canal (ms). */
  identToneMs: number;
  /** Le silence entre deux canaux (ms). */
  identGapMs: number;
  /** Les incrustations placées librement ; absentes : celles des anciens réglages. */
  overlays?: Overlay[] | null;
}

/** Une incrustation : texte (`{name}`, `{format}`), timecode maison, heure ou image (un logo) ;
 *  centrée en (x, y) (part de l'image), haute de `size` (part de la hauteur). */
export interface Overlay {
  kind: 'text' | 'timecode' | 'clock' | 'image';
  text: string;
  x: number;
  y: number;
  size: number;
  /** L'image (`image`) : son nom sur le serveur. */
  image?: string;
  /** L'image rebondit sur les bords. */
  moving?: boolean;
  /** Sa vitesse (part de la hauteur par seconde). */
  speed?: number;
}

/** Les incrustations d'un générateur : les siennes, ou celles de ses anciens réglages (comme le Core). */
function overlaysOf(g: Generator): Overlay[] {
  if (g.overlays) return g.overlays;
  const v: Overlay[] = [];
  if (g.ident) v.push({ kind: 'text', text: g.ident, x: 0.5, y: 0.5, size: 1 / 15 });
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
  ['syncdial', 'Sync dial'],
];
/** Les fonds du cadran. */
const GROUNDS = PATTERNS.filter(([k]) => k === 'smpte' || k === 'bars75').reverse();
const TONES: [string, string][] = [
  ['1k', '1 kHz'],
  ['400', '400 Hz'],
  ['pink', 'Pink noise'],
  ['silence', 'Silence'],
];
/** Le son par canal et le silence entre deux (identification des canaux). */
const IDENT_TONE = [250, 500, 1000, 2000, 3000];
const IDENT_GAP = [0, 100, 250, 500, 1000];
const ms = (n: number) => (n >= 1000 && n % 1000 === 0 ? `${n / 1000} s` : `${n} ms`);
/** La vitesse par défaut d'une image en mouvement (comme le Core). */
const SPEED = 0.25;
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

/** Mires. */
export function PatternsPage({ bare }: { bare?: boolean } = {}) {
  // La mire ouverte, par son id (la liste est relue toutes les 2 s), et la nouvelle.
  const [opened, setOpened] = useState<string | null>(null);
  const [editing, setEditing] = useState<Generator | null>(null);
  // Relue aussitôt quand une mire change ailleurs, et toutes les 2 s (leur état) ; sans liste ni
  // fenêtre, rien à lire.
  const res = useResource<View>(bare && !opened && !editing ? null : '/api/patterns', 'patterns', { ms: 2000 });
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
  const saving = false;
  // Les interrupteurs en cours d'envoi : montrés tout de suite dans leur nouvel état.
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const toggle = async (id: string, on: boolean) => {
    // Pas encore enregistrée : rien à basculer.
    if (!server?.generators.some((x) => x.id === id)) return;
    setPending((p) => ({ ...p, [id]: on }));
    try {
      // Forcé : le garde-fou n'est que dans la liste (setEnabled), pas ici.
      await api('PUT', '/api/sources/enabled', { key: `pattern/${id}`, enabled: on, force: true });
      await res.reload().catch(() => {});
      void refreshSources();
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
  const remove = async (id: string) => {
    const ok = await deleteFlow(`s:pattern/${id}`);
    if (ok) setOpened(null);
    return ok;
  };
  const restore = (id: string) =>
    d.edit((x) => {
      const back = server?.generators.find((g) => g.id === id);
      if (back && !x.generators.some((g) => g.id === id)) x.generators.push(structuredClone(back));
    });
  const open = gens.find((x) => x.id === opened);
  const fresh: Generator = { id: '', name: '', enabled: false, format: '', pattern: 'bars75', color: '#336699', ground: 'smpte', ident: '', burnTc: true, clock: false, marker: true, tone: '1k', level: -18, channels: 8, channelIdent: false, identToneMs: 1000, identGapMs: 250 };
  // Mires : une mire à ouvrir, ou une nouvelle, demandée par la liste.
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

function PatternBand({ g, dirty, fresh, gone, on, busy, onToggle, onOpen, onDelete, onRestore }: { g: Gen; dirty?: boolean; fresh?: boolean; gone: boolean; on: boolean; busy: boolean; onToggle: (on: boolean) => void; onOpen: () => void; onDelete: () => Promise<unknown> | void; onRestore: () => void }) {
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
function PatternWindow({ g, base, on, busy, onToggle, onClose, onSave, onDelete }: { g: Gen; base?: Generator; on: boolean; busy: boolean; onToggle: (on: boolean) => void; onClose: () => void; onSave: (v: Generator) => Promise<boolean>; onDelete: () => Promise<unknown> | void }) {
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
        {v.pattern === 'syncdial' && (
          <Field group label={t('Background')} changed={ch('ground', label(GROUNDS))}>
            <Dropdown value={v.ground} options={GROUNDS.map(([k, label]) => ({ value: k, label: t(label) }))} onChange={(x) => set('ground', x)} />
          </Field>
        )}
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
        {v.pattern !== 'syncdial' && (
          <div className="core-fm-full core-fm-sws">
            <Marked changed={ch('channelIdent')}>
              <Switch checked={v.channelIdent} onChange={(x) => set('channelIdent', x)} label={t('Identify the channels')} title={t('Channel identification (the tone goes from one channel to the next)')} />
            </Marked>
          </div>
        )}
        {v.pattern !== 'syncdial' && v.channelIdent && (
          <>
            <Field group label={t('Tone per channel')} changed={ch('identToneMs', ms)}>
              <Dropdown value={String(v.identToneMs)} options={IDENT_TONE.map((n) => ({ value: String(n), label: ms(n) }))} onChange={(x) => set('identToneMs', Number(x))} />
            </Field>
            <Field group label={t('Silence between channels')} changed={ch('identGapMs', (n) => (n ? ms(n) : t('None')))}>
              <Dropdown value={String(v.identGapMs)} options={IDENT_GAP.map((n) => ({ value: String(n), label: n ? ms(n) : t('None') }))} onChange={(x) => set('identGapMs', Number(x))} />
            </Field>
          </>
        )}
      </FieldGrid>
    </SourceWindow>
  );
}

function Editor({ value, busy, onClose, onSave }: { value: Generator; busy: boolean; onClose: () => void; onSave: (v: Generator) => void }) {
  const [v, setV] = useState<Generator>(() => ({ ...value, overlays: overlaysOf(value) }));
  const set = <K extends keyof Generator>(k: K, x: Generator[K]) => setV((cur) => ({ ...cur, [k]: x }));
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
      {v.pattern === 'syncdial' && (
        <Field label={t('Background')} group>
          <Dropdown value={v.ground} options={GROUNDS.map(([k, label]) => ({ value: k, label: t(label) }))} onChange={(x) => set('ground', x)} />
        </Field>
      )}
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
      {v.pattern !== 'syncdial' && (
        <div className="core-switches">
          <Switch checked={v.channelIdent} onChange={(x) => set('channelIdent', x)} label={t('Identify the channels')} title={t('Channel identification (the tone goes from one channel to the next)')} />
        </div>
      )}
      {v.pattern !== 'syncdial' && v.channelIdent && (
        <FieldGrid two>
          <Field label={t('Tone per channel')} group>
            <Dropdown value={String(v.identToneMs)} options={IDENT_TONE.map((n) => ({ value: String(n), label: ms(n) }))} onChange={(x) => set('identToneMs', Number(x))} />
          </Field>
          <Field label={t('Silence between channels')} group>
            <Dropdown value={String(v.identGapMs)} options={IDENT_GAP.map((n) => ({ value: String(n), label: n ? ms(n) : t('None') }))} onChange={(x) => set('identGapMs', Number(x))} />
          </Field>
        </FieldGrid>
      )}
      </div>
      <aside className="core-gen-preview" aria-label={t('Preview')}>
        <Still g={v} overlays={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />

        <OverlayList list={overlays} sel={sel} setSel={setSel} onChange={setOverlays} />
      </aside>
      </div>
    </Modal>
  );
}

/** Une clé d'aperçu, propre à cette fenêtre. */
const draftKey = () => `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;

/** L'aperçu en direct d'un réglage pas encore enregistré : le Core peint la mire avec ces réglages
 *  (la même que celle qui partira, en plus petit) et l'envoie en MJPEG. Les réglages lui sont posés
 *  à mesure qu'ils changent (un envoi à la fois, toujours le dernier) : un déplacement s'y voit
 *  aussitôt. */
function Still({ g, overlays, sel, setSel, onChange, children }: { g: Generator; overlays: Overlay[]; sel: number | null; setSel: (i: number | null) => void; onChange: (o: Overlay[]) => void; children?: React.ReactNode }) {
  const key = useMemo(draftKey, []);
  const body = JSON.stringify(g);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [again, setAgain] = useState(0);
  const visible = usePageVisible();
  const latest = useRef(body);
  latest.current = body;
  const sent = useRef<string | null>(null);
  const busy = useRef(false);
  const push = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    try {
      while (sent.current !== latest.current) {
        const b = latest.current;
        sent.current = b;
        try {
          const res = await fetch(`/api/patterns/draft/${key}`, { method: 'PUT', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' }, body: b });
          if (!res.ok) throw new Error(await res.text());
          setError(null);
          setReady(true);
        } catch (e) {
          setError(friendly(e));
        }
      }
    } finally {
      busy.current = false;
    }
  }, [key]);
  useEffect(() => void push(), [body, push]);
  // Reposé de temps en temps : le Core oublie un aperçu laissé 30 s sans nouvelles.
  useEffect(() => {
    const id = setInterval(() => {
      sent.current = null;
      void push();
    }, 15000);
    return () => clearInterval(id);
  }, [push]);
  useEffect(() => () => void fetch(`/api/patterns/draft/${key}`, { method: 'DELETE', credentials: 'same-origin', keepalive: true }).catch(() => {}), [key]);
  const src = ready && visible ? `/api/patterns/draft/${key}/live?n=${again}` : null;
  const later = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(later.current), []);
  const retry = () => {
    clearTimeout(later.current);
    later.current = setTimeout(() => {
      sent.current = null;
      void push().then(() => setAgain((n) => n + 1));
    }, 1000);
  };
  return (
    <div className="core-gen-still">
      {src ? <StreamImg key={src} src={src} onError={retry} /> : <span className="st-muted">{error ?? t('Loading…')}</span>}
      {src && children}
      <OverlayBoxes list={overlays} sel={sel} setSel={setSel} onChange={onChange} />
    </div>
  );
}

const SAMPLE: Record<Overlay['kind'], string> = { text: '', timecode: '00:00:00:00', clock: '00:00:00', image: '' };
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

const imageUrl = (name: string) => `/api/patterns/images/${encodeURIComponent(name)}`;
const aspectCache: Record<string, number> = {};

/** La proportion (largeur / hauteur) des images des incrustations, lue une fois. */
function useAspects(list: Overlay[]): Record<string, number> {
  const [, setN] = useState(0);
  const names = list.filter((o) => o.kind === 'image' && o.image).map((o) => o.image!);
  useEffect(() => {
    for (const name of names) {
      if (name in aspectCache) continue;
      aspectCache[name] = 1;
      const im = new Image();
      im.onload = () => {
        aspectCache[name] = im.naturalWidth / Math.max(1, im.naturalHeight);
        setN((n) => n + 1);
      };
      im.src = imageUrl(name);
    }
  }, [names.join('|')]); // eslint-disable-line react-hooks/exhaustive-deps
  return aspectCache;
}

/** Une image choisie (PNG, JPG, SVG, WebP…) mise en PNG (1920 pixels de côté au plus, transparence
 *  gardée), puis envoyée au Core. Rend son nom et sa proportion. */
async function uploadImage(file: File): Promise<{ image: string; aspect: number }> {
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise<HTMLImageElement>((ok, ko) => {
      const i = new Image();
      i.onload = () => ok(i);
      i.onerror = () => ko(new Error(t('This file is not an image.')));
      i.src = url;
    });
    const w = img.naturalWidth || 512;
    const h = img.naturalHeight || 512;
    const k = Math.min(1, 1920 / Math.max(w, h));
    const c = document.createElement('canvas');
    c.width = Math.max(1, Math.round(w * k));
    c.height = Math.max(1, Math.round(h * k));
    c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height);
    const blob = await new Promise<Blob>((ok, ko) => c.toBlob((b) => (b ? ok(b) : ko(new Error(t('This file is not an image.')))), 'image/png'));
    const res = await fetch('/api/patterns/images', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'image/png' }, body: blob });
    if (!res.ok) throw new Error(await res.text());
    const r = (await res.json()) as { image: string; width: number; height: number };
    aspectCache[r.image] = r.width / Math.max(1, r.height);
    return { image: r.image, aspect: aspectCache[r.image] };
  } finally {
    URL.revokeObjectURL(url);
  }
}

/** Les incrustations sur l'aperçu : on les déplace en les tirant, on les agrandit par leur coin. */
function OverlayBoxes({ list, sel, setSel, onChange }: { list: Overlay[]; sel: number | null; setSel: (i: number | null) => void; onChange: (o: Overlay[]) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const aspects = useAspects(list);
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
    const [lo, hi] = o0.kind === 'image' ? [0.02, 1] : [0.015, 0.3];
    // Chaque mouvement change le réglage : l'aperçu en direct le suit aussitôt.
    const move = (ev: PointerEvent) => {
      const dx = (ev.clientX - x0) / Math.max(1, size.w);
      const dy = (ev.clientY - y0) / Math.max(1, size.h);
      const cur = resize ? { ...o0, size: Math.min(hi, Math.max(lo, o0.size + dy)) } : { ...o0, x: Math.min(1, Math.max(0, o0.x + dx)), y: Math.min(1, Math.max(0, o0.y + dy)) };
      onChange(list.map((x, k) => (k === i ? cur : x)));
    };
    const up = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', up);
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', up);
  };
  return (
    <div ref={box} className="core-gen-boxes" onPointerDown={() => setSel(null)}>
      {size.h > 0 &&
        list.map((o, i) => {
          const px = o.size * size.h;
          const image = o.kind === 'image';
          const w = image ? px * (aspects[o.image ?? ''] ?? 1) : textWidth(o, px) + px * 0.67;
          const h = image ? px : px * 1.24;
          // Une image reste dans le cadre (comme le Core la pose).
          const left = image ? Math.min(Math.max(0, o.x * size.w - w / 2), Math.max(0, size.w - w)) : o.x * size.w - w / 2;
          const top = image ? Math.min(Math.max(0, o.y * size.h - h / 2), Math.max(0, size.h - h)) : o.y * size.h - px * 0.62;
          return (
            <div
              key={i}
              className={`core-gen-box${sel === i ? ' on' : ''}`}
              style={{ left, top, width: w, height: h }}
              title={o.kind === 'text' ? o.text : o.kind === 'timecode' ? t('House timecode') : o.kind === 'clock' ? t('Server time') : t('Image')}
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
  const KIND: Record<Overlay['kind'], string> = { text: t('Text'), timecode: t('Timecode'), clock: t('Time'), image: t('Image') };
  const [sending, setSending] = useState(false);
  const pick = async (f: File | undefined) => {
    if (!f) return;
    setSending(true);
    try {
      const { image } = await uploadImage(f);
      add({ kind: 'image', text: '', image, x: 0.85, y: 0.15, size: 0.15, moving: false, speed: SPEED });
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSending(false);
    }
  };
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
        <label className="st-btn small" aria-disabled={list.length >= 12 || sending}>
          <ImagePlus size={13} /> {t('Image')}
          <input type="file" accept="image/png,image/jpeg,image/webp,image/svg+xml,image/gif" hidden disabled={list.length >= 12 || sending} onChange={(e) => {
            void pick(e.target.files?.[0]);
            e.target.value = '';
          }} />
        </label>
      </div>
      {list.length === 0 && <p className="st-muted">{t('No overlay.')}</p>}
      {list.map((o, i) => (
        <div key={i} className={`core-gen-ovrow${sel === i ? ' on' : ''}`} onFocus={() => setSel(i)} onClick={() => setSel(i)}>
          <span className="core-gen-ovkind">{KIND[o.kind]}</span>
          {o.kind === 'text' ? (
            <input value={o.text} maxLength={80} placeholder="{name} · {format}" onChange={(e) => put(i, { text: e.target.value })} aria-label={t('Text')} />
          ) : o.kind === 'image' ? (
            <span className="core-gen-ovimg core-grow">
              {o.image && <img src={imageUrl(o.image)} alt="" />}
              <Switch checked={!!o.moving} onChange={(x) => put(i, { moving: x, speed: o.speed || SPEED })} label={t('Moving')} />
              {o.moving && <input type="range" min={2} max={200} step={1} value={Math.round((o.speed || SPEED) * 100)} onChange={(e) => put(i, { speed: Number(e.target.value) / 100 })} aria-label={t('Speed')} title={t('Speed')} />}
            </span>
          ) : (
            <span className="st-muted core-grow">{o.kind === 'timecode' ? t('House timecode') : t('Server time')}</span>
          )}
          {o.kind === 'image' ? (
            <input type="range" min={2} max={100} step={1} value={Math.round(o.size * 100)} onChange={(e) => put(i, { size: Number(e.target.value) / 100 })} aria-label={t('Size')} title={t('Size')} />
          ) : (
            <input type="range" min={1.5} max={30} step={0.5} value={Math.round(o.size * 200) / 2} onChange={(e) => put(i, { size: Number(e.target.value) / 100 })} aria-label={t('Size')} title={t('Size')} />
          )}
          <button type="button" className="st-icon-btn ghost" title={t('Remove')} onClick={() => onChange(list.filter((_, k) => k !== i))}>
            <Trash2 size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
