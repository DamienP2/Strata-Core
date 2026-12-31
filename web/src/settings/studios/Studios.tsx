// L'onglet Studios du plugin qui les fait tourner (`[studios]`). Chaque studio est un lieu ; un onglet par famille
// d'équipement, avec son nombre, ses réglages, son image en direct et de quoi l'essayer. Rien n'est écrit tout de suite :
// chaque changement attend l'« Enregistrer » du Core (le réglage `studios`), liens du Routage compris.
import { useMemo } from 'react';
import { Ellipsis, Plus, Trash2 } from 'lucide-react';
import { confirmDialog, IconButton, openContextMenu, t, Tabs, tn } from '@strata/ui';
import { usePending } from '../../changes/store';
import { useRememberedTab } from '../../remember';
import { useResource } from '../../resource';
import { LivePreview } from '../live';
import type { AppInfo } from '../Library';
import type { Graph } from '../routing/model';
import { AiTab } from './Ai';
import { AudioTab } from './Audio';
import { CallsTab } from './Calls';
import { CamerasTab } from './Cameras';
import { snapDoc } from './data';
import { GraphicsTab } from './Graphics';
import { LightsTab } from './Lights';
import { MixerTab } from './Mixer';
import { blank, freeNumber, newId, todo, unlinked, type Live, type StudioDoc, type StudiosDoc, type StudiosState, type StudioTab } from './model';
import type { Edit, Tab } from './parts';
import { PlaceTab } from './Place';
import { PlayersTab } from './Players';
import { RecordersTab } from './Recorders';
import { ScreensTab } from './Screens';
import { SetTab } from './Set';
import { StorageTab } from './Storage';
import './studios.css';

const TABS: { id: StudioTab; label: () => string }[] = [
  { id: 'reglages', label: () => t('Settings') },
  { id: 'cameras', label: () => t('Cameras') },
  { id: 'calls', label: () => 'Calls' },
  { id: 'graphics', label: () => 'Graphics' },
  { id: 'players', label: () => 'Players' },
  { id: 'recorders', label: () => 'Recorders' },
  { id: 'audio', label: () => 'Audio' },
  { id: 'melangeur', label: () => t('Mixer') },
  { id: 'ecrans', label: () => t('Screens') },
  { id: 'plateau', label: () => t('Set') },
  { id: 'lumieres', label: () => t('Lights') },
  { id: 'stockage', label: () => t('Storage') },
  { id: 'ia', label: () => t('AI') },
];
const IDS = TABS.map((x) => x.id);
/** L'onglet gardé d'un studio. */
const STUDIO_TAB = 'studios.tab';

