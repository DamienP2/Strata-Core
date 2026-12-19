// Le routage source → destination : il ne se fait que dans Flux › Gestion des flux › Sorties (une
// sortie du serveur ou une entrée d'un plugin, onglet « Plugins »), par un seul menu de source
// (`SourcePick`) : la recherche, les sources par type (2110, SDI, NDI, IP, Mires, Plugins), chacune
// avec son logo, sa pastille et le nombre de destinations qui la reçoivent déjà (survol : leurs
// noms) ; « — » la retire. Remplacer la source d'une destination déjà alimentée le demande d'abord.
// Tout passe par les changements en attente (`routes`, routes.ts) et « Enregistrer » en haut.
// Ailleurs (la fenêtre d'un flux, Réglages › le plugin › Flux), la source se lit et mène à la ligne
// de la destination (`goToDest`).
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { create } from 'zustand';
import { ArrowUpRight, Check, ChevronDown, Search } from 'lucide-react';
import { confirmDialog, t } from '@strata/ui';
import { api } from '../api';
import { applyEdits, recordEdits, type Edit } from '../edits';
import { plainName } from '../icons';
import { useRepeat } from '../poll';
import { navigate } from '../router';
import { editsOf, setEdits, usePending, usePendingStore } from '../changes/store';
import type { Line } from '../changes/describe';
import { PluginIcon, loadDests, useDests, useDestsLoaded, useDestSources, usePluginChannels, usePlugins, type DestInfo, type PluginChannel, type PluginInfo, type SourceChoice } from './hardware/Dest';
import { SourceLogo, useSources, type SourceInfo } from './SourceIdentity';
import { destPath } from './manage';
import { channelValue, inputId, isInput, parseChannel, plan, routesDoc, sourceOf, sourceValue, type InputSource, type PluginInput, type RoutesDoc } from './routes';

// ---------- Les entrées des plugins ----------

interface InputsView {
  inputs: PluginInput[];
  sources: InputSource[];
}

const useInputs = create<{ view: InputsView | null }>(() => ({ view: null }));

export async function loadPluginInputs() {
  try {
    useInputs.setState({ view: await api<InputsView>('GET', '/api/destinations/inputs') });
  } catch {
    // Relu au prochain tour.
  }
}

/** Relit les entrées des plugins tant que la page est ouverte. */
export function usePluginInputsPoll() {
  useRepeat('plugin-inputs', 2000, () => loadPluginInputs(), { now: true });
}

const NO_INPUTS: PluginInput[] = [];
const NO_ISOURCES: InputSource[] = [];
export const usePluginInputs = () => useInputs((s) => s.view?.inputs ?? NO_INPUTS);
export const useInputSources = () => useInputs((s) => s.view?.sources ?? NO_ISOURCES);

// ---------- Le document en attente ----------

const KIND = 'routes';
/** La page de ses changements (le récapitulatif, les nombres des onglets et du menu). */
const PAGE = '/reglages/flux/gestion/sorties';

/** Le nom lisible de chaque valeur : les sources, les canaux des plugins. */
function labelsOf(sources: SourceChoice[], isources: InputSource[], channels: PluginChannel[], plugins: PluginInfo[]): Record<string, string> {
  const out: Record<string, string> = {};
  const app = (id: string) => plainName(plugins.find((p) => p.id === id)?.name ?? id);
  for (const s of isources) out[sourceValue(s.key)] = s.label;
  for (const s of sources) out[sourceValue(s.flow)] = s.label;
  for (const p of plugins) out[channelValue(p.id, '')] = app(p.id);
  for (const c of channels) if (c.id) out[channelValue(c.plugin, c.id)] = `${app(c.plugin)} · ${c.name || c.id}`;
  return out;
}

function docOf(dests: DestInfo[], inputs: PluginInput[], sources: SourceChoice[], isources: InputSource[], channels: PluginChannel[], plugins: PluginInfo[]): RoutesDoc {
  return routesDoc(dests, inputs, labelsOf(sources, isources, channels, plugins), (id) => plainName(plugins.find((p) => p.id === id)?.name ?? id));
}

