// Ce qui alimente une destination du Core (flux 2110 envoyé, sortie SDI, destination NDI ou IP) :
// un canal d'un plugin, à qui elle est alors réservée (lui seul la lance et l'arrête), ou une source
// du serveur, envoyée en continu. Il se choisit seulement dans Flux › Gestion des flux › Sorties
// (Routing.tsx) ; la fenêtre du flux le montre en lecture, un lien vers sa ligne.
// Verrou : quand le plugin s'en sert, un cadenas ; l'interrupteur reste là (coupure d'urgence),
// avec une confirmation.
import type { ReactNode } from 'react';
import { create } from 'zustand';
import { Lock, Tv } from 'lucide-react';
import { Dot, Switch, confirmDialog, t, tc } from '@strata/ui';
import { api } from '../../api';
import { appIcon, plainName } from '../../icons';
import { useRepeat } from '../../poll';
import { useRememberedTab } from '../../remember';
import { destPath } from '../manage';
import { outValue } from '../routes';
import { goToDest, useRouteOf, useValueLabel } from '../Routing';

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
  /** Le canal du plugin qui l'a prise, et son nom. */
  channel: string;
  channelName: string;
  source: string;
  enabled: boolean;
  audioOnly: boolean;
  /** Son plugin s'en sert : verrouillée. */
  used: boolean;
  /** Les plugins qui savent l'alimenter. */
  fit: string[];
  /** Son aperçu, son format, son protocole (IP), et si elle envoie. */
  preview: string;
  detail: string;
  tag: string;
  sending: boolean;
}

/** Un canal d'un plugin qui sort (`id` vide : le plugin, sans canal), et ses sorties. */
export interface PluginChannel {
  plugin: string;
  id: string;
  name: string;
  many: boolean;
  outputs: string[];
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
  channels: PluginChannel[];
  sources: SourceChoice[];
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
const NO_CHANNELS: PluginChannel[] = [];
const NO_SOURCES: SourceChoice[] = [];
export const useDests = () => useStore((s) => s.view?.destinations ?? NO_DESTS);
export const usePlugins = () => useStore((s) => s.view?.plugins ?? NONE);
export const usePluginChannels = () => useStore((s) => s.view?.channels ?? NO_CHANNELS);
export const useDestSources = () => useStore((s) => s.view?.sources ?? NO_SOURCES);
export const useDestsLoaded = () => useStore((s) => !!s.view);

/** « Air · Player 3 » : le plugin et le canal qui tiennent une sortie. */
export function holderName(d: Pick<DestInfo, 'plugin' | 'channel' | 'channelName'>, plugins: PluginInfo[]) {
  const app = plainName(plugins.find((x) => x.id === d.plugin)?.name ?? d.plugin);
  const ch = d.channelName || d.channel;
  return ch ? `${app} · ${ch}` : app;
}

export function sourceName(flow: string, sources: SourceChoice[]) {
  return sources.find((x) => x.flow === flow)?.label ?? flow;
}

/** Le type d'une sortie, en court, et leur ordre (SDI, 2110, IP, NDI). */
export const KIND_LABEL: Record<string, string> = { sdi: 'SDI', '2110': '2110', stream: 'IP', ndi: 'NDI' };
export const KIND_ORDER = ['sdi', '2110', 'stream', 'ndi'] as const;
export const kindOrder = (k: string) => (KIND_ORDER as readonly string[]).indexOf(k);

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
  const server = d ? outValue(d) : '';
  const v = useRouteOf(id, server);
  const l = useValueLabel(v);
  if (!d) return null;
  const tag = (icon: ReactNode, name: string) => (
    <span className="core-fc-plugins">
      <span className="core-fc-plugin">
        {icon}
        {name}
      </span>
    </span>
  );
  // Changée en attente (Gestion des flux) : la nouvelle.
  if (v !== server) return v ? tag(l.icon, l.text) : <span className="fx-use free">—</span>;
  if (d.plugin) return tag(d.used ? <Lock size={12} /> : <PluginIcon icon={p?.icon} />, holderName(d, p ? [p] : []));
  if (d.source) return tag(<Tv size={12} />, sourceName(d.source, sources));
  return <span className="fx-use free">—</span>;
}

/** « Alimentée par », en lecture : la source ou le plugin et son canal (comme quand un plugin la
 * tient, `fx-lock fx-holder`), un lien vers sa ligne dans Flux › Gestion des flux › Sorties, où elle
 * se choisit. `sources`, `onSaved` : plus utilisés (la source ne se choisit plus ici). */
export function FeedBlock({ id }: { id: string; sources?: SourceChoice[]; onSaved?: () => void }) {
  const d = useDest(id);
  const v = useRouteOf(id, d ? outValue(d) : '');
  const l = useValueLabel(v);
  if (!d) return null;
  return (
    <div className="fx-feed">
      <span className="k">{t('Fed by')}</span>
      <a className="fx-lock fx-holder" href={destPath(id)} onClick={(e) => (e.preventDefault(), goToDest(id))}>
        {v ? (
          <>
            {d.plugin && d.used && v === outValue(d) ? <Lock size={14} /> : l.icon} {l.text}
            {d.sending && <Dot tone="ok" />}
          </>
        ) : (
          '—'
        )}
      </a>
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
    <nav className="st-ltabs bottom bar" aria-label={t('Filter')}>
      {(out ? DEST_FILTERS : SRC_FILTERS).map((x) => (
        <button key={x} type="button" className={value === x ? 'on' : undefined} aria-pressed={value === x} onClick={() => onChange(x)}>
          {LABEL[x]()}
          <small>{count(x)}</small>
        </button>
      ))}
    </nav>
  );
}
