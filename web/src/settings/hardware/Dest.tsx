// Ce qui alimente une destination du Core (flux 2110 envoyé, sortie SDI, destination NDI ou IP) :
// un canal d'un plugin, à qui elle est alors réservée (lui seul la lance et l'arrête), ou une source
// du serveur, envoyée en continu. Il se choisit dans Flux › Routage ; la fenêtre du flux le montre
// en lecture, un lien vers lui dans le Routage.
// Verrou : quand le plugin s'en sert, un cadenas ; l'interrupteur reste là (coupure d'urgence),
// avec une confirmation.
import { useEffect, type ReactNode } from 'react';
import { create } from 'zustand';
import { Lock, Tv } from 'lucide-react';
import { KeyValue, Switch, confirmDialog, t } from '@strata/ui';
import { appIcon, plainName } from '../../icons';
import { follow, usePageVisible } from '../../poll';
import { RouteLink, outValue } from '../flowLinks';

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

/** Relit les destinations tant que la page est ouverte (une seule lecture pour toutes) ; `on` faux :
 * rien ne les montre. */
export function useDestsPoll(on = true) {
  const visible = usePageVisible();
  useEffect(() => {
    if (!on || !visible) return;
    return follow('/api/destinations', { ms: 2000, got: (v) => useStore.setState({ view: v as DestsView }) });
  }, [on, visible]);
}

export const useDest = (id: string | null | undefined) => useStore((s) => (id ? s.view?.destinations.find((d) => d.id === id) : undefined));
const NONE: PluginInfo[] = [];
const NO_CHANNELS: PluginChannel[] = [];
const NO_SOURCES: SourceChoice[] = [];
export const usePlugins = () => useStore((s) => s.view?.plugins ?? NONE);
export const usePluginChannels = () => useStore((s) => s.view?.channels ?? NO_CHANNELS);
export const useDestSources = () => useStore((s) => s.view?.sources ?? NO_SOURCES);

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
  if (d.plugin) return tag(d.used ? <Lock size={12} /> : <PluginIcon icon={p?.icon} />, holderName(d, p ? [p] : []));
  if (d.source) return tag(<Tv size={12} />, sourceName(d.source, sources));
  return <span className="fx-use free">—</span>;
}

/** Sa source, en lecture : la source ou le plugin et son canal, un lien vers elle dans le Routage,
 * seul endroit où elle se choisit. */
export function FeedBlock({ id }: { id: string }) {
  const d = useDest(id);
  if (!d) return null;
  return (
    <KeyValue k={t('Source')}>
      <RouteLink dest={id} v={outValue(d)} extra={d.plugin && d.used ? <Lock size={13} /> : undefined} />
    </KeyValue>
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
