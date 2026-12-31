// L'onglet Mélangeur d'un studio : lequel, ce que porte chacune de ses entrées (sur un panneau, comme le sien), ce que le
// studio en reçoit et ce qu'il envoie.
import { useEffect, useState } from 'react';
import { ArrowLeft, ArrowRight, Monitor, ScanEye, SlidersHorizontal } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, openContextMenu, Segmented, t } from '@strata/ui';
import { Preview } from '../hardware/Inputs';
import { SendTo } from './Sends';
import { carry, chanPort, linesOf, type Extra, type Mixer, type StudioDoc } from './model';
import { Answer, Card, picOf, Shot, Test, Top, tryIt, type Said, type Tab } from './parts';
import { Link } from './Link';
import { sourceOptions } from './sources';

/** Ce qu'une entrée du mélangeur peut porter, et le port dont on montre l'image. */
function carried(s: StudioDoc, app: string): { value: string; label: string; from: string }[] {
  return [
    ...s.cameras.map((c) => ({ value: c.id, label: c.name, from: c.source })),
    ...linesOf(s, 'other').map((l) => ({ value: `in:${l.id}`, label: l.name, from: l.source })),
    ...linesOf(s, 'graphics').map((l) => ({ value: `in:${l.id}`, label: l.name, from: l.source })),
    ...linesOf(s, 'call').map((l) => ({ value: `call:${/(\d+)$/.exec(l.source)?.[1] ?? l.name}`, label: l.name, from: l.source })),
    ...s.players.map((p) => ({ value: `deck:${p.id}`, label: p.name, from: linesOf(s, 'player').find((l) => l.id === p.id)?.source ?? '' })),
    ...s.recorders.filter((r) => r.kind === 'hyperdeck').map((r) => ({ value: `deck:${r.id}`, label: r.name, from: '' })),
    { value: 'studio', label: 'Studio', from: chanPort(app, s.id, 'pgm') },
    { value: 'mics', label: t('Microphones'), from: '' },
  ];
}

