// Santé › Ressources : le garde-fou des applis, le même pour toutes. Au-delà de ces limites, une
// appli refuse ce qu'on lance à la main (un enregistrement, un live) en disant pourquoi ; ce qui
// tourne déjà continue.
import { useEffect, useState } from 'react';
import { ShieldAlert } from 'lucide-react';
import { Badge, Card, Field, FieldGrid, NumberField, SaveBar, Switch, t, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { usePoll } from '../../poll';

interface Limits {
  enabled: boolean;
  maxCpu: number;
  maxMemory: number;
  maxOutMbps: number;
}
interface GuardStatus {
  enabled: boolean;
  ok: boolean;
  over: { what: 'cpu' | 'memory' | 'out'; value: number; max: number }[];
  cpu: number;
  memory: number;
  outMbps: number;
  limits: Limits;
}

export function GuardCard() {
  const st = usePoll<GuardStatus>('/api/guard', 3000);
  const [edit, setEdit] = useState<Limits | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (st && !edit) setEdit(st.limits);
  }, [st, edit]);
  if (!st || !edit) return null;
  const dirty = JSON.stringify(edit) !== JSON.stringify(st.limits);
  const set = (p: Partial<Limits>) => setEdit({ ...edit, ...p });
  const save = async () => {
    setSaving(true);
    try {
      const r = await api<GuardStatus>('PUT', '/api/guard', edit);
      setEdit(r.limits);
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  const label = { cpu: t('Processor'), memory: t('Memory'), out: t('Streams sent') };
  return (
    <Card
      icon={<ShieldAlert size={16} />}
      title={t('Guard of the apps')}
      actions={st.enabled ? st.ok ? <Badge tone="ok">{t('Within the limits')}</Badge> : <Badge tone="warn">{st.over.map((o) => label[o.what]).join(', ')}</Badge> : <Badge>{t('Off')}</Badge>}
    >
      <p className="st-muted core-note">{t('Past these limits, the apps refuse what is started by hand (a recording, a live) and say why; what already runs goes on, and what is programmed starts all the same.')}</p>
      <Switch checked={edit.enabled} onChange={(enabled) => set({ enabled })} label={t('Guard on')} />
      <FieldGrid>
        <Field label={t('Processor')} hint={t('Now: {v} %', { v: st.cpu })}>
          <div className="core-limit">
            <NumberField value={edit.maxCpu} min={30} max={100} step={5} disabled={!edit.enabled} onChange={(v) => set({ maxCpu: Math.round(v) })} />
            <span className="st-muted">%</span>
          </div>
        </Field>
        <Field label={t('Memory')} hint={t('Now: {v} %', { v: st.memory })}>
          <div className="core-limit">
            <NumberField value={edit.maxMemory} min={30} max={100} step={5} disabled={!edit.enabled} onChange={(v) => set({ maxMemory: Math.round(v) })} />
            <span className="st-muted">%</span>
          </div>
        </Field>
        <Field label={t('Streams sent')} hint={t('Now: {v} Mb/s · 0: no limit', { v: st.outMbps })}>
          <div className="core-limit">
            <NumberField value={edit.maxOutMbps} min={0} max={400000} step={100} disabled={!edit.enabled} onChange={(v) => set({ maxOutMbps: Math.max(0, Math.round(v)) })} />
            <span className="st-muted">Mb/s</span>
          </div>
        </Field>
      </FieldGrid>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setEdit(st.limits)} />
    </Card>
  );
}
