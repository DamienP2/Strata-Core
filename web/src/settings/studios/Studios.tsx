// L'onglet Studios du plugin qui les fait tourner (`[studios]`). Chaque studio est un lieu : ses réglages (son nom,
// son numéro, son équipement, les adresses de ses trois pages), ses caméras, son audio, ses appareils (son mélangeur, ce qui enregistre, ce qui le commande, son écran de contrôle),
// ses flux (son bloc du Routage), et ce qui se passe quand on l'allume et l'éteint. Rien n'est écrit tout de suite :
// chaque changement attend l'« Enregistrer » du Core (le réglage `studios`), sauf dans Flux, qui est le
// Routage.
import { useEffect, useMemo, useState, type ComponentType } from 'react';
import { Bookmark, Circle, Clapperboard, Clock, Copy, Ellipsis, ExternalLink, Grid2x2, Mic, Monitor, Plus, Radio, RotateCcw, SlidersHorizontal, Square, Tablet, Trash2, Video, Zap } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, openContextMenu, Segmented, t, Tabs, tn, toast } from '@strata/ui';
import { copyText } from '../../copy';
import { usePending } from '../../changes/store';
import { useRememberedTab } from '../../remember';
import { useResource } from '../../resource';
import { FlowsTab, type Shape } from '../AppFlows';
import { FlowPill } from '../flowState';
import { Preview } from '../hardware/Inputs';
import type { AppInfo } from '../Library';
import { LivePreview } from '../live';
import { KIND_LABEL, DST_KINDS, kindsOf, type DestNode, type Graph } from '../routing/model';
import type { StationsState } from '../stations/model';
import { noteNames, snapDoc } from './data';
import { MixerCard, Password, RecordersCard, Seen } from './Gear';
import { blank, freeNumber, newId, unlinked, type CameraDoc, type Control, type ControlKind, type Live, type Plug, type StudioDoc, type StudiosDoc, type StudiosState } from './model';
import { LightsTab } from './Lights';
import { SetTab } from './Set';
import { AudioTab } from './Audio';
import { CallBlock } from './Calls';
import { Equipment } from './Equipment';
import { studioCard, withoutCall } from './flux';
import { Link } from './Link';
import { PowerTab } from './Power';
import { sourceOptions } from './sources';
import './studios.css';

type Icon = ComponentType<{ size?: number }>;
const TABS = ['reglages', 'cameras', 'audio', 'plateau', 'appareils', 'lumieres', 'flux', 'allumage'] as const;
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
    // Un plugin d'avant garde ses entrées lui-même.
    const old = graph.data?.nodes.some((n) => n.type === 'plugin' && n.plugin === app.id && n.multiple);
    p.edit((d) => void d.studios.push({ ...blank(id, number, `Studio ${number}`), ...(old ? { lines: null } : {}) }));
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
            <Tabs
              label={s.name}
              value={tab}
              onChange={setTab}
              items={[
                { id: 'reglages', label: t('Settings') },
                { id: 'cameras', label: t('Cameras') },
                ...(s.lines ? [{ id: 'audio' as const, label: 'Audio' }] : []),
                { id: 'plateau', label: t('Set') },
                { id: 'appareils', label: t('Devices') },
                { id: 'lumieres', label: t('Lights') },
                { id: 'flux', label: t('Flows') },
                { id: 'allumage', label: t('Start and end') },
              ]}
            />
            <IconButton tip={t('More')} ghost icon={<Ellipsis size={16} />} onClick={(e: React.MouseEvent) => menu(e, s)} />
          </div>
          {tab === 'reglages' && <Place s={s} p={p} edit={edit} live={live.data} saved={saved} all={doc.studios} g={graph.data} />}
          {tab === 'audio' && <AudioTab s={s} edit={edit} g={graph.data} saved={saved} />}
          {tab === 'cameras' && <Cameras s={s} edit={edit} g={graph.data} live={live.data} />}
          {tab === 'plateau' && <SetTab s={s} edit={edit} />}
          {tab === 'appareils' && <Devices s={s} edit={edit} g={graph.data} live={live.data} app={app.id} />}
          {tab === 'lumieres' && <LightsTab s={s} edit={edit} live={live.data} />}
          {tab === 'allumage' && <PowerTab s={s} edit={edit} live={live.data} />}
          {tab === 'flux' && (saved ? <Flux app={app} s={s} /> : <p className="st-muted">{t('Save the studio to see its flows.')}</p>)}
        </section>
      )}
    </div>
  );
}

// ---------- Ses flux ----------

function Flux({ app, s }: { app: Pick<AppInfo, 'id' | 'name'>; s: StudioDoc }) {
  const as = useMemo<Shape | undefined>(
    () =>
      s.lines
        ? {
            shape: (m) => ({ ...m, plugins: m.plugins.map((p) => (p.plugin === app.id && p.block === s.id ? studioCard(p, s) : p)) }),
            trim: withoutCall,
            below: (m) => <CallBlock s={s} app={app.id} m={m} />,
          }
        : undefined,
    [app.id, s],
  );
  return <FlowsTab app={app} block={s.id} as={as} />;
}

// ---------- Le lieu ----------