/** Le document lu sur le serveur (avant d'enregistrer). */
export async function readRoutes(): Promise<RoutesDoc> {
  const [d, i] = await Promise.all([
    api<{ destinations: DestInfo[]; plugins: PluginInfo[]; channels: PluginChannel[]; sources: SourceChoice[] }>('GET', '/api/destinations'),
    api<InputsView>('GET', '/api/destinations/inputs'),
  ]);
  return docOf(d.destinations, i.inputs, d.sources, i.sources, d.channels, d.plugins);
}

/** Enregistre : ce qui change, dans l'ordre (routes.ts). */
export async function writeRoutes(was: RoutesDoc, now: RoutesDoc) {
  try {
    for (const c of plan(was.to, now.to)) await api(c.method, c.path, c.body);
  } finally {
    await Promise.all([loadDests(), loadPluginInputs()]);
  }
}

/** Ses lignes dans le récapitulatif : la destination, et ses sources avant et après. */
export function routeLines(edits: Edit[], docs: RoutesDoc[]): Line[] {
  const find = (pick: (d: RoutesDoc) => string | undefined) => docs.map(pick).find(Boolean);
  const label = (v: unknown) => (typeof v === 'string' && v ? (find((d) => d.labels?.[v]) ?? (sourceOf(v) || v)) : '—');
  return edits.map((e, index) => {
    const id = String(e.path[1] ?? '');
    return { index, where: [find((d) => d.names?.[id]) ?? id], from: label(e.base), to: label(e.value), what: 'set' as const };
  });
}

/** Le routage, le serveur et les changements en attente par-dessus. */
export function useRoutes() {
  const dests = useDests();
  const loaded = useDestsLoaded();
  const inputs = useInputs((s) => s.view);
  const sources = useDestSources();
  const channels = usePluginChannels();
  const plugins = usePlugins();
  const server = useMemo(
    () => (loaded && inputs ? docOf(dests, inputs.inputs, sources, inputs.sources, channels, plugins) : null),
    [loaded, inputs, dests, sources, channels, plugins],
  );
  const p = usePending<RoutesDoc>(KIND, '', server);
  const to = p.view?.to ?? {};
  return {
    ready: !!server,
    to,
    saved: server?.to ?? {},
    names: server?.names ?? {},
    labels: server?.labels ?? {},
    /** Ce qui alimente une destination (en attente compris). */
    of: (id: string) => to[id] ?? '',
    /** Change ce qui l'alimente, en attente. */
    set: (id: string, v: string) => {
      if (!server) return;
      const es = editsOf(KIND, '');
      const cur = applyEdits(server, es);
      const next = structuredClone(cur);
      next.to[id] = v;
      setEdits(KIND, '', recordEdits(server, es, cur, next), { page: PAGE });
    },
  };
}

export type Routes = ReturnType<typeof useRoutes>;

/** Ce qui alimente une destination (en attente compris), sans tout relire : pour les autres pages. */
export function useRouteOf(id: string, server: string): string {
  const e = usePendingStore((s) => s.list.find((c) => c.kind === KIND)?.edits.find((x) => x.path[1] === id));
  return e ? String(e.value ?? '') : server;
}

const NO_EDITS: Edit[] = [];

/** Les routes changées en attente : destination → ce qui l'alimentera. */
export function useRouteEdits(): Record<string, string> {
  const edits = usePendingStore((s) => s.list.find((c) => c.kind === KIND)?.edits) ?? NO_EDITS;
  return useMemo(() => Object.fromEntries(edits.map((e) => [String(e.path[1]), String(e.value ?? '')])), [edits]);
}

/**
 * Change la source de `id` en `v` : remplacer celle d'une destination déjà alimentée le demande
 * d'abord ; « — » ou une destination libre : aussitôt.
 */
export async function route(r: Routes, id: string, v: string, name: (v: string) => string) {
  const was = r.of(id);
  if (was === v) return;
  if (was && v) {
    const dest = r.names[id] ?? id;
    const ok = await confirmDialog({
      title: t('{dest} already receives {source}', { dest, source: name(was) }),
      message: t('Replace with {source}?', { source: name(v) }),
      confirm: t('Replace'),
      cancel: t('Cancel'),
    });
    if (!ok) return;
  }
  r.set(id, v);
}

