// L'onglet Écrans d'un studio : l'écran de contrôle et ceux du plateau, ce qu'ils montrent, leur sortie ; pour ceux qui sont
// sur le réseau, de quoi les allumer, les éteindre et choisir leur entrée.
import { useState } from 'react';
import { Monitor, MonitorCheck, Network, Power, PowerOff } from 'lucide-react';
import { Button, Dropdown, Field, Segmented, Switch, t } from '@strata/ui';
import { DST_KINDS, KIND_LABEL, kindsOf, type DestNode, type Graph } from '../routing/model';
import { chanPort, noNet, type StudioDoc } from './model';
import { Answer, Card, Name, Opened, Password, picOf, Shot, Test, TestAll, Top, tryIt, type Said, type Tab } from './parts';
import type { Net, ScreenDoc } from './plateau/set';
import { SendTo } from './Sends';

const BRANDS = [
  { value: 'samsung', label: 'Samsung' },
  { value: 'lg', label: 'LG' },
  { value: 'sony', label: 'Sony Bravia' },
  { value: 'pjlink', label: 'PJLink', sub: 'NEC, Panasonic, Epson…' },
];
const PLUGS = ['hdmi1', 'hdmi2', 'hdmi3', 'hdmi4', 'dp', 'sdi'];
const plugName = (p: string) => (p === 'dp' ? 'DisplayPort' : p === 'sdi' ? 'SDI' : p.toUpperCase().replace('HDMI', 'HDMI '));

