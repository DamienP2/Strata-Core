// Strata Call dans l'onglet Flux d'un studio : le canal de chacun de ses Calls et qui y est, qui attend, et ce que
// reçoit l'invité (l'image du studio, et tout le son sauf le sien).
import { useState } from 'react';
import { ChevronDown, ExternalLink, User } from 'lucide-react';
import { openContextMenu, t, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { useResource } from '../../resource';
import { PluginIcon } from '../hardware/Dest';
import { open, type AppInfo } from '../Library';
import type { LinkBody } from '../routing/model';
import type { Model } from '../routing/useModel';
import { returnOf } from './flux';
import { callOf, camPort, linesOf, type StudioDoc } from './model';

interface Guest {
  id: string;
  name: string;
}
interface CallState {
  channels: { n: number; guest: Guest | null }[];
  waiting: Guest[];
}

function Face({ g }: { g?: Guest | null }) {
  const [bad, setBad] = useState('');
  return <span className="cl-face">{g && bad !== g.id ? <img src={`/api/studios/calls/${encodeURIComponent(g.id)}/snap`} alt="" onError={() => setBad(g.id)} /> : <User size={13} />}</span>;
}

export function CallBlock({ s, app, m }: { s: StudioDoc; app: string; m: Model }) {
  const apps = useResource<{ apps: AppInfo[] }>('/api/apps', 'apps', { quiet: true });
  const st = useResource<CallState | null>('/api/studios/calls', undefined, { ms: 2000, quiet: true });
  const node = m.plugins.find((p) => p.plugin === 'call');
  const me = m.plugins.find((p) => p.plugin === app && p.block === s.id);
  const lines = linesOf(s, 'call');
  // Sans Strata Call sur ce serveur, rien à montrer.
  if (!me || (!node && !lines.length)) return null;
  const info = apps.data?.apps.find((a) => a.id === 'call');
  const waiting = st.data?.waiting ?? [];
  const guestOn = (ch: string) => st.data?.channels.find((c) => String(c.n) === ch)?.guest;
  const rows = lines.map((l) => ({ l, to: camPort(app, l.id), ch: callOf(m.routes[camPort(app, l.id)]) }));
  const free = rows.find((r) => r.ch && !guestOn(r.ch));
  const run = (p: Promise<unknown>) => void p.then(() => st.reload()).catch((e) => toast(friendly(e), 'error'));

  const pick = (e: React.MouseEvent, to: string) => {
    const taken = new Set(Object.values(m.routes));
    const list = (node?.outputs ?? []).filter((o) => /^\d+$/.test(callOf(o.port)));
    openContextMenu(e, [
      ...list.map((o) => ({ label: o.name, disabled: taken.has(o.port), onClick: () => void m.link(to, o.port) })),
      { label: t('None'), onClick: () => void m.linkMany([{ to, from: '' }], t('To link')) },
    ]);
  };
  const feeds = ['pgm', 'clean'].flatMap((k) => me.outputs.filter((o) => new RegExp(`(^|\\.)${k}$`).test(o.id)).map((o) => ({ port: o.port, name: o.name })));
  const back = (ch: string) => {
    const [video, sound] = [`i:call/${ch}`, `i:call/a${ch}`];
    const minus = me.outputs.find((o) => returnOf(o.port) === ch)?.port ?? '';
    const now = feeds.find((f) => f.port === m.routes[video])?.name ?? (m.routes[video] ? m.full(m.routes[video]) : '');
    const heard = !!minus && m.routes[sound] === minus;
    const words = [now && t('Picture {name}', { name: now }), heard ? t('sound N-1') : m.routes[sound] ? m.full(m.routes[sound]) : ''].filter(Boolean);
    const put = (from: string, on: boolean) => {
      const l: LinkBody[] = [{ to: video, from }, ...(minus || !on ? [{ to: sound, from: on ? minus : '' }] : [])];
      void m.linkMany(l.filter((x) => (m.routes[x.to] ?? '') !== x.from), `Call ${ch}`);
    };
    const menu = (e: React.MouseEvent) =>
      openContextMenu(e, [...feeds.map((f) => ({ label: t('Picture {name}, sound N-1', { name: f.name }), onClick: () => put(f.port, true) })), { label: t('Sound N-1 only'), onClick: () => put('', true) }, { label: t('None'), onClick: () => put('', false) }]);
    return { text: words.join(', ') || t('No return'), on: !!(now || heard), menu };
  };
  return (
    <div className="cl">
      <div className="cl-s cl-h">
        {node && <PluginIcon icon={node.icon} size={16} />}
        <b>Strata Call</b>
        {info && (
          <button type="button" className="st-btn sm" onClick={() => open(info)}>
            {t('Open')} <ExternalLink size={12} />
          </button>
        )}
      </div>
      <i />
      <div className="cl-m cl-h">
        <b>Calls</b>
        <span className="st-count">{lines.length}</span>
      </div>
      <i />
      <div className="cl-d cl-h">
        {node && <PluginIcon icon={node.icon} size={16} />}
        <b>{t('Return to the guest')}</b>
      </div>
      {rows.map(({ l, to, ch }) => {
        const g = guestOn(ch);
        const r = ch ? back(ch) : null;
        return [
          <div key={`s${l.id}`} className="cl-s">
            <Face g={g} />
            <button type="button" className="cl-pick" onClick={(e) => pick(e, to)}>
              <b>{ch ? `Call ${ch}` : t('Choose a Call')}</b>
              <ChevronDown size={13} />
            </button>
            {ch && <small>{g?.name}</small>}
            <span className={`core-fl-pill ${!ch ? 'wait' : g ? 'ok' : ''}`}>{!ch ? t('To link') : g ? t('On a channel') : t('Free')}</span>
            <span className={`cl-pt${ch ? ' on' : ''}`} />
          </div>,
          <i key={`a${l.id}`} className={ch ? 'on' : ''} />,
          <div key={`m${l.id}`} className="cl-m">
            <span className={`cl-pt${ch ? ' on' : ''}`} />
            <span>{l.name}</span>
            <span className="st-spacer" />
            <span>{t('Return {n}', { n: ch || '' }).trim()}</span>
            <span className={`cl-pt${r?.on ? ' on' : ''}`} />
          </div>,
          <i key={`b${l.id}`} className={r?.on ? 'on' : ''} />,
          <div key={`d${l.id}`} className="cl-d">
            <span className={`cl-pt${r?.on ? ' on' : ''}`} />
            {r && (
              <button type="button" className="cl-pick" onClick={r.menu}>
                <b>Call {ch}</b>
                <small>{r.text}</small>
                <ChevronDown size={13} />
              </button>
            )}
          </div>,
        ];
      })}
      {!lines.length && [<div key="s" className="cl-s"><small>{t('No Call planned. Their number is in Settings.')}</small></div>, <i key="a" />, <div key="m" className="cl-m" />, <i key="b" />, <div key="d" className="cl-d" />]}
      {lines.length > 0 &&
        waiting.map((w) => [
          <div key={`s${w.id}`} className="cl-s">
            <Face g={w} />
            <b>{w.name}</b>
            <small>{t('is waiting')}</small>
            {free && (
              <button type="button" className="st-btn sm primary" onClick={() => run(api('POST', '/api/studios/calls', { guest: w.id, ch: Number(free.ch) }))}>
                {t('Take on Call {n}', { n: free.ch })}
              </button>
            )}
          </div>,
          <i key={`a${w.id}`} />,
          <div key={`m${w.id}`} className="cl-m" />,
          <i key={`b${w.id}`} />,
          <div key={`d${w.id}`} className="cl-d" />,
        ])}
    </div>
  );
}
