// L'onglet Studios du plugin qui les fait tourner (`[studios]`). Chaque studio a ses réglages (son numéro,
// son nom, ses caméras), ses appareils (son mélangeur, ce qui enregistre, ce qui le commande, son écran de contrôle),
// ses flux (son bloc du Routage), et ce qui se passe quand on l'allume et l'éteint. Rien n'est écrit tout de suite :
// chaque changement attend l'« Enregistrer » du Core (le réglage `studios`), sauf dans Flux, qui est le
// Routage.
import { useEffect, useMemo, useState, type ComponentType } from 'react';
import { Bookmark, Circle, Clapperboard, Clock, Copy, Ellipsis, Grid2x2, Laptop, Mic, Minus, Monitor, Move3d, Plus, Radio, RotateCcw, Square, Tablet, Trash2, Video, Zap } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, openContextMenu, Segmented, Switch, t, Tabs, tn, toast } from '@strata/ui';
import { copyText } from '../../copy';
import { usePending } from '../../changes/store';
import { useRememberedTab } from '../../remember';
import { useResource } from '../../resource';
import { FlowsTab } from '../AppFlows';
import { FlowPill } from '../flowState';
import { Preview } from '../hardware/Inputs';
import type { AppInfo } from '../Library';
import { LivePreview } from '../live';
import { KIND_LABEL, DST_KINDS, kindsOf, type DestNode, type Graph } from '../routing/model';
import type { StationsState } from '../stations/model';
import { noteNames, snapDoc } from './data';
import { MixerCard, Password, RecordersCard, Seen } from './Gear';
import { blank, freeNumber, newId, type CameraDoc, type CamKind, type Control, type ControlKind, type Live, type Plug, type StudioDoc, type StudiosDoc, type StudiosState } from './model';
import { LightsTab } from './Lights';
import { SetTab } from './Set';
import { PowerTab } from './Power';
import { sourceOptions } from './sources';
import './studios.css';

type Icon = ComponentType<{ size?: number }>;
const TABS = ['reglages', 'plateau', 'appareils', 'lumieres', 'flux', 'allumage'] as const;
type StudioTab = (typeof TABS)[number];
/** L'onglet gardé d'un studio. */
export const STUDIO_TAB = 'studios.tab';
type Edit = (fn: (s: StudioDoc) => void) => void;
type Pend = ReturnType<typeof usePending<StudiosDoc>>;

