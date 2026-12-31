// L'onglet Réglages d'un studio : son nom, son numéro, les adresses de ses trois pages, ce qui le commande, et ce que
// fait chaque appareil quand on l'allume et quand on l'éteint.
import { useEffect, useState } from 'react';
import { Copy, ExternalLink, Grid2x2, Monitor, Plus, Power, SlidersHorizontal, Tablet, Trash2 } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, openContextMenu, t, toast } from '@strata/ui';
import { copyText } from '../../copy';
import { useResource } from '../../resource';
import { FlowPill } from '../flowState';
import type { StationsState } from '../stations/model';
import { noteNames } from './data';
import { newId, type Control, type ControlKind } from './model';
import { Answer, Opened, picOf, Test, Top, tryIt, type Icon, type Said, type Tab } from './parts';
import { PowerTab } from './Power';
import { Preview } from '../hardware/Inputs';

/** Un nombre qu'on tape : le champ peut rester vide un instant. */
function Num({ value, most, onChange }: { value: number; most: number; onChange: (n: number) => void }) {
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

/** Une page du studio : ouverte sur un poste ou non, et si elle répond. */
function Page({ tab, icon: I, name, x, pic }: { tab: Tab; icon: Icon; name: string; x?: { online?: boolean; url?: string }; pic?: string | null }) {
  const [said, setSaid] = useState<Said | null>(null);
  const url = x?.url;
  const path = url ? new URL(url, location.href).pathname : '';
  const test = () =>
    void tryIt(tab.s.id, 'page', '', { path }).then((r) => setSaid(r.ok ? { ok: true, text: t('Answers in {n}', { n: r.text }) } : r));
  return (
    <div className="sx-url">
      <span className="sx-mini">{pic ? <Preview src={pic} on empty="" /> : <I size={18} />}</span>
      <span>
        <b>{name}</b>
        <code>{path ? path : tab.saved ? t('The plugin does not answer') : t('After saving')}</code>
        <Answer said={said} />
      </span>
      {url && <Opened on={!!x?.online} />}
      <Button size="sm" disabled={!url} onClick={test}>
        {t('Test')}
      </Button>
      <IconButton tip={t('Copy')} ghost disabled={!url} icon={<Copy size={15} />} onClick={() => void copyText(url!).then(() => toast(t('Copied')))} />
      <IconButton tip={t('Open')} ghost disabled={!url} icon={<ExternalLink size={15} />} onClick={() => window.open(url, '_blank', 'noopener')} />
    </div>
  );
}

const DEV: Record<ControlKind, { label: () => string; icon: Icon }> = {
  tablet: { label: () => t('Tablet'), icon: Tablet },
  touch: { label: () => t('Touch screen'), icon: Monitor },
  deck: { label: () => 'Stream Deck', icon: Grid2x2 },
};

/** Ce qui commande le studio depuis le plateau. */
function Controls(tab: Tab) {
  const { s, edit, live } = tab;
  const stations = useResource<StationsState>('/api/stations', 'rooms', { ms: 15000 });
  const posts = stations.data?.stations ?? [];
  noteNames(posts.map((x) => [x.id, x.name] as const));
  const now = live?.studios[s.id]?.controls;
  const add = (e: React.MouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu(
      { clientX: r.left, clientY: r.bottom + 4 },
      (Object.keys(DEV) as ControlKind[]).map((k) => {
        const I = DEV[k].icon;
        const n = s.controls.filter((y) => y.kind === k).length;
        return { label: DEV[k].label(), icon: <I size={14} />, onClick: () => edit((x) => void x.controls.push({ id: newId('d'), kind: k, name: `${DEV[k].label()}${n ? ` ${n + 1}` : ''}`, station: '', address: '' })) };
      }),
    );
  };
  return (
    <section>
      <Top title={t('Controls of the set')}>
        <Button size="sm" icon={<Plus size={13} />} onClick={add}>
          {t('Add')}
        </Button>
      </Top>
      {!s.controls.length && <p className="st-muted">{t('No tablet nor Stream Deck.')}</p>}
      {s.controls.map((c) => {
        const set = (fn: (c: Control) => void) => edit((x) => void x.controls.filter((y) => y.id === c.id).forEach(fn));
        const deck = c.kind === 'deck';
        const seen = posts.find((x) => x.id === c.station)?.lastSeen ?? 0;
        const on = deck ? !!now?.[c.id]?.online : Date.now() - seen < 120000;
        const I = DEV[c.kind].icon;
        return (
          <div key={c.id} className="sx-ctl">
            <I size={17} />
            <input aria-label={t('Name')} value={c.name} maxLength={60} onChange={(e) => set((x) => void (x.name = e.target.value))} />
            {deck ? (
              <input className="st-mono" aria-label={t('Address')} placeholder="10.0.0.30" value={c.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            ) : (
              <Dropdown value={c.station} placeholder={t('Choose a station')} options={[{ value: '', label: posts.length ? t('None') : t('No declared station') }, ...posts.map((x) => ({ value: x.id, label: x.name }))]} onChange={(v) => set((x) => void (x.station = v))} />
            )}
            {(deck ? c.address : c.station) ? <FlowPill s={on ? 'active' : 'fault'} cause={on ? '' : t('no answer')} /> : <span className="core-fl-pill wait">{t('To set up')}</span>}
            {deck && <Test tab={tab} what="deck" id={c.id} body={{ address: c.address }} off={!c.address} />}
            <IconButton
              tip={t('Remove')}
              ghost
              icon={<Trash2 size={14} />}
              onClick={async () => {
                if (await confirmDialog({ title: t('Remove {name}?', { name: c.name }), confirm: t('Remove'), danger: true })) edit((x) => void (x.controls = x.controls.filter((y) => y.id !== c.id)));
              }}
            />
          </div>
        );
      })}
    </section>
  );
}

export function PlaceTab({ mark, tab }: { tab: Tab } & { mark: (field: 'name' | 'number') => object }) {
  const { s, edit, g, live, app, saved } = tab;
  const now = live?.studios[s.id];
  const [said, setSaid] = useState<Said | null>(null);
  const run = async (what: 'on' | 'off') => {
    const ok = await confirmDialog(what === 'on' ? { title: t('Turn {name} on?', { name: s.name }), message: t('Its lights, its cameras and its devices start.'), confirm: t('studios|Turn on') } : { title: t('Turn {name} off?', { name: s.name }), message: t('Everything goes back to its basic state.'), confirm: t('studios|Turn off') });
    if (ok) setSaid(await tryIt(s.id, what));
  };
  const pgm = now?.screen?.online ? picOf(g, `o:${app}/ch:${s.id === 'studio' ? '' : `${s.id}.`}pgm`) : null;
  return (
    <div className="sx-two">
      <div>
        <section>
          <Top title={t('The place')} />
          <div className="sd-id">
            <Field label={t('Name')} {...mark('name')}>
              <input value={s.name} maxLength={60} onChange={(e) => edit((x) => void (x.name = e.target.value))} />
            </Field>
            <Field label={t('Number')} {...mark('number')}>
              <Num value={s.number} most={999} onChange={(n) => edit((x) => void (x.number = n))} />
            </Field>
          </div>
        </section>
        <section>
          <Top title={t('Its addresses')} />
          <Page tab={tab} icon={SlidersHorizontal} name={t('studios|Control room')} x={now?.desk} />
          <Page tab={tab} icon={Tablet} name={t('studios|Control')} x={now?.page} />
          <Page tab={tab} icon={Monitor} name={t('Return screen')} x={now?.screen} pic={pgm} />
          <p className="sd-note">{t('They open without signing in on a registered station (Operation › Stations).')}</p>
        </section>
        <Controls {...tab} />
      </div>
      <section>
        <Top title={t('Start and end')}>
          <Answer said={said} />
          <Button size="sm" icon={<Power size={13} />} disabled={!saved} onClick={() => void run('on')}>
            {t('studios|Turn on')}
          </Button>
          <Button size="sm" disabled={!saved} onClick={() => void run('off')}>
            {t('studios|Turn off')}
          </Button>
        </Top>
        <PowerTab s={s} edit={edit} live={live} />
      </section>
    </div>
  );
}