export function MixerTab(tab: Tab) {
  const { s, edit, g, live, app, saved } = tab;
  const m = s.mixer;
  const now = m.address ? live?.studios[s.id]?.mixer : undefined;
  const set = (fn: (m: Mixer) => void) => edit((x) => fn(x.mixer));
  const [find, setFind] = useState<number | null>(null);
  const [said, setSaid] = useState<Said | null>(null);
  const most = Math.max(10, ...m.inputs.filter((p) => p.n < 1000).map((p) => p.n));
  const seen = now?.inputs?.filter((r) => !r.sound);
  const rows = seen?.length ? seen : Array.from({ length: most }, (_, i) => ({ n: i + 1, name: '', key: '' }));
  const options = carried(s, app);
  const at = (n: number, key = '') => m.inputs.find((p) => (key && p.key ? p.key === key : p.n === n));
  const cable = (what: string) => options.find((o) => o.value === what);
  const put = (r: { n: number; key?: string }, what: string) => set((x) => carry(x, r.n, r.key ?? '', what));

  // On cherche une entrée : le mélangeur la montre, son retour dit ce que c'est.
  const show = async (n: number) => {
    setFind(n);
    const r = await tryIt(s.id, 'cut', String(n));
    setSaid(r.ok ? null : r);
    if (!r.ok) setFind(null);
  };
  const begin = async () => {
    if (await confirmDialog({ title: t('Find what each input carries?'), message: t('The mixer shows its inputs one after the other, then comes back to its picture.'), confirm: t('Begin') })) void show((rows.find((r) => !at(r.n, r.key)) ?? rows[0]).n);
  };
  const end = () => {
    setFind(null);
    void tryIt(s.id, 'back');
  };
  const looking = find !== null;
  // Quitter l'onglet rend son image au mélangeur.
  useEffect(() => (looking ? () => void tryIt(s.id, 'back') : undefined), [looking, s.id]);
  const i = rows.findIndex((r) => r.n === find);
  const row = rows[i];
  const pgm = picOf(g, s.extra.mpgm);

  const pick = (e: React.MouseEvent, r: { n: number; key?: string }) =>
    openContextMenu(e, [...options.map((o) => ({ label: o.label, side: at(r.n, r.key)?.what === o.value ? t('Chosen') : undefined, onClick: () => put(r, o.value) })), 'sep' as const, { label: t('Free'), onClick: () => put(r, '') }]);

  const back = (k: Extra, label: string) => (
    <Card shot={<Shot src={picOf(g, s.extra[k])} icon={Monitor} pill={<Link g={g} source={s.extra[k]} />} />}>
      <Field label={label}>
        <Dropdown value={s.extra[k]} placeholder={t('Choose a source')} options={sourceOptions(g, s.extra[k])} onChange={(v) => edit((x) => void (x.extra[k] = v))} />
      </Field>
    </Card>
  );
  const send = (id: 'pgm' | 'clean', label: string) => (
    <Card shot={<Shot src={saved ? picOf(g, chanPort(app, s.id, id)) : null} icon={Monitor} />}>
      <SendTo tab={tab} ch={id} label={label} />
    </Card>
  );
  return (
    <>
      <section>
        <Top title={t('Mixer')}>
          <Segmented
            value={m.kind || 'none'}
            options={[
              { value: 'vmix', label: 'vMix' },
              { value: 'atem', label: 'ATEM' },
              { value: 'none', label: t('None') },
            ]}
            onChange={(v) =>
              edit((x) => {
                // Une macro de l'ATEM et un preset de vMix n'ont rien de commun.
                if (v !== x.mixer.kind) x.power.on.mixer = x.power.off.mixer = '';
                x.mixer = { ...x.mixer, kind: v === 'none' ? '' : (v as Mixer['kind']), inputs: v === x.mixer.kind ? x.mixer.inputs : [] };
                if (v !== 'none') return;
                x.recorders = x.recorders.filter((r) => r.kind !== 'mixer');
                x.extra = { ...x.extra, mpgm: '', mclean: '' };
              })
            }
          />
        </Top>
        {m.kind && (
          <div className="sx-addr">
            <Field label={t('Address')}>
              <input className="st-mono" placeholder="10.0.0.40" value={m.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            </Field>
            <Test tab={tab} what="mixer" body={{ kind: m.kind, address: m.address }} off={!m.address} />
          </div>
        )}
      </section>
      {m.kind && (
        <section>
          <Top title={t('Its inputs')}>
            <Answer said={said} />
            {looking ? (
              <Button size="sm" onClick={end}>
                {t('Finish')}
              </Button>
            ) : (
              <Button size="sm" icon={<ScanEye size={14} />} disabled={!saved || !now?.online} title={now?.online ? undefined : t('The mixer does not answer')} onClick={() => void begin()}>
                {t('Find the inputs')}
              </Button>
            )}
          </Top>
          <div className="sx-panel">
            <div className="sx-keys">
              {rows.map((r) => {
                const what = at(r.n, r.key)?.what ?? '';
                const o = cable(what);
                const src = o ? picOf(g, o.from) : null;
                return (
                  <button key={r.n} type="button" title={r.name || undefined} className={find === r.n ? 'on' : what ? '' : 'free'} onClick={(e) => (looking ? void show(r.n) : pick(e, r))}>
                    <span>{src ? <Preview src={src} on empty="" /> : what ? <SlidersHorizontal size={14} /> : null}</span>
                    <b>{r.n}</b>
                    <small>{o?.label ?? (what ? t('No source') : r.name || t('Free'))}</small>
                  </button>
                );
              })}
            </div>
            {looking && row && (
              <div className="sx-find1">
                <div className="sx-big">
                  {pgm ? <Preview src={pgm} on empty="" /> : <p>{t('Choose the PGM received from the mixer, below, to see it here.')}</p>}
                  <em className="sd-n">{find}</em>
                </div>
                <div>
                  <b>{t('What do you see on input {n}?', { n: find })}</b>
                  <div className="sd-chips">
                    {options.filter((o) => o.value !== 'mics').map((o) => (
                      <button key={o.value} type="button" className={at(row.n, row.key)?.what === o.value ? 'on' : ''} onClick={() => put(row, o.value)}>
                        {o.label}
                      </button>
                    ))}
                    <button type="button" className={at(row.n, row.key) ? '' : 'on'} onClick={() => put(row, '')}>
                      {t('Nothing, it is free')}
                    </button>
                  </div>
                  <div className="sx-test">
                    <Button size="sm" icon={<ArrowLeft size={14} />} disabled={i <= 0} onClick={() => void show(rows[i - 1].n)}>
                      {t('Previous')}
                    </Button>
                    <Button size="sm" icon={<ArrowRight size={14} />} disabled={i >= rows.length - 1} onClick={() => void show(rows[i + 1].n)}>
                      {t('Next')}
                    </Button>
                  </div>
                </div>
              </div>
            )}
          </div>
        </section>
      )}
      <div className="sx-two even">
        {m.kind && (
          <section>
            <Top title={t('Received from the mixer')} />
            <div className="sx-pair">
              {back('mpgm', 'PGM')}
              {back('mclean', 'CLEAN')}
            </div>
          </section>
        )}
        <section>
          <Top title={t('Sent by the studio')} />
          <div className="sx-pair">
            {send('pgm', t('PGM to'))}
            {send('clean', t('CLEAN to'))}
          </div>
        </section>
      </div>
    </>
  );
}