/** La commande d'un écran par le réseau, à activer si besoin. */
function Remote({ tab, id, n, set }: { tab: Tab; id: string; n: Net; set: (fn: (n: Net) => void) => void }) {
  const [said, setSaid] = useState<Said | null>(null);
  const [busy, setBusy] = useState(false);
  const off = !tab.saved || !n.address || busy;
  const tell = async (what: string) => {
    setBusy(true);
    setSaid(await tryIt(tab.s.id, what, id, n));
    setBusy(false);
  };
  // Le code d'une télé, le mot de passe d'un écran PJLink ; les autres n'en ont pas.
  const key = n.brand === 'sony' ? t('Pre-shared key') : n.brand === 'pjlink' ? t('Password') : '';
  return (
    <div className={`sx-net${n.on ? ' on' : ''}`}>
      <header>
        <Network size={14} />
        <b>{t('Network control')}</b>
        <Switch checked={n.on} title={t('Network control')} onChange={(on) => set((x) => ((x.on = on), (x.brand ||= 'samsung')))} />
      </header>
      {n.on && (
        <>
          <div className="sd-two">
            <Field label={t('Brand')}>
              <Dropdown value={n.brand} options={BRANDS} onChange={(v) => set((x) => void (x.brand = v))} />
            </Field>
            <Field label={t('Address')}>
              <input className="st-mono" placeholder="10.0.0.71" value={n.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            </Field>
            <Field label={t('Input of the screen')}>
              <Dropdown value={n.input} options={[{ value: '', label: t('Leave as it is') }, ...PLUGS.filter((p) => n.brand !== 'sony' || p.startsWith('hdmi')).map((p) => ({ value: p, label: plugName(p) }))]} onChange={(v) => set((x) => void (x.input = v))} />
            </Field>
            {key && (
              <Field label={key}>
                <Password value={n.key} onChange={(v) => set((x) => void (x.key = v))} />
              </Field>
            )}
          </div>
          <div className="sx-test">
            <Button size="sm" icon={<Power size={13} />} disabled={off} onClick={() => void tell('screen-on')}>
              {t('studios|Turn on')}
            </Button>
            <Button size="sm" icon={<PowerOff size={13} />} disabled={off} onClick={() => void tell('screen-off')}>
              {t('studios|Turn off')}
            </Button>
            {n.input && (
              <Button size="sm" disabled={off} onClick={() => void tell('screen-input')}>
                {plugName(n.input)}
              </Button>
            )}
            <Answer said={said} />
          </div>
          <Test tab={tab} what="screen" id={id} body={n} off={!n.address} />
        </>
      )}
    </div>
  );
}

/** Les sorties libres du serveur qui ont une image, et celle déjà prise. */
function destOptions(g: Graph, now: string) {
  const busy = new Set(g.links.map((l) => l.to));
  const l = g.nodes.filter((n): n is DestNode => n.type === 'destination' && !n.audioOnly && (n.id === now || !busy.has(n.id)));
  return [{ value: '', label: t('None'), sub: '' }, ...kindsOf(l, DST_KINDS).flatMap((k) => l.filter((n) => n.kind === k).map((n) => ({ value: n.id, label: n.label, sub: KIND_LABEL[k] ?? k })))];
}

function Return(tab: Tab) {
  const { s, edit, g, live, app, saved } = tab;
  const now = live?.studios[s.id]?.screen;
  const own = s.screen === 'output' && s.output;
  return (
    <Card shot={<Shot src={saved ? picOf(g, chanPort(app, s.id, own ? 'screen' : 'pgm')) : null} n="R" icon={Monitor} pill={s.screen === 'web' && now ? <Opened on={!!now.online} /> : undefined} />}>
      <div className="sd-row">
        <b>{t('Return screen')}</b>
      </div>
      <Field label={t('Connected by')}>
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
      <Remote tab={tab} id="" n={s.back} set={(fn) => edit((x) => fn(x.back))} />
    </Card>
  );
}

function Wall({ x: w, n, tab }: { x: ScreenDoc; n: number; tab: Tab }) {
  const { s, edit, g, app, saved } = tab;
  const set = (fn: (x: ScreenDoc) => void) => edit((x) => x.set.screens.filter((y) => y.id === w.id).forEach(fn));
  const ch = `set-${w.id}`;
  return (
    <Card shot={<Shot src={saved ? picOf(g, chanPort(app, s.id, ch)) : null} n={n} icon={Monitor} tall={w.tall} />}>
      <Name value={w.name} onChange={(v) => set((x) => void (x.name = v))}>
        <Segmented
          value={w.tall ? 'tall' : 'wide'}
          options={[
            { value: 'wide', label: '16:9' },
            { value: 'tall', label: '9:16' },
          ]}
          onChange={(v) => set((x) => void (x.tall = v === 'tall'))}
        />
      </Name>
      <div className="sd-two">
        <SendTo tab={tab} ch={ch} label={t('Output')} one />
        <Field label={t('At rest')}>
          <Dropdown
            value={w.back}
            options={[
              { value: '', label: t('Background of the show') },
              { value: 'black', label: t('Black') },
            ]}
            onChange={(v) => set((x) => void (x.back = v))}
          />
        </Field>
      </div>
      <Remote tab={tab} id={w.id} n={w.net ?? noNet()} set={(fn) => set((x) => fn((x.net ??= noNet())))} />
    </Card>
  );
}

export function ScreensTab(tab: Tab) {
  const { s, saved } = tab;
  return (
    <section>
      <Top title={t('Set screens')} k="screens" tab={tab}>
        {s.set.screens.length > 0 && <Find tab={tab} off={!saved} />}
        {(s.back.on || s.set.screens.some((x) => x.net?.on)) && <TestAll />}
      </Top>
      <div className="sx-cards">
        <Return {...tab} />
        {s.set.screens.map((x, i) => (
          <Wall key={x.id} x={x} n={i + 1} tab={tab} />
        ))}
      </div>
    </section>
  );
}

/** Chaque écran dit son nom un moment. */
function Find({ tab, off }: { tab: Tab; off: boolean }) {
  const [said, setSaid] = useState<Said | null>(null);
  return (
    <>
      <Answer said={said} />
      <Button size="sm" icon={<MonitorCheck size={14} />} disabled={off} onClick={() => void tryIt(tab.s.id, 'walls').then(setSaid)}>
        {t('Find')}
      </Button>
    </>
  );
}
