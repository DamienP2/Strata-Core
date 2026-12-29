// Le mélangeur d'un studio (vMix, ATEM) et ce qui enregistre : ce que porte chaque entrée, ses retours PGM et
// CLEAN, le serveur où vont les fichiers, les HyperDeck.
import { HardDrive, Plus, Server, SlidersHorizontal, Trash2 } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, openContextMenu, Segmented, t } from '@strata/ui';
import { useResource } from '../../resource';
import type { ConfView } from '../AppSettings';
import { FlowPill } from '../flowState';
import type { Graph } from '../routing/model';
import { noteNames } from './data';
import { carry, newId, othersOf, type Extra, type Live, type Mixer, type Plug, type Recorder, type StudioDoc, type What } from './model';
import { sourceOptions } from './sources';

type Edit = (fn: (s: StudioDoc) => void) => void;
interface Props {
  s: StudioDoc;
  edit: Edit;
  g: Graph;
  live: Live | null;
}

export function Seen({ plug }: { plug?: Plug }) {
  return plug ? <FlowPill s={plug.online ? 'active' : 'fault'} cause={plug.online ? '' : t('no answer')} /> : null;
}
const Said = ({ plug }: { plug?: Plug }) => (plug && !plug.online && plug.error ? <small className="sd-err">{plug.error}</small> : null);

