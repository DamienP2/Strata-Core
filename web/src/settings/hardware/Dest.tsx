// Ce qui alimente une destination du Core (flux 2110 envoyé, sortie SDI, destination NDI ou IP) :
// un plugin, à qui elle est alors réservée (lui seul la lance et l'arrête), ou une source du
// serveur, envoyée en continu. Réglé dans la fenêtre du flux (« Alimentée par ») ; la réservation
// est portée par la destination (`/api/destinations`).
// Verrou : quand le plugin s'en sert, le choix est grisé (« Utilisée par … ») ; l'interrupteur
// reste là (coupure d'urgence), avec une confirmation.
import { useEffect, useState, type ReactNode } from 'react';
import { create } from 'zustand';
import { AppWindow, Lock, Tv } from 'lucide-react';
import { Dot, Dropdown, Switch, confirmDialog, t, tc, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { appIcon, plainName } from '../../icons';
import { useRepeat } from '../../poll';
import { useRememberedTab } from '../../remember';
import { loadHw } from './store';

export interface SourceChoice {
  flow: string;
  label: string;
  kind: string;
  output?: string;
}

/** Une destination, comme `/api/destinations` la donne. */
export interface DestInfo {
  id: string;
  kind: 'stream' | 'ndi' | 'sdi' | '2110';
  name: string;
  /** Le plugin à qui elle est réservée ; vide : elle envoie `source`. */
  plugin: string;
  source: string;
  enabled: boolean;
  audioOnly: boolean;
  /** Son plugin s'en sert : verrouillée. */
  used: boolean;
  /** Les plugins qui savent l'alimenter. */
  fit: string[];
}

export interface PluginInfo {
  id: string;
  name: string;
  icon: string;
  feeds: boolean;
}

interface DestsView {
  destinations: DestInfo[];
  plugins: PluginInfo[];
}

const useStore = create<{ view: DestsView | null }>(() => ({ view: null }));

export async function loadDests() {
  try {
    useStore.setState({ view: await api<DestsView>('GET', '/api/destinations') });
  } catch {
    // Le serveur redémarre : relu au prochain tour.
  }
}

/** Relit les destinations tant que la page est ouverte (une fois par page). */
export function useDestsPoll() {
  useRepeat('dests', 2000, () => loadDests(), { now: true });
}

export const useDest = (id: string | null | undefined) => useStore((s) => (id ? s.view?.destinations.find((d) => d.id === id) : undefined));
const NONE: PluginInfo[] = [];
const NO_DESTS: DestInfo[] = [];
export const useDests = () => useStore((s) => s.view?.destinations ?? NO_DESTS);
export const usePlugins = () => useStore((s) => s.view?.plugins ?? NONE);

export function sourceOptions(sources: SourceChoice[]) {
  return sources.map((x) => ({ value: x.flow, label: x.kind === 'pattern' ? `${t('Test pattern')} · ${x.label}` : x.kind === 'app' || x.kind === 'ndi' ? t('Same stream as {name}', { name: x.label }) : x.label }));
}

export function sourceName(flow: string, sources: SourceChoice[]) {
  return sources.find((x) => x.flow === flow)?.label ?? flow;
}

/** L'icône d'un plugin (son logo), en petit. */
export function PluginIcon({ icon, size = 14 }: { icon?: string; size?: number }) {
  const Icon = appIcon(icon ?? '');
  return (
    <span className="core-room-logo fx-plug-ico">
      <Icon size={size} />
    </span>
  );
}

/** Le mode d'une destination, pour les filtres. */
export const modeOf = (d?: DestInfo) => (d?.plugin ? 'plugin' : d?.source ? 'source' : '');

/** Ce qui l'alimente, dans son bandeau, en étiquette entière : cadenas et plugin (il s'en sert),
 * logo du plugin (réservée), ou la source. */
export function DestUse({ id, sources }: { id: string; sources: SourceChoice[] }) {
  const d = useDest(id);
  const p = usePlugins().find((x) => x.id === d?.plugin);
  if (!d) return null;
  const tag = (icon: ReactNode, name: string) => (
    <span className="core-fc-plugins">
      <span className="core-fc-plugin">
        {icon}
        {name}
      </span>
    </span>
  );
  if (d.plugin) return tag(d.used ? <Lock size={12} /> : <PluginIcon icon={p?.icon} />, plainName(p?.name ?? d.plugin));
  if (d.source) return tag(<Tv size={12} />, sourceName(d.source, sources));
  return <span className="fx-use free">—</span>;
}

/** « Alimentée par » : Plugin | Source, puis lequel. Grisé avec un cadenas quand le plugin s'en sert. */
export function FeedBlock({ id, sources, onSaved }: { id: string; sources: SourceChoice[]; onSaved?: () => void }) {
  const d = useDest(id);
  const plugins = usePlugins();
  const [pick, setPick] = useState<'plugin' | 'source' | null>(null);
  // Le choix envoyé : montré aussitôt, jusqu'à ce que le serveur le dise (ou le refuse).
  const [pend, setPend] = useState<{ plugin?: string; source?: string } | null>(null);
  const savedPlugin = d?.plugin ?? '';
  const savedSource = d?.plugin ? '' : (d?.source ?? '');
  useEffect(() => {
    if (pend && (pend.plugin ? savedPlugin === pend.plugin : savedSource === pend.source)) setPend(null);
  }, [pend, savedPlugin, savedSource]);
  if (!d) return null;
  const plugin = pend ? (pend.plugin ?? '') : savedPlugin;
  const source = pend ? (pend.source ?? '') : savedSource;
  const locked = d.used;
  const mode = locked ? 'plugin' : (pick ?? (plugin ? 'plugin' : source ? 'source' : 'plugin'));
  const name = (pid: string) => plainName(plugins.find((x) => x.id === pid)?.name ?? pid);
  const set = async (body: { plugin?: string; source?: string }) => {
    setPend(body);
    setPick(null);
    try {
      await api('PUT', '/api/destinations/feed', { id, ...body });
    } catch (e) {
      setPend(null);
      toast(friendly(e), 'error');
    }
    await loadDests();
    // Écrit dans les réglages : la page les relit.
    if (d.kind === 'stream') onSaved?.();
    else await loadHw();
  };
  const card = (m: 'plugin' | 'source', icon: ReactNode, label: string) => (
    <button type="button" className={mode === m ? 'fx-card on' : 'fx-card'} aria-pressed={mode === m} disabled={locked} onClick={() => setPick(m)}>
      <span className="ico">{icon}</span>
      {label}
    </button>
  );
  const fit = plugins.filter((x) => d.fit.includes(x.id) || x.id === plugin);
  return (
    <div className="fx-feed">
      <span className="k">{t('Fed by')}</span>
      <div className="fx-cards">
        {card('plugin', <AppWindow size={15} />, t('Plugin'))}
        {card('source', <Tv size={15} />, t('Source'))}
      </div>
      {mode === 'plugin' ? (
        <Dropdown
          value={plugin}
          disabled={locked}
          placeholder={fit.length ? t('Choose…') : t('No plugin can feed it')}
          options={fit.map((x) => ({ value: x.id, label: plainName(x.name), icon: <PluginIcon icon={x.icon} /> }))}
          onChange={(v) => void set({ plugin: v })}
        />
      ) : (
        <Dropdown value={source} placeholder={t('Choose…')} options={sourceOptions(sources)} onChange={(v) => void set({ source: v })} />
      )}
      {locked && (
        <div className="fx-lock">
          <Lock size={14} /> {t('Used by {app}', { app: name(d.plugin) })}
          <Dot tone="ok" />
        </div>
      )}
    </div>
  );
}

/** L'interrupteur d'une destination : toujours là, même verrouillée ; la couper quand son plugin
 * s'en sert le demande d'abord. */
export function DestSwitch({ id, name, on, onChange, disabled, title }: { id: string; name: string; on: boolean; onChange: (on: boolean) => void; disabled?: boolean; title?: string }) {
  const d = useDest(id);
  const plugins = usePlugins();
  return (
    <Switch
      checked={on}
      disabled={disabled}
      title={title ?? (on ? t('On air') : t('Cut'))}
      onChange={async (v) => {
        if (!v && d?.used) {
          const app = plainName(plugins.find((x) => x.id === d.plugin)?.name ?? d.plugin);
          if (!(await confirmDialog({ title: t('Cut {name}?', { name }), message: t('Used by {app}', { app }), confirm: t('Cut it'), danger: true }))) return;
        }
        onChange(v);
      }}
    />
  );
}

// ---------- Les filtres du bas ----------

/** Destinations : Toutes · Plugin · Source · Utilisées · Coupées ; sources et entrées : Toutes ·
 * Actives · Coupées. */
export type FlowFilter = 'all' | 'plugin' | 'source' | 'used' | 'on' | 'off';
const DEST_FILTERS: FlowFilter[] = ['all', 'plugin', 'source', 'used', 'off'];
const SRC_FILTERS: FlowFilter[] = ['all', 'on', 'off'];
const ALL_FILTERS: FlowFilter[] = ['all', 'plugin', 'source', 'used', 'on', 'off'];

/** Le filtre gardé d'une page (`key`), pour ses destinations (`out`) ou ses sources. */
export function useFlowFilter(key: string, out: boolean): [FlowFilter, (f: FlowFilter) => void] {
  const [f, set] = useRememberedTab<FlowFilter>(`${key}.filter`, 'all', ALL_FILTERS);
  return [(out ? DEST_FILTERS : SRC_FILTERS).includes(f) ? f : 'all', set];
}

/** Un flux passe le filtre : `on` (actif), `d` (la destination, pour une destination). */
export function passes(f: FlowFilter, on: boolean, d?: DestInfo): boolean {
  if (f === 'off') return !on;
  if (f === 'on') return on;
  if (f === 'used') return !!d?.used;
  if (f === 'plugin' || f === 'source') return modeOf(d) === f;
  return true;
}

const LABEL: Record<FlowFilter, () => string> = {
  all: () => tc('fem', 'All'),
  plugin: () => t('Plugin'),
  source: () => t('Source'),
  used: () => tc('flux', 'Used'),
  on: () => tc('flux', 'Active'),
  off: () => tc('flux', 'Cut'),
};

/** Les filtres en bas de page, chacun avec son nombre. */
export function BottomFilters({ out, value, onChange, count }: { out: boolean; value: FlowFilter; onChange: (f: FlowFilter) => void; count: (f: FlowFilter) => number }) {
  return (
    <nav className="core-bottom-tabs" aria-label={t('Filter')}>
      {(out ? DEST_FILTERS : SRC_FILTERS).map((x) => (
        <button key={x} type="button" className={value === x ? 'on' : undefined} aria-pressed={value === x} onClick={() => onChange(x)}>
          {LABEL[x]()}
          <small>{count(x)}</small>
        </button>
      ))}
    </nav>
  );
}
