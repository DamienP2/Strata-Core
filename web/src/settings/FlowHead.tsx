// Les flux, rangés par type (2110, SDI, NDI, IP, Mire), chacun avec ses onglets : l'adresse
// /reglages/flux/<type>/<onglet>, le dernier onglet ouvert retrouvé.
import type { ReactNode } from 'react';
import { PageHead, SubTabs, t } from '@strata/ui';
import { navigate } from '../router';
import { recall, remember } from '../remember';

export type FlowKind = 'st2110' | 'sdi' | 'ndi' | 'ip' | 'mire';

interface KindDef {
  label: string;
  /** La fonction (Réglages › Fonctions) qui le montre ; aucune : toujours là. */
  feature?: string;
  tabs: { id: string; label: () => string }[];
}

export const FLOW_KINDS: Record<FlowKind, KindDef> = {
  st2110: { label: '2110', feature: 'st2110', tabs: [{ id: 'senders', label: () => 'Senders' }, { id: 'receivers', label: () => 'Receivers' }, { id: 'settings', label: () => t('Settings') }] },
  sdi: { label: 'SDI', tabs: [{ id: 'in', label: () => 'In' }, { id: 'out', label: () => 'Out' }] },
  ndi: { label: 'NDI', feature: 'ndi', tabs: [{ id: 'sources', label: () => t('Sources') }, { id: 'destinations', label: () => t('Destinations') }] },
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

/** Le titre d'une page de flux, ses onglets dessous, les actions de l'onglet ouvert à droite. */
export function FlowHead({ kind, tab, sub, children }: { kind: FlowKind; tab?: string; sub?: ReactNode; children?: ReactNode }) {
  const tabs = FLOW_KINDS[kind].tabs;
  if (!tabs.length || !tab) {
    return (
      <PageHead title={flowLabel(kind)} sub={sub}>
        {children}
      </PageHead>
    );
  }
  return (
    <>
      <PageHead title={flowLabel(kind)} sub={sub} />
      <SubTabs<string>
        items={tabs.map((x) => ({ id: x.id, label: x.label() }))}
        value={tab}
        onChange={(v) => {
          remember(`flux.${kind}`, v);
          navigate(`/reglages/flux/${kind}/${v}`);
        }}
      >
        {children}
      </SubTabs>
    </>
  );
}
