// Les flux, rangés par type (2110, SDI, NDI, IP, Mire), chacun avec ses onglets : l'adresse
// /reglages/flux/<type>/<onglet>, le dernier onglet ouvert retrouvé.
import type { ReactNode } from 'react';
import { Cable, Globe, Radio, Rainbow, Waves } from 'lucide-react';
import { Empty, t } from '@strata/ui';
import { PageHero } from './PageHero';
import { navigate } from '../router';
import { recall, remember } from '../remember';
import { usePendingAt } from '../changes/store';

export type FlowKind = 'st2110' | 'sdi' | 'ndi' | 'ip' | 'mire';

interface KindDef {
  label: string;
  /** La fonction (Réglages › Fonctions) qui le montre ; aucune : toujours là. */
  feature?: string;
  tabs: { id: string; label: () => string }[];
}

export const FLOW_KINDS: Record<FlowKind, KindDef> = {
  st2110: { label: '2110', feature: 'st2110', tabs: [{ id: 'receivers', label: () => 'Receivers' }, { id: 'senders', label: () => 'Senders' }, { id: 'reglages', label: () => t('Settings') }] },
  sdi: { label: 'SDI', tabs: [{ id: 'in', label: () => 'In' }, { id: 'out', label: () => 'Out' }, { id: 'reglages', label: () => t('Settings') }] },
  ndi: { label: 'NDI', feature: 'ndi', tabs: [{ id: 'sources', label: () => t('Sources') }, { id: 'destinations', label: () => t('Destinations') }, { id: 'reglages', label: () => t('Settings') }] },
  ip: { label: 'IP', feature: 'streams', tabs: [{ id: 'sources', label: () => t('Sources') }, { id: 'destinations', label: () => t('Destinations') }] },
  mire: { label: 'Mire', tabs: [] },
};

export const FLOW_ORDER: FlowKind[] = ['st2110', 'sdi', 'ndi', 'ip', 'mire'];

export function flowLabel(kind: FlowKind): string {
  return kind === 'mire' ? t('Test pattern') : FLOW_KINDS[kind].label;
}

/** L'adresse d'un type, sur l'onglet qu'on y avait laissé. */
export function flowPath(kind: FlowKind, tab?: string): string {
  const tabs = FLOW_KINDS[kind].tabs;
  if (!tabs.length) return `/reglages/flux/${kind}`;
  const kept = tab ?? recall(`flux.${kind}`, tabs[0].id);
  return `/reglages/flux/${kind}/${tabs.some((x) => x.id === kept) ? kept : tabs[0].id}`;
}

/** L'icône de chaque type (la même que dans le menu, Settings.tsx). */
export const FLOW_ICON: Record<FlowKind, typeof Waves> = { st2110: Waves, sdi: Cable, ndi: Radio, ip: Globe, mire: Rainbow };

/** L'en-tête d'une page de flux : l'icône et le titre du type, les actions de l'onglet ouvert à
 * droite, ses onglets dessous (avec le nombre de flux de chacun, s'il est connu). */
export function FlowHead({ kind, tab, counts, children }: { kind: FlowKind; tab?: string; counts?: Record<string, number | undefined>; children?: ReactNode }) {
  const tabs = FLOW_KINDS[kind].tabs;
  const Icon = FLOW_ICON[kind];
  const at = usePendingAt();
  return (
    <PageHero
      icon={<Icon size={26} />}
      crumb={t('Flows')}
      title={kind === 'mire' ? t('Test patterns') : flowLabel(kind)}
      actions={children}
      tabs={tabs.length && tab ? tabs.map((x) => ({ id: x.id, label: x.label(), count: counts?.[x.id], pending: at(`/reglages/flux/${kind}/${x.id}`) })) : undefined}
      value={tab}
      onTab={(v) => {
        remember(`flux.${kind}`, v);
        navigate(`/reglages/flux/${kind}/${v}`);
      }}
    />
  );
}

/** Aucun flux, quel que soit le type : l'icône et « Aucun flux », au milieu de la place libre. */
export function NoFlow({ icon }: { icon: typeof Waves }) {
  return (
    <div className="core-noflow">
      <Empty icon={icon} text={t('No flow')} />
    </div>
  );
}
