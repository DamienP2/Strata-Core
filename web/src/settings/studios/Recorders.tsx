// L'onglet Recorders d'un studio : ce qui enregistre avec lui (une voie de Strata Air, un HyperDeck, le mélangeur), et ce
// que le serveur garde lui-même à chaque émission.
import { HardDrive } from 'lucide-react';
import { Dropdown, Field, t } from '@strata/ui';
import { chanPort, type Recorder, type What } from './model';
import { By, Card, Name, Password, picOf, Seen, Shot, Test, TestAll, Top, type Tab } from './parts';
import { useAir, voiceOptions, type AirState } from './Players';

const KEPT: { id: What; label: () => string }[] = [
  { id: 'pgm', label: () => 'PGM' },
  { id: 'mp3', label: () => 'MP3' },
  { id: 'clean', label: () => 'CLEAN' },
  { id: 'cams', label: () => t('ISO of the cameras') },
  { id: 'mics', label: () => t('Microphones') },
  { id: 'vertical', label: () => t('Vertical 9:16') },
];

function One({ r, n, tab, air }: { r: Recorder; n: number; tab: Tab; air: AirState | null }) {
  const { s, edit, g, live, app, all } = tab;
  const set = (fn: (r: Recorder) => void) => edit((x) => void x.recorders.filter((y) => y.id === r.id).forEach(fn));
  const isAir = r.kind === 'air';
  const isMixer = r.kind === 'mixer';
  const taken = all.flatMap((x) => x.recorders).filter((x) => x.id !== r.id).map((x) => x.channel);
  const now = live?.studios[s.id]?.recorders?.[r.id];
  const what = [{ value: 'pgm', label: 'PGM' }, ...(isMixer ? [{ value: 'iso', label: t('PGM and all its inputs') }] : [{ value: 'clean', label: 'CLEAN' }, ...s.cameras.map((c) => ({ value: c.id, label: c.name }))])];
  const feed = r.records === 'pgm' || r.records === 'iso' ? 'pgm' : r.records === 'clean' ? 'clean' : '';
  const from = feed ? (isMixer && s.extra.mpgm ? s.extra.mpgm : tab.saved ? chanPort(app, s.id, feed) : '') : (s.cameras.find((c) => c.id === r.records)?.source ?? '');
  const ready = isAir ? !!r.channel : isMixer || !!r.address;
  // Un seul enregistrement du mélangeur, s'il y a un mélangeur.
  const mixer = !!s.mixer.kind && !s.recorders.some((x) => x.kind === 'mixer' && x.id !== r.id);
  return (
    <Card shot={<Shot src={ready ? picOf(g, from) : null} n={n} icon={HardDrive} pill={ready ? <Seen plug={now} /> : <span className="core-fl-pill wait">{t('To set up')}</span>} />}>
      <Name value={r.name} onChange={(v) => set((x) => void (x.name = v))}>
        <By air={isAir} onChange={(on) => set((x) => ((x.kind = on ? 'air' : 'hyperdeck'), (x.channel = ''), (x.records = x.records === 'iso' ? 'pgm' : x.records)))} />
      </Name>
      {isAir ? (
        <>
          <div className="sd-two">
            <Field label={t('Channel of Air')}>
              <Dropdown value={r.channel} placeholder={t('air|Choose a channel')} options={voiceOptions(air, 'recorder', r.channel, taken)} onChange={(v) => set((x) => void (x.channel = v))} />
            </Field>
            <Field label={t('Recorded')}>
              <Dropdown value={r.records} options={what} onChange={(v) => set((x) => void (x.records = v))} />
            </Field>
          </div>
          <Field label={t('Profile')}>
            <Dropdown value={r.profile} options={[{ value: '', label: t('The one of the channel') }, ...(air?.profiles ?? []).map((p) => ({ value: p.id, label: p.name, sub: p.spec }))]} onChange={(v) => set((x) => void (x.profile = v))} />
          </Field>
        </>
      ) : (
        <>
          <div className="sd-two">
            <Field label={t('Device')}>
              <Dropdown
                value={r.kind}
                options={[{ value: 'hyperdeck', label: 'HyperDeck' }, ...(mixer || isMixer ? [{ value: 'mixer', label: s.mixer.kind === 'atem' ? 'ATEM' : 'vMix' }] : [])]}
                onChange={(v) => set((x) => ((x.kind = v as Recorder['kind']), (x.records = 'pgm')))}
              />
            </Field>
            {isMixer ? (
              <Field label={t('Recorded')}>
                <Dropdown value={r.records} options={what} onChange={(v) => set((x) => void (x.records = v))} />
              </Field>
            ) : (
              <Field label={t('Address')}>
                <input className="st-mono" placeholder="10.0.0.51" value={r.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
              </Field>
            )}
          </div>
          {!isMixer && (
            <>
              <div className="sd-two">
                <Field label={t('Recorded')}>
                  <Dropdown value={r.records} options={what} onChange={(v) => set((x) => void (x.records = v))} />
                </Field>
                {s.mixer.kind === 'atem' && (
                  <Field label={t('Output of the mixer')} hint={r.aux ? t('A show can choose what it records') : undefined}>
                    <Dropdown value={String(r.aux || 0)} options={[{ value: '0', label: t('A fixed cable') }, ...Array.from({ length: 24 }, (_, i) => ({ value: String(i + 1), label: `AUX ${i + 1}` }))]} onChange={(v) => set((x) => void (x.aux = Number(v)))} />
                  </Field>
                )}
              </div>
              <div className="sd-two">
                <Field label={t('User')}>
                  <input value={r.user} autoComplete="off" maxLength={128} placeholder={t('None')} onChange={(e) => set((x) => void (x.user = e.target.value))} />
                </Field>
                <Field label={t('Password')}>
                  <Password value={r.password} onChange={(v) => set((x) => void (x.password = v))} />
                </Field>
              </div>
            </>
          )}
        </>
      )}
      <Test tab={tab} what="recorder" id={r.id} body={{ kind: r.kind, name: r.name, channel: r.channel, address: r.address, user: r.user, password: r.password }} off={!ready} />
    </Card>
  );
}

export function RecordersTab(tab: Tab) {
  const { s, edit } = tab;
  const air = useAir();
  return (
    <>
      <section>
        <Top title="Recorders" k="recorders" tab={tab}>
          {s.recorders.length > 0 && <TestAll />}
        </Top>
        <div className="sx-cards">
          {s.recorders.map((r, i) => (
            <One key={r.id} r={r} n={i + 1} tab={tab} air={air.data} />
          ))}
        </div>
      </section>
      <section>
        <Top title={t('Also recorded by the server, for each new show')} />
        <div className="sd-chips">
          {KEPT.map((k) => {
            const on = s.store.records.includes(k.id);
            return (
              <button key={k.id} type="button" className={on ? 'on' : ''} aria-pressed={on} onClick={() => edit((x) => void (x.store.records = KEPT.map((y) => y.id).filter((id) => (id === k.id ? !on : x.store.records.includes(id)))))}>
                {k.label()}
              </button>
            );
          })}
        </div>
      </section>
    </>
  );
}