export function StudiosPage({ app }: { app: Pick<AppInfo, 'id' | 'name'> }) {
  const [tab, setTab] = useRememberedTab<StudioTab>(STUDIO_TAB, 'reglages', IDS);
  const [sel, setSel] = useRememberedTab<string>('studios.sel', '');
  const st = useResource<StudiosState>('/api/studios', 'studios');
  const graph = useResource<Graph>('/api/flows/graph', ['outputs', 'sources', 'apps', 'hardware', 'streams', 'patterns', 'studios'], { ms: 5000 });
  const live = useResource<Live>('/api/studios/live', 'studios', { ms: 3000 });
  const server = useMemo(() => (st.data && graph.data ? snapDoc({ state: st.data, graph: graph.data }) : null), [st.data, graph.data]);
  const p = usePending<StudiosDoc>('studios', '', server);
  const doc = p.view;
  if (!doc || !graph.data || !st.data) return null;
  const list = [...doc.studios].sort((a, b) => a.number - b.number);
  const s = list.find((x) => x.id === sel) ?? list[0];
  // Le Routage ne connaît un studio nouveau qu'une fois enregistré.
  const saved = !!s && st.data.studios.some((x) => x.id === s.id);

  const edit: Edit = (fn) => p.edit((d) => void d.studios.filter((x) => x.id === s?.id).forEach(fn));
  const add = () => {
    const number = freeNumber(doc);
    const id = newId('s');
    p.edit((d) => void d.studios.push(blank(id, number, `Studio ${number}`)));
    setSel(id);
    setTab('reglages');
  };
  const menu = (e: React.MouseEvent, x: StudioDoc) =>
    openContextMenu(e, [
      {
        label: t('Delete'),
        icon: <Trash2 size={14} />,
        danger: true,
        onClick: async () => {
          if (await confirmDialog({ title: t('Delete {name}?', { name: x.name }), message: t('Its recordings stay on the server.'), confirm: t('Delete'), danger: true })) p.edit((d) => void (d.studios = d.studios.filter((y) => y.id !== x.id)));
        },
      },
    ]);
  const left = s ? todo(s) : {};
  const page = () => {
    if (!s) return null;
    const x: Tab = { s, edit, g: graph.data!, live: live.data, app: app.id, saved, all: doc.studios };
    switch (tab) {
      case 'cameras':
        return <CamerasTab {...x} />;
      case 'calls':
        return <CallsTab {...x} />;
      case 'graphics':
        return <GraphicsTab {...x} />;
      case 'players':
        return <PlayersTab {...x} />;
      case 'recorders':
        return <RecordersTab {...x} />;
      case 'audio':
        return <AudioTab {...x} />;
      case 'melangeur':
        return <MixerTab {...x} />;
      case 'ecrans':
        return <ScreensTab {...x} />;
      case 'plateau':
        return <SetTab s={s} edit={edit} />;
      case 'lumieres':
        return <LightsTab s={s} edit={edit} live={live.data} />;
      case 'stockage':
        return <StorageTab {...x} />;
      case 'ia':
        return <AiTab {...x} />;
      default:
        return <PlaceTab tab={x} mark={(field) => p.mark(['studios', { id: s.id }, field])} />;
    }
  };
  return (
    <div className={`acc grp sd ${tab}`}>
      <nav className="acc-groups" aria-label="Studios">
        {list.map((x) => (
          <div key={x.id} role="button" tabIndex={0} data-tip={unlinked(x) ? `${x.name}, ${tn(unlinked(x), '{n} to link', '{n} to link')}` : x.name} className={`acc-group${x === s ? ' on' : ''}${unlinked(x) ? ' todo' : ''}`} onClick={() => setSel(x.id)} onKeyDown={(e) => e.key === 'Enter' && e.target === e.currentTarget && setSel(x.id)} onContextMenu={(e) => menu(e, x)}>
            <span className="acc-group-av">{x.number}</span>
            <span className="acc-group-txt">
              <b>{x.name}</b>
              {unlinked(x) ? <small className="warn">{tn(unlinked(x), '{n} to link', '{n} to link')}</small> : <small>{t('Ready')}</small>}
            </span>
            <IconButton tip={t('More')} ghost icon={<Ellipsis size={14} />} onClick={(e: React.MouseEvent) => (e.stopPropagation(), menu(e, x))} />
          </div>
        ))}
        <button type="button" className="acc-group sd-new" onClick={add}>
          <span className="acc-group-av">
            <Plus size={14} />
          </span>
          <span className="acc-group-txt">
            <b>{t('New studio')}</b>
          </span>
        </button>
      </nav>
      {s && (
        <section className="acc-detail" key={s.id}>
          <div className="sd-tabs">
            <Tabs label={s.name} value={tab} onChange={setTab} items={TABS.map((x) => ({ id: x.id, label: <span className={left[x.id] ? 'sx-todo' : undefined} title={left[x.id] ? tn(left[x.id]!, '{n} to link', '{n} to link') : undefined}>{x.label()}</span> }))} />
            <IconButton tip={t('More')} ghost icon={<Ellipsis size={16} />} onClick={(e: React.MouseEvent) => menu(e, s)} />
          </div>
          <LivePreview.Provider value="quick">{page()}</LivePreview.Provider>
        </section>
      )}
    </div>
  );
}