export function StudiosPage({ app }: { app: Pick<AppInfo, 'id' | 'name'> }) {
  const [tab, setTab] = useRememberedTab<StudioTab>(STUDIO_TAB, 'reglages', TABS);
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
  return (
    <div className={`acc grp sd ${tab}`}>
      <nav className="acc-groups" aria-label="Studios">
        {list.map((x) => (
          <div key={x.id} role="button" tabIndex={0} className={`acc-group${x === s ? ' on' : ''}`} onClick={() => setSel(x.id)} onKeyDown={(e) => e.key === 'Enter' && e.target === e.currentTarget && setSel(x.id)} onContextMenu={(e) => menu(e, x)}>
            <span className="acc-group-av">{x.number}</span>
            <span className="acc-group-txt">
              <b>{x.name}</b>
              <small>{tn(x.cameras.length, '{n} camera', '{n} cameras')}</small>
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
            <Tabs
              label={s.name}
              value={tab}
              onChange={setTab}
              items={[
                { id: 'reglages', label: t('Settings') },
                { id: 'plateau', label: t('Set') },
                { id: 'appareils', label: t('Devices') },
                { id: 'lumieres', label: t('Lights') },
                { id: 'flux', label: t('Flows') },
                { id: 'allumage', label: t('Start and end') },
              ]}
            />
          </div>
          {tab === 'reglages' && <Cameras s={s} p={p} edit={edit} g={graph.data} live={live.data} />}
          {tab === 'plateau' && <SetTab s={s} edit={edit} />}
          {tab === 'appareils' && <Devices s={s} edit={edit} g={graph.data} live={live.data} app={app.id} />}
          {tab === 'lumieres' && <LightsTab s={s} edit={edit} live={live.data} />}
          {tab === 'allumage' && <PowerTab s={s} edit={edit} live={live.data} />}
          {tab === 'flux' && (saved ? <FlowsTab app={app} block={s.id} /> : <p className="st-muted">{t('Save the studio to see its flows.')}</p>)}
        </section>
      )}
    </div>
  );
}

// ---------- Studio : ses caméras ----------

const CAMS: { id: CamKind; icon: Icon }[] = [
  { id: 'ptz', icon: Move3d },
  { id: 'fixed', icon: Video },
];

function Cameras({ s, p, edit, g, live }: { s: StudioDoc; p: Pend; edit: Edit; g: Graph; live: Live | null }) {
  const at = (...path: (string | { id: string })[]) => ['studios', { id: s.id }, ...path];
  // Un numéro qu'on tape : le champ peut rester vide un instant.
  const [num, setNum] = useState(String(s.number));
  useEffect(() => setNum(String(s.number)), [s.number]);
  const remove = async (c: CameraDoc) => {
    if (c.source && !(await confirmDialog({ title: t('Remove {name}?', { name: c.name }), confirm: t('Remove'), danger: true }))) return;
    edit((x) => void (x.cameras = x.cameras.filter((y) => y.id !== c.id)));
  };
  const add = (kind: CamKind) =>
    edit((x) => {
      let n = 1;
      while (x.cameras.some((c) => c.name === t('Camera {n}', { n }))) n++;
      x.cameras.push({ id: newId('c'), kind, name: t('Camera {n}', { n }), address: '', port: 0, user: '', password: '', x: 0, z: 0, h: 0, source: '' });
    });
  return (
    <LivePreview.Provider value>
      <div className="sd-id">
        <Field label={t('Number')} {...p.mark(at('number'))}>
          <input
            value={num}
            inputMode="numeric"
            maxLength={3}
            onChange={(e) => {
              const v = e.target.value.replace(/\D/g, '');
              setNum(v);
              if (Number(v) > 0) edit((x) => void (x.number = Number(v)));
            }}
            onBlur={() => setNum(String(s.number))}
          />
        </Field>
        <Field label={t('Name')} {...p.mark(at('name'))}>
          <input value={s.name} maxLength={60} onChange={(e) => edit((x) => void (x.name = e.target.value))} />
        </Field>
      </div>
      <h3 className="sd-h">{t('Cameras')}</h3>
      {CAMS.map((k) => {
        const l = s.cameras.filter((c) => c.kind === k.id);
        return (
          <section key={k.id} className="sd-cams">
            <header>
              <k.icon size={16} />
              <b>{k.id === 'ptz' ? t('Motorized') : t('Fixed cameras')}</b>
              <span className="sd-count">
                <button type="button" aria-label={t('One less')} disabled={!l.length} onClick={() => void remove(l[l.length - 1])}>
                  <Minus size={13} />
                </button>
                <b>{l.length}</b>
                <button type="button" aria-label={t('One more')} onClick={() => add(k.id)}>
                  <Plus size={13} />
                </button>
              </span>
            </header>
            {l.length > 0 && (
              <div className="sd-grid">
                {l.map((c) => (
                  <Cam key={c.id} c={c} g={g} plug={live?.studios[s.id]?.cameras?.[c.id]} set={(fn) => edit((x) => void x.cameras.filter((y) => y.id === c.id).forEach(fn))} remove={() => void remove(c)} />
                ))}
              </div>
            )}
          </section>
        );
      })}
      <section className="sd-cams">
        <header>
          <Laptop size={16} />
          <b>{t('Computer')}</b>
          <Switch checked={s.computer} title={t('Computer')} onChange={(on) => edit((x) => ((x.computer = on), on || ((x.extra = { ...x.extra, pc: '' }), (x.mixer.inputs = x.mixer.inputs.filter((i) => i.what !== 'pc')))))} />
        </header>
        {s.computer && (
          <div className="sd-grid">
            <article className="sd-cam">
              <Picture g={g} source={s.extra.pc} icon={Laptop} />
              <Dropdown value={s.extra.pc} placeholder={t('Choose a source')} options={sourceOptions(g, s.extra.pc)} onChange={(v) => edit((x) => void (x.extra.pc = v))} />
            </article>
          </div>
        )}
      </section>
    </LivePreview.Provider>
  );
}

/** L'image d'une source. */
function Picture({ g, source, icon: I }: { g: Graph; source: string; icon: Icon }) {
  const src = g.nodes.find((n) => n.id === source);
  const pic = src?.type === 'source' ? src.preview : null;
  return pic ? (
    <Preview src={pic} on empty="" />
  ) : (
    <span className="sd-pic">
      <I size={22} />
    </span>
  );
}

function Cam({ c, g, plug, set, remove }: { c: CameraDoc; g: Graph; plug?: Plug; set: (fn: (c: CameraDoc) => void) => void; remove: () => void }) {
  return (
    <article className="sd-cam">
      <Picture g={g} source={c.source} icon={Video} />
      <div className="sd-row">
        <input aria-label={t('Name')} value={c.name} maxLength={60} onChange={(e) => set((x) => void (x.name = e.target.value))} />
        {c.kind === 'ptz' && c.address && <Seen plug={plug} />}
        <IconButton tip={t('Remove')} ghost icon={<Trash2 size={14} />} onClick={remove} />
      </div>
      <Field label={t('Picture')}>
        <Dropdown value={c.source} placeholder={t('Choose a source')} options={sourceOptions(g, c.source)} onChange={(v) => set((x) => void (x.source = v))} />
      </Field>
      {c.kind === 'ptz' && (
        <>
          <h4>
            {t('VISCA control')}
            <span>{plug?.online ? plug.detail : ''}</span>
          </h4>
          <div className="sd-two port">
            <Field label={t('Address')}>
              <input className="st-mono" placeholder="10.0.0.20" value={c.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            </Field>
            <Field label={t('Port')}>
              <input className="st-mono" inputMode="numeric" placeholder="52381" maxLength={5} value={c.port || ''} onChange={(e) => set((x) => void (x.port = Math.min(65535, Number(e.target.value.replace(/\D/g, '')))))} />
            </Field>
          </div>
          <h4>{t('Account of the camera')}</h4>
          <div className="sd-two">
            <Field label={t('User')}>
              <input placeholder="admin" value={c.user} autoComplete="off" maxLength={128} onChange={(e) => set((x) => void (x.user = e.target.value))} />
            </Field>
            <Field label={t('Password')}>
              <Password value={c.password} onChange={(v) => set((x) => void (x.password = v))} />
            </Field>
          </div>
          {c.address && plug?.error && <small className="sd-err">{plug.error}</small>}
        </>
      )}
    </article>
  );
}

// ---------- Appareils ----------

type Step = 'test' | 'rec';
const DEV: Record<ControlKind, { label: () => string; icon: Icon }> = {
  tablet: { label: () => t('Tablet'), icon: Tablet },
  touch: { label: () => t('Touch screen'), icon: Monitor },
  deck: { label: () => 'Stream Deck', icon: Grid2x2 },
};

function Devices({ s, edit, g, live, app }: { s: StudioDoc; edit: Edit; g: Graph; live: Live | null; app: string }) {
  const [step, setStep] = useState<Step>('test');
  const stations = useResource<StationsState>('/api/stations', 'rooms', { ms: 15000 });
  const posts = stations.data?.stations ?? [];
  noteNames(posts.map((x) => [x.id, x.name] as const));
  const now = live?.studios[s.id];
  const first = s.cameras.map((c) => g.nodes.find((n) => n.id === c.source)).find((n) => n?.type === 'source' && n.preview);
  const pic = first?.type === 'source' ? first.preview : null;
  const add = (e: React.MouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu(
      { clientX: r.left, clientY: r.bottom + 4 },
      (Object.keys(DEV) as ControlKind[]).map((k) => {
        const I = DEV[k].icon;
        return { label: DEV[k].label(), icon: <I size={14} />, onClick: () => edit((x) => void x.controls.push({ id: newId('d'), kind: k, name: `${DEV[k].label()}${x.controls.some((y) => y.kind === k) ? ` ${x.controls.filter((y) => y.kind === k).length + 1}` : ''}`, station: '', address: '' })) };
      }),
    );
  };
  const online = (c: Control) => {
    if (c.kind === 'deck') return now?.controls?.[c.id]?.online ?? false;
    return Date.now() - (posts.find((x) => x.id === c.station)?.lastSeen ?? 0) < 120000;
  };
  const url = now?.screen?.url ?? '';
  return (
    <LivePreview.Provider value>
      <div className="sd-hw">
        <MixerCard s={s} edit={edit} g={g} live={live} />
        <RecordersCard s={s} edit={edit} live={live} app={app} />
      </div>
      <div className="sd-step">
        <Segmented
          value={step}
          options={[
            { value: 'test', label: t('During the tests') },
            { value: 'rec', label: t('During the recording') },
          ]}
          onChange={setStep}
        />
      </div>
      <div className="sd-hw">
        <section>
          <header>
            <b>{t('Control')}</b>
            <span className="st-spacer" />
            <Button size="sm" variant="ghost" icon={<Plus size={13} />} onClick={add}>
              {t('Add')}
            </Button>
          </header>
          <div className="sd-devs">
            {s.controls.map((c) => {
              const set = (fn: (c: Control) => void) => edit((x) => void x.controls.filter((y) => y.id === c.id).forEach(fn));
              const plug = now?.controls?.[c.id];
              const ready = c.kind === 'deck' ? !!c.address : !!c.station;
              return (
                <article key={c.id} className="sd-dev">
                  <div className="sd-stage">{c.kind === 'deck' ? <Deck s={s} step={step} /> : <Guide s={s} step={step} pic={pic} touch={c.kind === 'touch'} />}</div>
                  <footer>
                    <span className="sd-name">
                      <input aria-label={t('Name')} value={c.name} maxLength={60} onChange={(e) => set((x) => void (x.name = e.target.value))} />
                    </span>
                    {ready && <FlowPill s={online(c) ? 'active' : 'off'} cause={online(c) ? '' : t('Offline')} />}
                    <IconButton
                      tip={t('Remove')}
                      ghost
                      icon={<Trash2 size={14} />}
                      onClick={async () => {
                        if (await confirmDialog({ title: t('Remove {name}?', { name: c.name }), confirm: t('Remove'), danger: true })) edit((x) => void (x.controls = x.controls.filter((y) => y.id !== c.id)));
                      }}
                    />
                  </footer>
                  <div className="sd-out">
                    {c.kind === 'deck' ? (
                      <Field label={t('Address')} hint={plug?.online ? plug.detail : plug?.error}>
                        <input className="st-mono" placeholder="10.0.0.30" value={c.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
                      </Field>
                    ) : (
                      <Field label={t('Station')}>
                        <Dropdown value={c.station} placeholder={t('Choose a station')} options={[{ value: '', label: posts.length ? t('None') : t('No declared station') }, ...posts.map((x) => ({ value: x.id, label: x.name, sub: x.room }))]} onChange={(v) => set((x) => void (x.station = v))} />
                      </Field>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        </section>
        <section>
          <header>
            <b>{t('Return screen')}</b>
          </header>
          <article className="sd-dev ret">
            <div className="sd-stage">
              <Return s={s} step={step} pic={pic} />
            </div>
            <footer>
              <span className="sd-name">
                <b>{step === 'test' ? t('Picture of the person tested') : 'PGM'}</b>
              </span>
              {s.screen === 'web' && <FlowPill s={now?.screen?.online ? 'active' : 'off'} cause={now?.screen?.online ? '' : t('Offline')} />}
            </footer>
            <div className="sd-out two">
              <Field label={t('Connection')}>
                <Dropdown
                  value={s.screen}
                  options={[
                    { value: 'web', label: t('Web address'), sub: t('A full-screen browser') },
                    { value: 'output', label: t('Output of the server'), sub: 'SDI, NDI, 2110' },
                  ]}
                  onChange={(v) => edit((x) => void (x.screen = v as StudioDoc['screen']))}
                />
              </Field>
              {s.screen === 'web' ? (
                <Field label={t('Address')}>
                  <span className="sd-copy">
                    <input readOnly className="st-mono" value={url} placeholder={app ? t('After saving') : ''} />
                    <IconButton tip={t('Copy')} ghost disabled={!url} icon={<Copy size={14} />} onClick={() => void copyText(url).then(() => toast(t('Copied')))} />
                  </span>
                </Field>
              ) : (
                <Field label={t('Output')}>
                  <Dropdown value={s.output} placeholder={t('Choose an output')} options={destOptions(g, s.output)} onChange={(v) => edit((x) => void (x.output = v))} />
                </Field>
              )}
            </div>
          </article>
        </section>
      </div>
    </LivePreview.Provider>
  );
}

/** Les sorties libres du serveur qui ont une image, et celle déjà prise. */
function destOptions(g: Graph, now: string) {
  const busy = new Set(g.links.map((l) => l.to));
  const l = g.nodes.filter((n): n is DestNode => n.type === 'destination' && !n.audioOnly && (n.id === now || !busy.has(n.id)));
  return [{ value: '', label: t('None'), sub: '' }, ...kindsOf(l, DST_KINDS).flatMap((k) => l.filter((n) => n.kind === k).map((n) => ({ value: n.id, label: n.label, sub: KIND_LABEL[k] ?? k })))];
}

type Key = [Icon, string, string?] | null;
/** Les touches d'un Stream Deck de 15, avec les personnes et les caméras du studio. */
function Deck({ s, step }: { s: StudioDoc; step: Step }) {
  const cams = s.cameras.slice(0, 4);
  const pad = (l: Key[], n: number) => [...l, ...Array<Key>(Math.max(0, n - l.length)).fill(null)].slice(0, n);
  const keys: Key[] =
    step === 'test'
      ? [[Clapperboard, t('Show')], ...pad(cams.map((c, i): Key => [Mic, c.name, i === 0 ? 'ok' : i === 1 ? 'now' : '']), 9), null, null, [Zap, t('Take now')], [Radio, t('Go live')], [Circle, t('Begin'), 'rec']]
      : [[Clock, '44:50'], ...pad(cams.map((c, i): Key => [Video, c.name, i === 0 ? 'now' : '']), 9), null, [Zap, t('Auto'), 'on'], [Bookmark, t('Good moment')], [RotateCcw, t('Do it again')], [Square, t('Finish'), 'rec']];
  return (
    <div className="sd-deck" aria-hidden="true">
      <div>
        {keys.map((k, i) => {
          if (!k) return <i key={i} />;
          const [I, label, c = ''] = k;
          return (
            <span key={i} className={c}>
              <I size={17} />
              <em>{label}</em>
            </span>
          );
        })}
      </div>
    </div>
  );
}

const Pic = ({ src }: { src?: string | null }) => (src ? <Preview src={src} on empty="" /> : <span className="sd-nopic" />);

/** La tablette ou l'écran tactile : la page du guide, en petit. */
function Guide({ s, step, pic, touch }: { s: StudioDoc; step: Step; pic?: string | null; touch: boolean }) {
  const who = s.cameras[0]?.name ?? '';
  return (
    <span className={`sd-tab${touch ? ' touch' : ''}`} aria-hidden="true">
      <span className="sd-gd">
        <span className="sd-gd-steps">{[0, 1, 2, 3].map((i) => <i key={i} className={i < (step === 'test' ? 2 : 3) ? 'ok' : i === (step === 'test' ? 2 : 3) ? 'on' : ''} />)}</span>
        <span className="sd-gd-pic">
          <Pic src={pic} />
          {step === 'rec' && <em className="sd-rec"><i />00:10</em>}
        </span>
        {step === 'test' ? (
          <span className="sd-gd-say">
            <b>{who}</b>
            <span className="sd-vu"><i style={{ width: '62%' }} /></span>
          </span>
        ) : (
          <span className="sd-gd-row">{s.cameras.slice(0, 4).map((c, i) => <b key={c.id} className={i === 0 ? 'on' : ''}>{c.name}</b>)}</span>
        )}
      </span>
    </span>
  );
}

/** L'écran de contrôle. */
function Return({ s, step, pic }: { s: StudioDoc; step: Step; pic?: string | null }) {
  return (
    <div className="sd-ret" aria-hidden="true">
      <Pic src={pic} />
      {step === 'test' ? (
        <div className="sd-say">
          <small>{s.cameras[0]?.name ?? ''}</small>
          <b>{t('Say your name and your role')}</b>
        </div>
      ) : (
        <>
          <span className="sd-rec">
            <i />
            {t('Shoot')}
          </span>
          <span className="sd-left">
            <b>00:10</b>
            <b>44:50</b>
          </span>
        </>
      )}
    </div>
  );
}