/** Un nombre qu'on tape : le champ peut rester vide un instant. */
function Count({ value, most, onChange }: { value: number; most: number; onChange: (n: number) => void }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  return (
    <input
      value={text}
      inputMode="numeric"
      maxLength={3}
      onChange={(e) => {
        const v = e.target.value.replace(/\D/g, '');
        setText(v);
        if (Number(v) > 0 && Number(v) <= most) onChange(Number(v));
      }}
      onBlur={() => setText(String(value))}
    />
  );
}

function Place({ s, p, edit, live, saved, all, g }: { s: StudioDoc; p: Pend; edit: Edit; live: Live | null; saved: boolean; all: StudioDoc[]; g: Graph }) {
  const at = (...path: (string | { id: string })[]) => ['studios', { id: s.id }, ...path];
  const now = live?.studios[s.id];
  const row = (I: Icon, name: string, x: { online?: boolean; url?: string } | undefined) => (
    <div className="sd-url">
      <I size={18} />
      <span>
        <b>{name}</b>
        {x?.url && <small className={x.online ? 'ok' : ''}>{x.online ? t('studios|Open') : t('studios|Closed')}</small>}
      </span>
      <code>{x?.url || (saved ? t('The plugin does not answer') : t('After saving'))}</code>
      <IconButton tip={t('Copy')} ghost disabled={!x?.url} icon={<Copy size={15} />} onClick={() => void copyText(x!.url!).then(() => toast(t('Copied')))} />
      <IconButton tip={t('Open')} ghost disabled={!x?.url} icon={<ExternalLink size={15} />} onClick={() => window.open(x!.url, '_blank', 'noopener')} />
    </div>
  );
  return (
    <>
      <section>
        <h3 className="sd-h">{t('The place')}</h3>
        <div className="sd-id">
          <Field label={t('Name')} {...p.mark(at('name'))}>
            <input value={s.name} maxLength={60} onChange={(e) => edit((x) => void (x.name = e.target.value))} />
          </Field>
          <Field label={t('Number')} {...p.mark(at('number'))}>
            <Count value={s.number} most={999} onChange={(n) => edit((x) => void (x.number = n))} />
          </Field>
        </div>
      </section>
      <section>
        <h3 className="sd-h">{t('Equipment')}</h3>
        <Equipment s={s} all={all} edit={edit} g={g} />
      </section>
      <section>
        <h3 className="sd-h">{t('Its addresses')}</h3>
        {row(SlidersHorizontal, t('studios|Control room'), now?.desk)}
        {row(Tablet, t('studios|Control'), now?.page)}
        {row(Monitor, t('Return screen'), now?.screen)}
        <p className="sd-note">{t('They open without signing in on a registered station (Operation › Stations).')}</p>
      </section>
    </>
  );
}

// ---------- Ses caméras ----------

function Cameras({ s, edit, g, live }: { s: StudioDoc; edit: Edit; g: Graph; live: Live | null }) {
  if (!s.cameras.length) return <p className="st-muted">{t('No camera. Their number is in Settings.')}</p>;
  return (
    <LivePreview.Provider value>
      <div className="sd-grid">
        {s.cameras.map((c, i) => (
          <Cam key={c.id} c={c} n={i + 1} g={g} plug={live?.studios[s.id]?.cameras?.[c.id]} set={(fn) => edit((x) => void x.cameras.filter((y) => y.id === c.id).forEach(fn))} />
        ))}
      </div>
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

function Cam({ c, n, g, plug, set }: { c: CameraDoc; n: number; g: Graph; plug?: Plug; set: (fn: (c: CameraDoc) => void) => void }) {
  return (
    <article className="sd-cam">
      <div className="sd-shot">
        <Picture g={g} source={c.source} icon={Video} />
        <em className="sd-n">{n}</em>
        <Link g={g} source={c.source} />
      </div>
      <div className="sd-row">
        <input aria-label={t('Name')} value={c.name} maxLength={60} onChange={(e) => set((x) => void (x.name = e.target.value))} />
        <Segmented
          value={c.kind}
          options={[
            { value: 'ptz', label: t('Motorized') },
            { value: 'fixed', label: t('Fixed') },
          ]}
          onChange={(v) => set((x) => void (x.kind = v))}
        />
      </div>
      <Field label={t('Picture')}>
        <Dropdown value={c.source} placeholder={t('Choose a source')} options={sourceOptions(g, c.source)} onChange={(v) => set((x) => void (x.source = v))} />
      </Field>
      {c.kind === 'ptz' && (
        <>
          <h4>
            {t('VISCA control')}
            {c.address && <Seen plug={plug} />}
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
          {c.address && (plug?.error ? <small className="sd-err">{plug.error}</small> : plug?.online && <small className="st-muted">{plug.detail}</small>)}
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
  return (
    <LivePreview.Provider value>
      <div className="sd-hw">
        <MixerCard s={s} edit={edit} g={g} live={live} app={app} />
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
              {s.screen === 'output' && (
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
        <span className="sd-gd-steps">{[0, 1, 2, 3, 4, 5].map((i) => <i key={i} className={i < (step === 'test' ? 4 : 5) ? 'ok' : i === (step === 'test' ? 4 : 5) ? 'on' : ''} />)}</span>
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
