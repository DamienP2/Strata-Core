// L'onglet Graphics d'un studio : ses canaux, et les habillages que ses émissions peuvent prendre (les modèles, et les
// zones où ils se posent).
import { useState } from 'react';
import { Check, Layers, Search } from 'lucide-react';
import { Button, Dropdown, Field, Segmented, t } from '@strata/ui';
import { useResource } from '../../resource';
import { OpenApp } from './Calls';
import { Link } from './Link';
import { linesOf, type LineDoc } from './model';
import { Card, Name, picOf, Shot, Test, Top, type Tab } from './parts';

interface Named {
  id: string;
  name: string;
}
interface Shown {
  channels: (Named & { project: string | null })[];
  projects: (Named & { templates: Named[]; layers: Named[] })[];
  /** Strata Graphics n'est pas là. */
  absent?: boolean;
}

const channelOf = (port: string) => /^o:graphics\/ch:(.+)$/.exec(port)?.[1] ?? '';

function Channel({ l, n, tab }: { l: LineDoc; n: number; tab: Tab }) {
  const { edit, g } = tab;
  const node = g.nodes.find((x) => x.type === 'plugin' && x.plugin === 'graphics');
  const outs = node?.type === 'plugin' ? node.outputs : [];
  const set = (fn: (l: LineDoc) => void) => edit((x) => x.lines?.filter((y) => y.id === l.id).forEach(fn));
  const known = !l.source || outs.some((o) => o.port === l.source);
  const options = [{ value: '', label: t('None') }, ...outs.map((o) => ({ value: o.port, label: o.name })), ...(known ? [] : [{ value: l.source, label: channelOf(l.source) || l.source }])];
  return (
    <Card shot={<Shot src={picOf(g, l.source)} n={n} icon={Layers} pill={<Link g={g} source={l.source} />} />}>
      <Name value={l.name} onChange={(v) => set((x) => void (x.name = v))} />
      <Field label={t('Channel of Strata Graphics')}>
        <Dropdown value={l.source} placeholder={t('Choose a channel')} options={options} onChange={(v) => set((x) => void (x.source = v))} />
      </Field>
      <Test tab={tab} what="graphics" id={channelOf(l.source)} off={!channelOf(l.source)} />
    </Card>
  );
}

export function GraphicsTab(tab: Tab) {
  const { s, edit } = tab;
  const got = useResource<Shown>('/api/studios/graphics', undefined, { ms: 20000, quiet: true });
  const [by, setBy] = useState<'templates' | 'layers'>('templates');
  const [q, setQ] = useState('');
  const own = new Set(linesOf(s, 'graphics').map((l) => channelOf(l.source)).filter(Boolean));
  const loaded = new Set((got.data?.channels ?? []).filter((c) => !own.size || own.has(c.id)).map((c) => c.project));
  const projects = (got.data?.projects ?? []).filter((p) => loaded.has(p.id));
  const every = by === 'templates' ? s.dress.all : s.dress.every;
  const all = [...new Map(projects.flatMap((p) => p[by].map((x) => [x.id, { ...x, project: p }] as const))).values()];
  const list = all.filter((x) => x.name.toLowerCase().includes(q.trim().toLowerCase()));
  const has = (id: string) => every || s.dress[by].includes(id);
  const flip = (id: string) =>
    edit((x) => {
      // « Tous » devient la liste de tous, sauf celui qu'on retire.
      const now = new Set(every ? all.map((y) => y.id) : x.dress[by]);
      if (!now.delete(id)) now.add(id);
      x.dress[by] = [...now];
      x.dress[by === 'templates' ? 'all' : 'every'] = false;
    });
  const allow = () => edit((x) => ((x.dress[by] = []), (x.dress[by === 'templates' ? 'all' : 'every'] = true)));
  return (
    <>
      <section>
        <Top title={t('Graphics channels')} k="graphics" tab={tab}>
          <OpenApp id="graphics" name="Strata Graphics" />
        </Top>
        <div className="sx-cards">
          {linesOf(s, 'graphics').map((l, i) => (
            <Channel key={l.id} l={l} n={i + 1} tab={tab} />
          ))}
        </div>
      </section>
      <section>
        <Top title={t('Allowed graphics')}>
          <Segmented
            value={by}
            options={[
              { value: 'templates', label: 'Templates' },
              { value: 'layers', label: 'Layers' },
            ]}
            onChange={setBy}
          />
          <label className="sx-find">
            <Search size={14} />
            <input aria-label={t('Search')} placeholder={t('Search')} value={q} onChange={(e) => setQ(e.target.value)} />
          </label>
          <Button size="sm" disabled={every} onClick={allow}>
            {t('Allow all')}
          </Button>
        </Top>
        {!list.length && got.data && <p className="st-muted">{!got.data.absent ? (q ? t('Nothing with this name') : t('No project is loaded on these channels.')) : t('Strata Graphics does not answer')}</p>}
        <div className={by === 'templates' ? 'sx-tpls' : 'sx-lays'}>
          {list.map((x) => (
            <button key={x.id} type="button" role="checkbox" aria-checked={has(x.id)} className={has(x.id) ? 'on' : ''} onClick={() => flip(x.id)}>
              {by === 'templates' && (
                <span className="sx-tpl">
                  <img src={`/api/studios/graphics/${encodeURIComponent(x.project.id)}/${encodeURIComponent(x.id)}`} alt="" loading="lazy" />
                </span>
              )}
              <span>
                <b>{x.name}</b>
                <i>{has(x.id) && <Check size={12} />}</i>
              </span>
            </button>
          ))}
        </div>
      </section>
    </>
  );
}
