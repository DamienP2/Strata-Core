// La ligne « Fluidité » d'une sortie ou d'une entrée (fenêtres des pages Flux).
import { t } from '@strata/ui';
import { FlowLine } from '../FlowCard';
import { fluidityDetail, fluidityParts, fluidityWarn, type Fluidity } from './fluidity';

export function FluidityLine({ p }: { p?: Fluidity | null }) {
  if (!p) return null;
  return (
    <FlowLine label={t('Fluidity')}>
      <span className={fluidityWarn(p) ? 'core-warn' : undefined} title={fluidityDetail(p, t) || undefined}>
        {fluidityParts(p, t).join(' · ')}
      </span>
    </FlowLine>
  );
}
