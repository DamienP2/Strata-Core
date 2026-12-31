// L'onglet Calls d'un studio : ses canaux de Strata Call, qui y est, qui attend ; puis ce que reçoit chaque invité, l'image
// et le son sans sa voix (N-1) séparés : un trait par lien.
import { useLayoutEffect, useRef, useState } from 'react';
import { AudioLines, ExternalLink, User, Video, Zap } from 'lucide-react';
import { Button, Dropdown, Field, openContextMenu, t, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { useResource } from '../../resource';
import { PluginIcon } from '../hardware/Dest';
import { Preview } from '../hardware/Inputs';
import { open, type AppInfo } from '../Library';
import { Vu, useLevels } from './Audio';
import { callOf, linesOf, outsOf, type LineDoc } from './model';
import { Card, Name, picOf, Shot, Top, type Tab } from './parts';

interface Guest {
  id: string;
  name: string;
}
interface CallState {
  channels: { n: number; guest: Guest | null }[];
  waiting: Guest[];
}

/** Le bouton qui ouvre un plugin. */
export function OpenApp({ id, name }: { id: string; name: string }) {
  const apps = useResource<{ apps: AppInfo[] }>('/api/apps', 'apps', { quiet: true });
  const info = apps.data?.apps.find((a) => a.id === id);
  return info ? (
    <Button size="sm" icon={<ExternalLink size={13} />} onClick={() => open(info)}>
      {t('Open {name}', { name })}
    </Button>
  ) : null;
}

function Face({ g }: { g: Guest }) {
  const [n, setN] = useState(0);
  const [bad, setBad] = useState(false);
  // Une image par seconde, la suivante quand la précédente est là.
  const next = () => setTimeout(() => setN((x) => x + 1), 1000);
  return bad ? (
    <span className="sd-pic">
      <User size={24} />
    </span>
  ) : (
    <span className="core-input-pic">
      <img src={`/api/studios/calls/${encodeURIComponent(g.id)}/snap?n=${n}`} alt="" onLoad={next} onError={() => (setBad(true), setTimeout(() => setBad(false), 4000))} />
    </span>
  );
}

function Call({ l, n, tab, st, reload }: { l: LineDoc; n: number; tab: Tab; st: CallState | null; reload: () => void }) {
  const { edit, g, all } = tab;
  const ch = callOf(l.source);
  const guest = st?.channels.find((c) => String(c.n) === ch)?.guest;
  const call = g.nodes.find((x) => x.type === 'plugin' && x.plugin === 'call');
  const taken = new Set(all.flatMap((x) => linesOf(x, 'call')).filter((x) => x.id !== l.id).map((x) => x.source));
  const channels = call?.type === 'plugin' ? call.outputs.filter((o) => /^\d+$/.test(callOf(o.port))) : [];
  const set = (fn: (l: LineDoc) => void) => edit((x) => x.lines?.filter((y) => y.id === l.id).forEach(fn));
  const take = (w: Guest) => void api('POST', '/api/studios/calls', { guest: w.id, ch: Number(ch) }).then(reload, (e) => toast(friendly(e), 'error'));
  const waiting = st?.waiting ?? [];
  const pill = <span className={`core-fl-pill ${!ch ? 'wait' : guest ? 'ok' : ''}`}>{!ch ? t('To link') : guest ? t('On a channel') : t('Free')}</span>;
  return (
    <Card
      shot={
        <Shot src={null} n={n} icon={User} pill={pill}>
          {guest && <Face key={guest.id} g={guest} />}
        </Shot>
      }
    >
      <Name value={l.name} onChange={(v) => set((x) => void (x.name = v))}>
        {guest && <small className="sx-who">{guest.name}</small>}
      </Name>
      <Field label={t('Channel of Strata Call')}>
        <Dropdown value={l.source} placeholder={t('Choose a Call')} options={[{ value: '', label: t('None') }, ...channels.map((o) => ({ value: o.port, label: o.name, disabled: taken.has(o.port) }))]} onChange={(v) => set((x) => void (x.source = v))} />
      </Field>
      {ch && !guest && waiting.length > 0 && (
        <Button size="sm" onClick={(e) => (waiting.length === 1 ? take(waiting[0]) : openContextMenu(e, waiting.map((w) => ({ label: w.name, onClick: () => take(w) }))))}>
          {waiting.length === 1 ? t('Take {name}, who is waiting', { name: waiting[0].name }) : t('Take a guest who is waiting')}
        </Button>
      )}
    </Card>
  );
}

/** Un trait d'un point à l'autre, tels qu'ils sont dans la page. */
function Lines({ links }: { links: [string, string][] }) {
  const svg = useRef<SVGSVGElement>(null);
  const [paths, setPaths] = useState<string[]>([]);
  const key = links.map((l) => l.join('>')).join();
  useLayoutEffect(() => {
    const el = svg.current?.parentElement;
    if (!el) return;
    const draw = () => {
      const o = el.getBoundingClientRect();
      const at = (id: string) => {
        const r = el.querySelector(`[data-port="${CSS.escape(id)}"]`)?.getBoundingClientRect();
        return r && ([r.left + r.width / 2 - o.left, r.top + r.height / 2 - o.top] as const);
      };
      setPaths(
        links.flatMap(([a, b]) => {
          const [p, q] = [at(a), at(b)];
          if (!p || !q) return [];
          const m = (p[0] + q[0]) / 2;
          return [`M${p[0]} ${p[1]}C${m} ${p[1]} ${m} ${q[1]} ${q[0]} ${q[1]}`];
        }),
      );
    };
    draw();
    const ro = new ResizeObserver(draw);
    ro.observe(el);
    return () => ro.disconnect();
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <svg ref={svg} className="sx-wires" aria-hidden="true">
      {paths.map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}

/** Ce que le studio envoie, à gauche ; les entrées de Strata Call, à droite. On touche l'un puis l'autre. */
function Returns(tab: Tab & { st: CallState | null }) {
  const { s, edit, g, app, st } = tab;
  const [held, setHeld] = useState('');
  const levels = useLevels(s.id, tab.saved);
  const calls = linesOf(s, 'call').flatMap((l) => (callOf(l.source) ? [{ l, ch: callOf(l.source) }] : []));
  if (!calls.length) return null;
  const outs = outsOf(g, app, s.id);
  const find = (id: string) => outs.find((o) => o.id === id);
  const pics = [find('pgm'), find('clean')].flatMap((o) => (o ? [o] : []));
  const sounds = calls.flatMap(({ ch }) => (find(`retour-${ch}`) ? [find(`retour-${ch}`)!] : []));
  const icon = (p: string) => {
    const n = g.nodes.find((x) => x.type === 'plugin' && x.plugin === p);
    return n?.type === 'plugin' ? <PluginIcon icon={n.icon} size={16} /> : null;
  };
  const link = (to: string, from: string) => edit((x) => void (from ? (x.sends[to] = from) : delete x.sends[to]));
  const all = () => edit((x) => calls.forEach(({ ch }) => ((x.sends[`i:call/${ch}`] ||= find('pgm')?.port ?? ''), (x.sends[`i:call/a${ch}`] ||= find(`retour-${ch}`)?.port ?? ''))));
  const left = (o: { port: string; name: string; id: string }, sound: boolean) => (
    <button key={o.port} type="button" className={`sx-out${held === o.port ? ' on' : ''}`} aria-pressed={held === o.port} onClick={() => setHeld(held === o.port ? '' : o.port)}>
      {sound ? <AudioLines size={15} /> : <span className="sx-thumb"><Preview src={picOf(g, o.port)!} on empty="" /></span>}
      <b>{sound ? t('N-1 of {name}', { name: o.name.replace(/ N-1$/, '') }) : o.name}</b>
      {sound && <Vu l={levels.outputs[o.id]} />}
      <i data-port={o.port} className={`cl-pt${Object.values(s.sends).includes(o.port) ? ' on' : ''}`} />
    </button>
  );
  const right = (to: string, name: string, sound: boolean) => {
    const from = s.sends[to] ?? '';
    const fits = !held || sounds.some((o) => o.port === held) === sound;
    const choose = (e: React.MouseEvent) => {
      if (held) return fits && (link(to, held), setHeld(''));
      const l = sound ? sounds : pics;
      openContextMenu(e, [...l.map((o) => ({ label: o.name, side: from === o.port ? t('Chosen') : undefined, onClick: () => link(to, o.port) })), 'sep' as const, { label: t('None'), disabled: !from, onClick: () => link(to, '') }]);
    };
    return (
      <button key={to} type="button" className={`sx-in${held && fits ? ' can' : ''}`} disabled={!fits} onClick={choose}>
        <i data-port={to} className={`cl-pt${from ? ' on' : ''}`} />
        {sound ? <AudioLines size={15} /> : <Video size={15} />}
        <b>{name}</b>
        <span className={`core-fl-pill ${from ? 'ok' : 'wait'}`}>{from ? t('studios|Linked') : t('To link')}</span>
      </button>
    );
  };
  const shown = Object.entries(s.sends).filter(([to]) => calls.some(({ ch }) => to === `i:call/${ch}` || to === `i:call/a${ch}`));
  return (
    <section>
      <Top title={t('What each guest receives')}>
        <Button size="sm" icon={<Zap size={13} />} onClick={all}>
          {t('Link everything')}
        </Button>
      </Top>
      <div className="sx-board">
        <Lines links={shown.map(([to, from]) => [from, to])} />
        <div>
          <header>
            {icon(app)}
            <b>{s.name}</b>
          </header>
          <h5>{t('Pictures')}</h5>
          {pics.map((o) => left(o, false))}
          <h5>{t('Sounds')}</h5>
          {sounds.map((o) => left(o, true))}
        </div>
        <span />
        <div>
          <header>
            {icon('call')}
            <b>{t('Inputs of Strata Call')}</b>
          </header>
          {calls.map(({ l, ch }) => [
            <h5 key={l.id}>{[`Call ${ch}`, st?.channels.find((c) => String(c.n) === ch)?.guest?.name].filter(Boolean).join(', ')}</h5>,
            right(`i:call/${ch}`, t('Video'), false),
            right(`i:call/a${ch}`, t('Audio N-1'), true),
          ])}
        </div>
      </div>
    </section>
  );
}

export function CallsTab(tab: Tab) {
  const st = useResource<CallState | null>('/api/studios/calls', undefined, { ms: 2000, quiet: true });
  const rows = linesOf(tab.s, 'call');
  return (
    <>
      <section>
        <Top title="Calls" k="call" tab={tab}>
          <OpenApp id="call" name="Strata Call" />
        </Top>
        <div className="sx-cards">
          {rows.map((l, i) => (
            <Call key={l.id} l={l} n={i + 1} tab={tab} st={st.data} reload={st.reload} />
          ))}
        </div>
      </section>
      <Returns {...tab} st={st.data} />
    </>
  );
}