// ---------- La ligne d'une destination ----------

export const useFlash = create<{ id: string | null }>(() => ({ id: null }));

/** Va à la ligne d'une destination dans Gestion des flux › Sorties, un instant éclairée. */
export function goToDest(id: string) {
  useFlash.setState({ id });
  const to = destPath(id);
  if (location.pathname + location.hash !== to) navigate(to);
}

/** La ligne visée (le lien suivi, ou l'adresse) : au milieu, un instant éclairée. */
export function useFlashRow(ready: boolean): string | null {
  const id = useFlash((s) => s.id);
  useEffect(() => {
    const h = location.hash.slice(1);
    if (!id && h) {
      try {
        useFlash.setState({ id: decodeURIComponent(h) });
      } catch {
        /* une adresse abîmée : rien */
      }
    }
  }, [id]);
  useEffect(() => {
    if (!id || !ready) return;
    const row = document.getElementById(`row-${id}`);
    if (!row) return;
    row.scrollIntoView({ block: 'center' });
    const timer = setTimeout(() => {
      useFlash.setState({ id: null });
      if (location.hash) history.replaceState(null, '', location.pathname);
    }, 1600);
    return () => clearTimeout(timer);
  }, [id, ready]);
  return id;
}

// ---------- Les sources ----------

/** Une entrée du serveur, comme `/api/sources/inputs` la donne (ce qu'il en faut ici). */
export interface CoreInput {
  key: string;
  kind: string;
  label: string;
  state: string;
  feed: string | null;
  preview: string;
}

/** Une source du menu : une entrée du serveur, un flux écrit par un plugin, ou un canal d'un plugin. */
export interface Src {
  id: string;
  label: string;
  group: string;
  on: boolean;
  icon: ReactNode;
  /** Ce qu'une sortie envoie pour l'envoyer ; absent : pas vers une sortie. */
  feed?: string;
  /** Sa clé, pour une entrée d'un plugin ; absente : pas vers une entrée. */
  key?: string;
  input?: InputSource;
  channel?: PluginChannel;
  /** Le plugin qui l'écrit (un canal, un flux à lui). */
  plugin?: string;
  preview?: string;
}

const GROUPS = ['2110', 'SDI', 'NDI', 'IP', 'mire', 'plugin'];
const GROUP_OF: Record<string, string> = { '2110': '2110', audio: '2110', sdi: 'SDI', ndi: 'NDI', ip: 'IP', stream: 'IP', mire: 'mire', pattern: 'mire', mxl: 'plugin', app: 'plugin' };
const groupLabel = (g: string) => (g === 'mire' ? t('Test patterns') : g === 'plugin' ? t('Plugins') : g);

/** Le logo d'une source : le sien (ou ses initiales), celui du plugin pour ce qu'un plugin écrit. */
export function SrcIcon({ label, logo, plugin, size = 16 }: { label: string; logo?: string; plugin?: PluginInfo; size?: number }) {
  if (plugin) return <PluginIcon icon={plugin.icon} size={size - 2} />;
  return <SourceLogo s={{ label, logo }} size={size} />;
}

/** Le plugin qui écrit un flux (`<plugin>/…`). */
const writer = (flow: string | null | undefined, plugins: PluginInfo[]) => plugins.find((p) => !!flow && flow.startsWith(`${p.id}/`));