/** Un mot de passe : celui qui est gardé se remplace entier. */
export function Password({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return <input type="password" autoComplete="new-password" value={value} onFocus={(e) => e.target.select()} onChange={(e) => onChange(e.target.value)} />;
}

/** Ce qu'une entrée du mélangeur peut porter. */
function carried(s: StudioDoc, others: { id: string; name: string }[]) {
  return [
    { value: '', label: t('Free') },
    ...s.cameras.map((c) => ({ value: c.id, label: c.name })),
    ...others.map((o) => ({ value: `in:${o.id}`, label: o.name })),
    ...s.recorders.filter((r) => r.kind === 'hyperdeck').map((r) => ({ value: `deck:${r.id}`, label: r.name, sub: t('Playing a video') })),
    { value: 'studio', label: 'Studio', sub: t('Jingles, hold picture') },
    { value: 'mics', label: t('Microphones') },
    ...[1, 2, 3, 4].map((n) => ({ value: `call:${n}`, label: `Call ${n}` })),
  ];
}

export function MixerCard({ s, edit, g, live, app }: Props & { app: string }) {
  const m = s.mixer;
  const now = m.address ? live?.studios[s.id]?.mixer : undefined;
  const set = (fn: (m: Mixer) => void) => edit((x) => fn(x.mixer));
  // Pas encore joint : assez de places pour préparer.
  const most = Math.max(8, ...m.inputs.filter((p) => p.n < 1000).map((p) => p.n));
  const rows = now?.inputs?.length ? now.inputs : Array.from({ length: most }, (_, i) => ({ n: i + 1, name: '' }));
  const extra = m.inputs.filter((p) => !rows.some((r) => r.n === p.n)).map((p) => ({ n: p.n, name: '' }));
  const options = carried(s, othersOf(g, app, s));
  // Une source qui n'est plus reliée garde sa place, et se voit.
  const listed = (v: string) => (!v || options.some((o) => o.value === v) ? options : [...options, { value: v, label: t('No source') }]);
  const back = (k: Extra, label: string) => (
    <Field label={label}>
      <Dropdown value={s.extra[k]} placeholder={t('Choose a source')} options={sourceOptions(g, s.extra[k])} onChange={(v) => edit((x) => void (x.extra[k] = v))} />
    </Field>
  );
  return (
    <section>
      <header>
        <b>{t('Mixer')}</b>
      </header>
      <article className="sd-dev sd-box">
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
        {m.kind && (
          <>
            <div className="sd-line">
              <SlidersHorizontal size={16} />
              <b>{now?.detail || (m.kind === 'atem' ? 'ATEM' : 'vMix')}</b>
              <Seen plug={now} />
            </div>
            <Said plug={now} />
            <Field label={t('Address')}>
              <input className="st-mono" placeholder="10.0.0.40" value={m.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            </Field>
            <h4>{t('What each input carries')}</h4>
            <div className="sd-map">
              {[...rows, ...extra].map((r) => {
                const key = 'key' in r && typeof r.key === 'string' ? r.key : '';
                const at = m.inputs.find((p) => (key && p.key ? p.key === key : p.n === r.n));
                return (
                  <div key={r.n}>
                    <i>{r.n}</i>
                    <span title={r.name}>{r.name}</span>
                    <Dropdown value={at?.what ?? ''} options={listed(at?.what ?? '')} onChange={(v) => set((x) => carry(x, r.n, key, v))} />
                  </div>
                );
              })}
            </div>
            <h4>{t('Received from the mixer')}</h4>
            <div className="sd-two">
              {back('mpgm', 'PGM')}
              {back('mclean', 'CLEAN')}
            </div>
          </>
        )}
      </article>
    </section>
  );
}

const RECS: { id: What; label: () => string }[] = [
  { id: 'pgm', label: () => 'PGM' },
  { id: 'mp3', label: () => 'MP3' },
  { id: 'clean', label: () => 'CLEAN' },
  { id: 'cams', label: () => t('ISO of the cameras') },
  { id: 'mics', label: () => t('Microphones') },
  { id: 'vertical', label: () => t('Vertical') },
];

export function RecordersCard({ s, edit, live, app }: Omit<Props, 'g'> & { app: string }) {
  const conf = useResource<ConfView>(`/api/apps/${encodeURIComponent(app)}/conf`, ['apps', 'storage'], { quiet: true });
  const servers = (conf.data?.servers ?? []).filter((x) => conf.data?.conf.sends.includes(x.id) || x.id === s.store.server);
  noteNames(servers.map((x) => [x.id, x.name] as const));
  const add = (e: React.MouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const put = (kind: Recorder['kind'], name: string) => edit((x) => void x.recorders.push({ id: newId('r'), kind, name, address: '', user: '', password: '', records: 'pgm', aux: 0 }));
    openContextMenu({ clientX: r.left, clientY: r.bottom + 4 }, [
      { label: 'HyperDeck', icon: <HardDrive size={14} />, onClick: () => put('hyperdeck', `HyperDeck ${s.recorders.filter((x) => x.kind === 'hyperdeck').length + 1}`) },
      ...(s.mixer.kind && !s.recorders.some((x) => x.kind === 'mixer') ? [{ label: s.mixer.kind === 'atem' ? 'ATEM' : 'vMix', icon: <SlidersHorizontal size={14} />, onClick: () => put('mixer', s.mixer.kind === 'atem' ? 'ATEM' : 'vMix') }] : []),
    ]);
  };
  return (
    <section>
      <header>
        <b>{t('Recorders')}</b>
        <span className="st-spacer" />
        <Button size="sm" variant="ghost" icon={<Plus size={13} />} onClick={add}>
          {t('Add')}
        </Button>
      </header>
      <div className="sd-devs">
        <article className="sd-dev sd-box">
          <div className="sd-line">
            <Server size={16} />
            <b>{t('Strata server')}</b>
          </div>
          <Field label={t('Recorded by a new show')}>
            <div className="sd-chips">
              {RECS.map((r) => {
                const on = s.store.records.includes(r.id);
                return (
                  <button key={r.id} type="button" className={on ? 'on' : ''} aria-pressed={on} onClick={() => edit((x) => void (x.store.records = RECS.map((y) => y.id).filter((id) => (id === r.id ? !on : x.store.records.includes(id)))))}>
                    {r.label()}
                  </button>
                );
              })}
            </div>
          </Field>
          <div className="sd-two">
            <Field label={t('Copied to')}>
              <Dropdown value={s.store.server} options={[{ value: '', label: servers.length ? t('Nowhere') : t('No server allowed in Files') }, ...servers.map((x) => ({ value: x.id, label: x.name }))]} onChange={(v) => edit((x) => void (x.store.server = v))} />
            </Field>
            <Field label={t('Folder')}>
              <input value={s.store.dir} disabled={!s.store.server} maxLength={300} onChange={(e) => edit((x) => void (x.store.dir = e.target.value))} />
            </Field>
          </div>
        </article>
        {s.recorders.map((r) => (
          <Rec key={r.id} r={r} s={s} edit={edit} live={live} />
        ))}
      </div>
    </section>
  );
}

function Rec({ r, s, edit, live }: { r: Recorder } & Omit<Props, 'g'>) {
  const now = live?.studios[s.id]?.recorders?.[r.id];
  const plug = r.kind === 'mixer' || r.address ? now : undefined;
  const set = (fn: (r: Recorder) => void) => edit((x) => void x.recorders.filter((y) => y.id === r.id).forEach(fn));
  const what = [
    { value: 'pgm', label: 'PGM' },
    ...(r.kind === 'mixer' ? [{ value: 'iso', label: t('PGM and all its inputs') }] : [{ value: 'clean', label: 'CLEAN' }, ...s.cameras.map((c) => ({ value: c.id, label: c.name }))]),
  ];
  return (
    <article className="sd-dev sd-box">
      <div className="sd-line">
        <HardDrive size={16} />
        <input aria-label={t('Name')} value={r.name} maxLength={60} onChange={(e) => set((x) => void (x.name = e.target.value))} />
        <Seen plug={plug} />
        <IconButton
          tip={t('Remove')}
          ghost
          icon={<Trash2 size={14} />}
          onClick={async () => {
            if (await confirmDialog({ title: t('Remove {name}?', { name: r.name }), confirm: t('Remove'), danger: true })) edit((x) => void (x.recorders = x.recorders.filter((y) => y.id !== r.id)));
          }}
        />
      </div>
      <Said plug={plug} />
      <div className="sd-two">
        {r.kind === 'hyperdeck' && (
          <Field label={t('Address')} hint={plug?.online ? plug.detail : undefined}>
            <input className="st-mono" placeholder="10.0.0.51" value={r.address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
          </Field>
        )}
        <Field label={t('Recorded')}>
          <Dropdown value={r.records} options={what} onChange={(v) => set((x) => void (x.records = v))} />
        </Field>
        {r.kind === 'hyperdeck' && s.mixer.kind === 'atem' && (
          <Field label={t('Source')} hint={r.aux ? t('A show can choose what it records') : undefined}>
            <Dropdown value={String(r.aux || 0)} options={[{ value: '0', label: t('A fixed cable') }, ...Array.from({ length: 24 }, (_, i) => ({ value: String(i + 1), label: `AUX ${i + 1}` }))]} onChange={(v) => set((x) => void (x.aux = Number(v)))} />
          </Field>
        )}
      </div>
      {(now?.auth || r.user || r.password) && (
        <div className="sd-two">
          <Field label={t('User')}>
            <input value={r.user} autoComplete="off" maxLength={128} onChange={(e) => set((x) => void (x.user = e.target.value))} />
          </Field>
          <Field label={t('Password')}>
            <Password value={r.password} onChange={(v) => set((x) => void (x.password = v))} />
          </Field>
        </div>
      )}
    </article>
  );
}
