// Ce qui alimente une destination ou une entrée de plugin, en lecture, sur les autres pages (la
// fenêtre d'un flux, Réglages › un plugin › Flux) : un lien vers Flux › Routage, où il se change,
// le port sélectionné. Les valeurs : `s:<flux ou clé>` (une source), `p:<plugin>:<canal>` (un canal
// d'un plugin), `` (rien).
import type { ReactNode } from 'react';
import { create } from 'zustand';
import { ArrowUpRight } from 'lucide-react';
import { plainName } from '../icons';
import { navigate } from '../router';
import { PluginIcon, useDestSources, usePlugins, usePluginChannels } from './hardware/Dest';
import { SourceLogo, useSources, type SourceInfo } from './SourceIdentity';
import { portOfDest, routingPath } from './routing/model';

export const channelValue = (plugin: string, channel: string) => `p:${plugin}:${channel}`;
export const sourceValue = (x: string) => (x ? `s:${x}` : '');
/** Le flux ou la clé d'une valeur `s:` (vide sinon). */
export const sourceOf = (v: string) => (v.startsWith('s:') ? v.slice(2) : '');

/** `p:<plugin>:<canal>` → le plugin et le canal. */
export function parseChannel(v: string): { plugin: string; channel: string } | null {
  if (!v.startsWith('p:')) return null;
  const rest = v.slice(2);
  const i = rest.indexOf(':');
  return i < 0 ? { plugin: rest, channel: '' } : { plugin: rest.slice(0, i), channel: rest.slice(i + 1) };
}

/** Ce qui alimente une sortie (`/api/destinations`). */
export const outValue = (d: { plugin: string; channel: string; source: string }) => (d.plugin ? channelValue(d.plugin, d.channel) : sourceValue(d.source));

/** Le port à sélectionner en ouvrant le Routage (la page le lit, puis l'oublie). */
export const useRoutingTarget = create<{ port: string | null }>(() => ({ port: null }));

/** L'adresse d'une destination (`in:<plugin>/<entrée>` : une entrée d'un plugin) dans le Routage. */
export const destPath = (id: string) => routingPath(portOfDest(id));

/** Ouvre le Routage, la destination sélectionnée. */
export function goToDest(id: string) {
  useRoutingTarget.setState({ port: portOfDest(id) });
  navigate(destPath(id));
}

/** Le nom et le logo d'une valeur. */
export function useValueLabel(v: string): { text: string; icon: ReactNode } {
  const sources = useDestSources();
  const plugins = usePlugins();
  const channels = usePluginChannels();
  const logos = useSources();
  if (!v) return { text: '—', icon: null };
  const c = parseChannel(v);
  if (c) {
    const p = plugins.find((x) => x.id === c.plugin);
    const ch = channels.find((x) => x.plugin === c.plugin && x.id === c.channel);
    const app = plainName(p?.name ?? c.plugin);
    return { text: c.channel ? `${app} · ${ch?.name || c.channel}` : app, icon: <PluginIcon icon={p?.icon} size={14} /> };
  }
  const x = sourceOf(v);
  const known = logos?.find((s) => s.key === x || (s as SourceInfo & { video?: string | null }).video === x);
  const text = known?.label ?? sources.find((s) => s.flow === x)?.label ?? x;
  const by = plugins.find((p) => x.startsWith(`${p.id}/`));
  return { text, icon: by ? <PluginIcon icon={by.icon} size={14} /> : <SourceLogo s={{ label: text, logo: known?.logo }} k={x} size={16} /> };
}

/** Ce qui alimente une destination, en lien vers elle dans le Routage. */
export function RouteLink({ dest, v, extra }: { dest: string; v: string; extra?: ReactNode }) {
  const l = useValueLabel(v);
  return (
    <a className="core-so-plug" href={destPath(dest)} onClick={(e) => (e.preventDefault(), goToDest(dest))}>
      {l.icon}
      {l.text}
      {extra}
      <ArrowUpRight size={13} />
    </a>
  );
}

/** Une destination, en lien vers elle dans le Routage. */
export function DestLink({ dest, text, extra }: { dest: string; text: string; extra?: ReactNode }) {
  return (
    <a className="core-so-plug" href={destPath(dest)} onClick={(e) => (e.preventDefault(), goToDest(dest))}>
      {text}
      {extra}
      <ArrowUpRight size={13} />
    </a>
  );
}
