// « Tout relier » : relier d'un coup les sources à un plugin (celui de la page, ou choisi dans
// Flux › Routage). Toutes sont cochées, sauf sans entrée libre pour elles ; rien n'est remplacé, un seul
// « Annuler ». Un plugin à entrées multiples en crée une par source.
import { useState } from 'react';
import { ArrowRight, Waypoints } from 'lucide-react';
import { Checkbox, Dropdown, Empty, Field, Modal, t, tn } from '@strata/ui';
import { FlowMark } from '../FlowMark';
import { APP_KIND, kindsOf, linkPlan, scopeTo, SRC_KINDS, unlinkedSources } from './model';
import { useModel } from './useModel';

export function LinkAllButton({ plugin }: { plugin?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="st-btn" onClick={() => setOpen(true)}>
        <Waypoints size={14} /> {t('Link all')}
      </button>
      {open && <LinkAll plugin={plugin} onClose={() => setOpen(false)} />}
    </>
  );
}

function LinkAll({ plugin, onClose }: { plugin?: string; onClose: () => void }) {
  const m = useModel();
  const [pick, setPick] = useState<string | null>(plugin ?? null);
  // Ce qu'on a décoché ou coché ; sinon, coché tant qu'il reste une entrée.
  const [set, setSet] = useState<Record<string, boolean>>({});
  const targets = m.plugins.filter((p) => p.inputs.some((i) => !i.locked));
  const p = targets.find((x) => x.plugin === pick) ?? (plugin ? undefined : targets[0]);
  const scope = p && scopeTo(m, p.plugin);
  const list = scope ? unlinkedSources(m.ix, scope) : [];
  const kinds = kindsOf(list, SRC_KINDS);
  const rows = kinds.flatMap((k) => list.filter((s) => s.kind === k));
  const first = p ? new Set(linkPlan(m.ix, m.routes, p, rows.filter((s) => set[s.id] !== false).map((s) => s.id)).map((l) => l.from)) : new Set<string>();
  const on = (id: string) => set[id] ?? first.has(id);
  const plan = p ? linkPlan(m.ix, m.routes, p, rows.filter((s) => on(s.id)).map((s) => s.id)) : [];
  const to = new Map(plan.map((l) => [l.from, l.to]));
  const room = first.size > 0 || plan.length > 0 || Object.values(set).includes(false);
  const check = (ids: string[], v: boolean) => setSet((s) => ({ ...s, ...Object.fromEntries(ids.map((id) => [id, v])) }));
  const go = () => {
    if (!p || !plan.length) return;
    onClose();
    void m.linkMany(plan, `${tn(plan.length, '{n} source', '{n} sources')} → ${p.label}`);
  };
  const state = (ids: string[]) => {
    const n = ids.filter(on).length;
    return { checked: n === ids.length, mixed: n > 0 && n < ids.length };
  };
  return (
    <Modal
      size="m"
      title={plugin && p ? t('Link the sources to {name}', { name: p.label }) : t('Link the sources')}
      onClose={onClose}
      onSubmit={go}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!plan.length}>
            {plan.length ? tn(plan.length, 'Link {n} source', 'Link {n} sources') : t('Link it')}
          </button>
        </>
      }
    >
      {!plugin && targets.length > 0 && (
        <Field label={t('To the plugin')}>
          <Dropdown
            value={p?.plugin ?? ''}
            options={targets.map((x) => ({ value: x.plugin, label: x.label }))}
            onChange={(x) => {
              setPick(x);
              setSet({});
            }}
          />
        </Field>
      )}
      {!m.loaded ? null : !rows.length || !room ? (
        <Empty text={!rows.length ? t('No source left to link') : t('No free input')} />
      ) : (
        <div className="rt-all">
          {kinds.map((k) => {
            const of = rows.filter((s) => s.kind === k);
            const ids = of.map((s) => s.id);
            return (
              <section key={k}>
                <Checkbox className="rt-all-g" {...state(ids)} onChange={(v) => check(ids, v)} label={k === APP_KIND ? t('Plugins') : <FlowMark kind={k} height={12} />} />
                {of.map((s) => {
                  const port = to.get(s.id);
                  const inp = port ? m.ix.get(port) : undefined;
                  return (
                    <div key={s.id} className="rt-all-r">
                      <Checkbox checked={on(s.id)} onChange={(v) => check([s.id], v)} label={s.label} />
                      {inp && !inp.add ? (
                        <span className="rt-all-to">
                          <ArrowRight size={12} /> {inp.name}
                        </span>
                      ) : (
                        on(s.id) && !port && <span className="rt-all-to">{t('No free input')}</span>
                      )}
                    </div>
                  );
                })}
              </section>
            );
          })}
        </div>
      )}
    </Modal>
  );
}
