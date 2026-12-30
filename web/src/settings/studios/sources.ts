// Les sources du serveur qui ont une image, pour les listes de la page Studios.
import { t } from '@strata/ui';
import { KIND_LABEL, SRC_KINDS, kindsOf, type Graph, type SourceNode } from '../routing/model';

/** Par type ; celle déjà prise reste dans la liste même disparue. */
export function sourceOptions(g: Graph, now: string) {
  const l = g.nodes.filter((n): n is SourceNode => n.type === 'source' && !n.audioOnly && (n.enabled !== false || n.id === now));
  const out = kindsOf(l, SRC_KINDS).flatMap((k) => l.filter((n) => n.kind === k).map((n) => ({ value: n.id, label: n.label, sub: KIND_LABEL[k] ?? k })));
  if (now && !out.some((o) => o.value === now)) out.unshift({ value: now, label: portName(g, now), sub: '' });
  return [{ value: '', label: t('No source'), sub: '' }, ...out];
}

/** Ce qui a du son : d'abord ce qui n'a que cela, puis les plugins, puis le son de ce qui a une image. */
export function soundOptions(g: Graph, now: string) {
  const l = g.nodes.filter((n): n is SourceNode => n.type === 'source' && (n.enabled !== false || n.id === now));
  const by = (sound: boolean) => l.filter((n) => !!n.audioOnly === sound).map((n) => ({ value: n.id, label: n.label, sub: KIND_LABEL[n.kind] ?? n.kind }));
  const apps = g.nodes.flatMap((n) => (n.type === 'plugin' && !n.block && n.plugin !== 'call' ? n.outputs.filter((o) => o.kind === 'channel' && o.audio).map((o) => ({ value: o.port, label: `${n.label} · ${o.name}`, sub: '' })) : []));
  const out = [...by(true), ...apps, ...by(false)];
  if (now && !out.some((o) => o.value === now)) out.unshift({ value: now, label: portName(g, now), sub: '' });
  return [{ value: '', label: t('No source'), sub: '' }, ...out];
}

function portName(g: Graph, port: string): string {
  for (const n of g.nodes)
    if (n.type === 'plugin') {
      const o = n.outputs.find((x) => x.port === port);
      if (o) return `${n.label} · ${o.name}`;
    }
  return port.replace(/^[^:]+:/, '');
}