/** Toutes les sources du menu, dans l'ordre des groupes. */
export function useCatalog(core: CoreInput[] | undefined): Src[] {
  const isources = useInputSources();
  const channels = usePluginChannels();
  const plugins = usePlugins();
  const logos = useSources();
  return useMemo(() => {
    const logo = (key: string) => logos?.find((s: SourceInfo) => s.key === key)?.logo;
    const app = (id: string) => plainName(plugins.find((p) => p.id === id)?.name ?? id);
    const list: Src[] = [];
    for (const i of core ?? []) {
      const input = isources.find((s) => s.key === i.key);
      list.push({
        id: `k:${i.key}`,
        label: i.label,
        group: GROUP_OF[i.kind] ?? i.kind,
        on: i.state === 'ok' || i.state === 'on',
        icon: <SrcIcon label={i.label} logo={logo(i.key)} />,
        feed: i.feed ?? undefined,
        key: input ? i.key : undefined,
        input,
        preview: i.preview,
      });
    }
    // Ce que les plugins écrivent (et le reste des sources actives) : vers les entrées des plugins.
    for (const s of isources) {
      if (list.some((x) => x.key === s.key) || (core ?? []).some((x) => x.key === s.key)) continue;
      const by = writer(s.flow, plugins);
      list.push({
        id: `k:${s.key}`,
        label: s.label,
        group: by ? 'plugin' : (GROUP_OF[s.kind] ?? 'plugin'),
        on: true,
        icon: <SrcIcon label={s.label} logo={logo(s.key)} plugin={by} />,
        key: s.key,
        input: s,
        plugin: by?.id,
      });
    }
    // Les canaux des plugins : vers les sorties.
    for (const c of channels) {
      const p = plugins.find((x) => x.id === c.plugin);
      if (!p) continue;
      const label = c.id ? `${app(c.plugin)} · ${c.name || c.id}` : app(c.plugin);
      list.push({ id: channelValue(c.plugin, c.id), label, group: 'plugin', on: true, icon: <SrcIcon label={label} plugin={p} />, channel: c, plugin: c.plugin });
    }
    return list
      .map((s, i) => ({ s, i }))
      .sort((a, b) => GROUPS.indexOf(a.s.group) - GROUPS.indexOf(b.s.group) || a.i - b.i)
      .map((x) => x.s);
  }, [core, isources, channels, plugins, logos]);
}

/** La valeur d'une source pour une destination ; null : elle n'y va pas. */
export function valueFor(s: Src, dest: string): string | null {
  if (s.channel) return isInput(dest) ? null : channelValue(s.channel.plugin, s.channel.id);
  if (isInput(dest)) return s.key ? sourceValue(s.key) : null;
  return s.feed ? sourceValue(s.feed) : null;
}

/** La source d'une valeur, pour une destination. */
export const srcOf = (cat: Src[], dest: string, v: string) => (v ? cat.find((s) => valueFor(s, dest) === v) : undefined);

/** Les destinations qui reçoivent une source (sauf `but`). */
export const usersOf = (r: Routes, s: Src, but?: string) => Object.keys(r.to).filter((id) => id !== but && !!r.to[id] && valueFor(s, id) === r.to[id]);

/** Comme le Core (`inputs::fits`) : ce qu'une entrée d'un plugin prend. */
export function fits(i: PluginInput, s: InputSource) {
  const kinds = (i.kinds ?? []).map((k) => k.trim().toLowerCase());
  const kind = !kinds.length || (kinds.includes('video') && s.video) || (kinds.includes('audio') && s.audio);
  return kind && (!i.relay || s.relay) && !(s.flow ?? '').startsWith(`${i.plugin}/`);
}

/** Une source peut-elle aller à cette destination ? (`out` : la sortie, `inp` : l'entrée.) */
export function goesTo(s: Src, dest: string, out?: DestInfo, inp?: PluginInput): boolean {
  if (isInput(dest)) return !!inp && !!s.input && !!s.key && fits(inp, s.input);
  if (s.channel) return !!out && out.fit.includes(s.channel.plugin);
  return !!s.feed && !!out;
}

// ---------- Le menu ----------

/** Un choix du menu : une source (son logo, sa pastille), une destination, ou « — ». */
export interface Pick {
  key: string;
  label: string;
  group: string;
  icon?: ReactNode;
  /** Sa pastille : en marche ou non (absente : pas de pastille). */
  live?: boolean;
  note?: string;
  /** Au survol de la note. */
  tip?: string;
  disabled?: boolean;
  on?: boolean;
  run: () => void;
}

