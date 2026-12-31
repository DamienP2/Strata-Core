// L'onglet Players d'un studio : ce qui lit ses vidéos, une voie de Strata Air ou un appareil (HyperDeck, vMix), et par où
// son image arrive.
import { Clapperboard, Play, Square } from 'lucide-react';
import { useState } from 'react';
import { Dropdown, Field, IconButton, t } from '@strata/ui';
import { useResource } from '../../resource';
import { Link } from './Link';
import { linesOf, setPlayer, type Player } from './model';
import { Answer, By, Card, Name, Password, picOf, Shot, Test, TestAll, Top, tryIt, type Said, type Tab } from './parts';
import { sourceOptions } from './sources';

export interface AirState {
  channels: { id: string; kind: 'player' | 'recorder'; name: string; source: string; codecs: string[]; clips: { id: string; name: string }[]; state: string | null; clip: string | null; posMs: number | null; outMs: number | null; recording: boolean }[];
  profiles: { id: string; name: string; spec: string }[];
}
export const useAir = () => useResource<AirState | null>('/api/studios/air', undefined, { ms: 1500, quiet: true });
/** Les voies d'Air de ce genre ; celle qui est prise reste dans la liste. */
export function voiceOptions(air: AirState | null, kind: 'player' | 'recorder', now: string, taken: string[]) {
  const l = (air?.channels ?? []).filter((c) => c.kind === kind).map((c) => ({ value: c.id, label: t('air|Channel {n}', { n: c.id }), sub: c.name || undefined, disabled: c.id !== now && taken.includes(c.id) }));
  if (now && !l.some((o) => o.value === now)) l.unshift({ value: now, label: t('air|Channel {n}', { n: now }), sub: undefined, disabled: false });
  return l;
}
const mmss = (ms: number) => `${String(Math.floor(ms / 60000)).padStart(2, '0')}:${String(Math.floor(ms / 1000) % 60).padStart(2, '0')}`;

function One({ p, n, tab, air }: { p: Player; n: number; tab: Tab; air: AirState | null }) {
  const { s, edit, g, all } = tab;
  const [said, setSaid] = useState<Said | null>(null);
  const line = linesOf(s, 'player').find((l) => l.id === p.id);
  const set = (fn: (p: Player) => void) => edit((x) => setPlayer(x, p.id, fn));
  const isAir = p.kind === 'air';
  const taken = all.flatMap((x) => x.players).filter((x) => x.id !== p.id).map((x) => x.channel);
  const now = air?.channels.find((c) => c.id === p.channel);
  // Sur le mélangeur, son image n'a pas à passer par le serveur.
  const mixed = s.mixer.inputs.some((x) => x.what === `deck:${p.id}`);
  const go = (what: 'play' | 'stop') => void tryIt(s.id, what, p.id).then(setSaid);
  return (
    <Card shot={<Shot src={picOf(g, line?.source ?? '')} n={n} icon={Clapperboard} pill={mixed && !line?.source ? <span className="core-fl-pill ok">{t('On the mixer')}</span> : <Link g={g} source={line?.source ?? ''} />} />}>
      <Name value={p.name} onChange={(v) => set((x) => void (x.name = v))}>
        <By air={isAir} onChange={(on) => set((x) => ((x.kind = on ? 'air' : 'hyperdeck'), (x.channel = '')))} />
      </Name>
      {isAir ? (
        <Field label={t('Channel of Air')}>
          <Dropdown value={p.channel} placeholder={t('air|Choose a channel')} options={voiceOptions(air, 'player', p.channel, taken)} onChange={(v) => set((x) => void (x.channel = v))} />
        </Field>
      ) : (
        <>
          <div className="sd-two">
            <Field label={t('Device')}>
              <Dropdown
                value={p.kind}
                options={[
                  { value: 'hyperdeck', label: 'HyperDeck' },
                  { value: 'vmix', label: 'vMix' },
                ]}
                onChange={(v) => set((x) => void (x.kind = v as Player['kind']))}
              />
            </Field>
            <Field label={t('Address')}>
              <input className="st-mono" placeholder="10.0.0.52" value={p.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            </Field>
          </div>
          <Field label={t('Its picture arrives by')}>
            <Dropdown value={line?.source ?? ''} placeholder={t('Choose a source')} options={sourceOptions(g, line?.source ?? '')} onChange={(v) => edit((x) => x.lines?.filter((l) => l.id === p.id).forEach((l) => void (l.source = v)))} />
          </Field>
          {p.kind === 'hyperdeck' && (
            <div className="sd-two">
              <Field label={t('User')}>
                <input value={p.user} autoComplete="off" maxLength={128} placeholder={t('None')} onChange={(e) => set((x) => void (x.user = e.target.value))} />
              </Field>
              <Field label={t('Password')}>
                <Password value={p.password} onChange={(v) => set((x) => void (x.password = v))} />
              </Field>
            </div>
          )}
        </>
      )}
      <div className="sx-trans">
        <IconButton tip={t('Load the first clip')} icon={<Play size={14} />} disabled={!tab.saved || (isAir ? !p.channel : !p.address)} onClick={() => go('play')} />
        <IconButton tip={t('Stop')} icon={<Square size={14} />} disabled={!tab.saved || (isAir ? !p.channel : !p.address)} onClick={() => go('stop')} />
        {now && now.posMs !== null && <small>{[now.clips.find((c) => c.id === now.clip)?.name ?? '', now.outMs ? `${mmss(now.posMs)} / ${mmss(now.outMs)}` : mmss(now.posMs)].filter(Boolean).join(', ')}</small>}
        <Answer said={said} />
      </div>
      <Test tab={tab} what="player" id={p.id} body={{ kind: p.kind, name: p.name, channel: p.channel, address: p.address, user: p.user, password: p.password }} off={isAir ? !p.channel : !p.address} />
    </Card>
  );
}

export function PlayersTab(tab: Tab) {
  const air = useAir();
  return (
    <section>
      <Top title="Players" k="player" tab={tab}>
        {tab.s.players.length > 0 && <TestAll />}
      </Top>
      <div className="sx-cards">
        {tab.s.players.map((p, i) => (
          <One key={p.id} p={p} n={i + 1} tab={tab} air={air.data} />
        ))}
      </div>
    </section>
  );
}
