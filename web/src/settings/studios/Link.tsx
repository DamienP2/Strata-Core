// Où en est ce qui est prévu dans un studio : pas encore relié, ou l'état de sa source.
import { t } from '@strata/ui';
import { FlowPill } from '../flowState';
import type { Graph } from '../routing/model';

export function Link({ g, source }: { g: Graph; source: string }) {
  const n = g.nodes.find((x) => x.id === source || (x.type === 'plugin' && x.outputs.some((o) => o.port === source)));
  return (
    <span className="sd-link">
      {!source ? <span className="core-fl-pill wait">{t('To link')}</span> : n ? <FlowPill s={n.state} cause={n.cause} /> : <FlowPill s="fault" cause={t('No source')} />}
    </span>
  );
}