/** Le bouton et sa liste (avec une recherche : `placeholder`, une source par défaut). */
export function SourceMenu({ label, free, picks, disabled, placeholder, className, title }: {
  label: ReactNode;
  free: boolean;
  picks: Pick[];
  disabled?: boolean;
  placeholder?: string;
  className?: string;
  title?: string;
}) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const [place, setPlace] = useState<{ left: number; top?: number; bottom?: number } | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const show = () => {
    const r = btn.current?.getBoundingClientRect();
    if (!r) return;
    const up = innerHeight - r.bottom < 390 && r.top > innerHeight - r.bottom;
    setPlace(up ? { left: r.left, bottom: innerHeight - r.top + 4 } : { left: r.left, top: r.bottom + 4 });
    setQ('');
    setOpen(true);
  };
  useLayoutEffect(() => {
    if (!open || !list.current || !place) return;
    const r = list.current.getBoundingClientRect();
    if (r.right > innerWidth - 8) setPlace({ ...place, left: Math.max(8, innerWidth - 8 - r.width) });
  }, [open, place]);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => {
      const n = e.target as Node;
      if (!list.current?.contains(n) && !btn.current?.contains(n)) setOpen(false);
    };
    const key = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    const resize = () => setOpen(false);
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', key);
    addEventListener('resize', resize);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('keydown', key);
      removeEventListener('resize', resize);
    };
  }, [open]);
  const words = q.trim().toLowerCase();
  const shown = picks.filter((p) => !words || `${p.label} ${p.note ?? ''} ${p.group}`.toLowerCase().includes(words));
  const pick = (p: Pick) => {
    if (p.disabled) return;
    setOpen(false);
    if (!p.on) p.run();
  };
  let last = '';
  return (
    <>
      <button ref={btn} type="button" disabled={disabled} title={title} aria-label={title} className={`st-dd-btn${free ? ' free' : ''}${open ? ' open' : ''}${className ? ` ${className}` : ''}`} aria-haspopup="listbox" aria-expanded={open} onClick={() => (open ? setOpen(false) : show())}>
        <span className="st-dd-label">{label}</span>
        <ChevronDown size={12} />
      </button>
      {open &&
        place &&
        createPortal(
          <div ref={list} className="st-dd-list core-so-list" role="listbox" style={place}>
            <label className="core-so-q">
              <Search size={14} />
              <input
                autoFocus
                placeholder={placeholder ?? t('Source')}
                value={q}
                onChange={(e) => setQ(e.target.value)}
                onKeyDown={(e) => {
                  const first = shown.find((p) => !p.disabled);
                  if (e.key === 'Enter' && first) pick(first);
                }}
              />
            </label>
            <div className="core-so-opts">
              {shown.length ? (
                shown.map((p) => {
                  const head = p.group !== last;
                  last = p.group;
                  return [
                    head && p.group && (
                      <div key={`g-${p.group}`} className="st-dd-group">
                        {p.group}
                      </div>
                    ),
                    <div key={p.key || '-'} role="option" aria-selected={!!p.on} aria-disabled={p.disabled} className={`st-dd-opt${p.on ? ' on' : ''}${p.disabled ? ' off' : ''}`} onClick={() => pick(p)}>
                      <span className="st-dd-check">{p.on && <Check size={13} />}</span>
                      {p.icon && <span className="st-dd-icon">{p.icon}</span>}
                      <span className="st-dd-text">{p.label}</span>
                      {p.live !== undefined && <span className={`st-dot${p.live ? ' ok' : ''}`} />}
                      {p.note && (
                        <span className="st-dd-note" data-tip={p.tip}>
                          {p.note}
                        </span>
                      )}
                    </div>,
                  ];
                })
              ) : (
                <div className="core-so-none">—</div>
              )}
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}

/** Le logo, le nom et la pastille d'une source (le bouton du menu, un lien en lecture). */
export function SrcLabel({ s, text }: { s?: Src; text?: string }) {
  return (
    <span className="core-src-lbl">
      {s?.icon ?? <SrcIcon label={text ?? ''} />}
      <span>{s?.label ?? text}</span>
      {s && <span className={`st-dot${s.on ? ' ok' : ''}`} />}
    </span>
  );
}

/**
 * Le menu de source d'une destination, le seul endroit où elle se choisit : la source dedans
 * (logo, nom, pastille), changée ou retirée (« — ») par lui. `out` : la sortie ; `inp` : l'entrée.
 */
export function SourcePick({ r, cat, id, out, inp, disabled }: { r: Routes; cat: Src[]; id: string; out?: DestInfo; inp?: PluginInput; disabled?: boolean }) {
  const v = r.of(id);
  const cur = srcOf(cat, id, v);
  const name = (x: string) => srcOf(cat, id, x)?.label ?? r.labels[x] ?? (sourceOf(x) || x);
  const set = (x: string) => void route(r, id, x, name);
  const picks: Pick[] = [{ key: '', label: '—', group: '', on: !v, run: () => set('') }];
  if (v && !cur) picks.push({ key: v, label: name(v), group: '', on: true, run: () => undefined });
  for (const s of cat) {
    if (!goesTo(s, id, out, inp)) continue;
    const x = valueFor(s, id)!;
    const users = usersOf(r, s, id);
    // Un canal qui ne prend qu'une sortie, déjà pris ailleurs : la libérer d'abord.
    const full = !!s.channel && !s.channel.many && users.length > 0;
    picks.push({
      key: s.id,
      label: s.label,
      group: groupLabel(s.group),
      icon: s.icon,
      live: s.on,
      note: users.length ? String(users.length) : undefined,
      tip: users.length ? users.map((u) => r.names[u] ?? u).join(', ') : undefined,
      disabled: full,
      on: x === v,
      run: () => set(x),
    });
  }
  return <SourceMenu label={v ? <SrcLabel s={cur} text={name(v)} /> : t('Free')} free={!v} picks={picks} disabled={disabled} />;
}

// ---------- En lecture, ailleurs ----------

/** Le nom et le logo d'une valeur, sans le catalogue (les autres pages). */
export function useValueLabel(v: string): { text: string; icon: ReactNode } {
  const sources = useDestSources();
  const isources = useInputSources();
  const plugins = usePlugins();
  const channels = usePluginChannels();
  const logos = useSources();
  if (!v) return { text: '—', icon: null };
  const c = parseChannel(v);
  if (c) {
    const p = plugins.find((x) => x.id === c.plugin);
    const ch = channels.find((x) => x.plugin === c.plugin && x.id === c.channel);
    const app = plainName(p?.name ?? c.plugin);
    const text = c.channel ? `${app} · ${ch?.name || c.channel}` : app;
    return { text, icon: <PluginIcon icon={p?.icon} size={14} /> };
  }
  const x = sourceOf(v);
  const known = logos?.find((s) => s.key === x || (s as SourceInfo & { video?: string | null }).video === x);
  const text = known?.label ?? isources.find((s) => s.key === x)?.label ?? sources.find((s) => s.flow === x)?.label ?? x;
  const by = writer(x, plugins);
  return { text, icon: <SrcIcon label={text} logo={known?.logo} plugin={by} /> };
}

/** Un lien en lecture vers la ligne d'une destination (comme le plugin d'une sortie, `core-so-plug`). */
export function RouteLink({ dest, v, extra }: { dest: string; v: string; extra?: ReactNode }) {
  const l = useValueLabel(v);
  const to = destPath(dest);
  return (
    <a className="core-so-plug" href={to} onClick={(e) => (e.preventDefault(), goToDest(dest))}>
      {l.icon}
      {l.text}
      {extra}
      <ArrowUpRight size={13} />
    </a>
  );
}

/** Une destination, en lien vers sa ligne. */
export function DestLink({ dest, text, extra }: { dest: string; text: string; extra?: ReactNode }) {
  return (
    <a className="core-so-plug" href={destPath(dest)} onClick={(e) => (e.preventDefault(), goToDest(dest))}>
      {text}
      {extra}
      <ArrowUpRight size={13} />
    </a>
  );
}

export { inputId };
