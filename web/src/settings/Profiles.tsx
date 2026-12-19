// Production › Profils : les profils de fichiers vidéo, son et image, nommés une fois ici et choisis
// par les plugins (leurs champs « profil ») ; « Utilisé par » dit lesquels.
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { Copy, FileCog, Plus, Trash2 } from 'lucide-react';
import { Dropdown, Empty, Field, Segmented, t, toast, formatNumber } from '@strata/ui';
import { RowTag } from '../changes/Marks';
import { api } from '../api';
import { navigate } from '../router';
import { friendly } from '../errors';
import { usePending, usePendingAt, usePendingStore } from '../changes/store';
import { useResource } from '../resource';
import { PageHero } from './PageHero';

type Kind = 'video' | 'audio' | 'image';

/** Les onglets (dans l'ordre) et leur adresse : /reglages/profils/<slug>. */
export const PROFILE_TABS: { slug: string; kind: Kind; label: string }[] = [
  { slug: 'video', kind: 'video', label: 'Video' },
  { slug: 'image', kind: 'image', label: 'Image' },
  { slug: 'son', kind: 'audio', label: 'Sound' },
];

interface Profile {
  id: string;
  name: string;
  kind: Kind;
  codec: string;
  rate: number;
  mode: string;
  container: string;
  size: string;
  fps: string;
  gop: number;
  audio: string;
  hz: number;
  channels: number;
  format: string;
  quality: number;
  max: number;
  summary?: string;
  usedBy?: { id: string; name: string; profile?: boolean }[];
}

interface Options {
  videoCodecs: string[];
  videoBoxes: string[];
  sizes: string[];
  rates: string[];
  audioCodecs: string[];
  audioBoxes: string[];
  hz: number[];
  channels: number[];
  images: string[];
}

const kbps = (v: number) => (v >= 1000 ? `${formatNumber(v / 1000)} Mb/s` : `${v} kb/s`);
/** Le résumé d'un profil, tel qu'on le modifie. */
const summary = (p: Profile) =>
  p.kind === 'video'
    ? [p.codec, `${p.rate} Mb/s`, p.mode, p.container]
    : p.kind === 'audio'
      ? [p.codec, kbps(p.rate), `${p.channels} ${t('ch.')}`, p.container]
      : p.format === 'PNG'
        ? ['PNG', `${p.max} px`]
        : [p.format, `${p.quality} %`, `${p.max} px`];

const NEW: Record<Kind, Partial<Profile>> = {
  video: { codec: 'H.264', rate: 8, mode: 'VBR', container: 'MP4', size: '1920×1080', fps: '25p', gop: 50 },
  audio: { codec: 'AAC', rate: 192, mode: 'CBR', container: 'MP4', hz: 48000, channels: 2 },
  image: { format: 'JPEG', quality: 80, max: 1280 },
};

const opts = (l: (string | number)[]) => l.map((x) => ({ value: String(x), label: String(x) }));

function Num({ value, unit, onChange }: { value: number; unit: string; onChange: (n: number) => void }) {
  return (
    <div className="core-unit">
      <input inputMode="numeric" value={value || ''} onChange={(e) => onChange(Number(e.target.value.replace(/\D/g, '')) || 0)} />
      <em>{unit}</em>
    </div>
  );
}

/** `tab` : « video », « image » ou « son ». */
export function ProfilesPage({ tab }: { tab: string }) {
  const kind = PROFILE_TABS.find((x) => x.slug === tab)?.kind ?? 'video';
  const res = useResource<{ profiles: Profile[]; options: Options }>('/api/profiles', 'profiles');
  const all = res.data?.profiles ?? null;
  const o = res.data?.options ?? null;
  const [sel, setSel] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setSel(null), [kind]);
  const list = (all ?? []).filter((p) => p.kind === kind);
  const cur = list.find((p) => p.id === sel) ?? list[0] ?? null;
  const curId = cur?.id;
  // Ses changements attendent l'enregistrement (en haut) : on passe d'un profil à l'autre sans les perdre.
  const d = usePending<Profile & { $delete?: boolean }>('profile', curId ?? '', cur, cur?.name);
  const draft = d.view;
  const dirty = d.dirty;
  const set = d.set;
  const gone = !!draft?.$delete;
  const pending = usePendingStore((s) => s.list);
  const at = usePendingAt();
  const count = (k: Kind) => (all ?? []).filter((p) => p.kind === k).length;
  const pick = (id: string) => id !== curId && setSel(id);

  const create = async (base: Partial<Profile> & { $delete?: boolean }, name: string) => {
    setBusy(true);
    try {
      const p = await api<Profile>('POST', '/api/profiles', { ...base, id: '', kind, name });
      await res.reload();
      setSel(p.id);
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const remove = () =>
    d.edit((x) => {
      if (gone) delete x.$delete;
      else x.$delete = true;
    });

  const used = cur?.usedBy ?? [];
  /** Une ligne d'une rubrique : le libellé, le réglage à droite (comme les droits). */
  // Un réglage (`key`) : son libellé au-dessus ; une valeur en lecture : clé / valeur.
  const line = (label: string, control: ReactNode, key?: string) => {
    if (!key)
      return (
        <div key={label} className="acc-line acc-ctl">
          <span>{label}</span>
          <div>{control}</div>
        </div>
      );
    return (
      <div key={label} className="acc-fld">
        <Field label={label} group changed={d.mark(key).changed}>
          {control}
        </Field>
      </div>
    );
  };
  const rubric = (title: string, lines: ReactNode[]) => (
    <div key={title} className="acc-rubric">
      <div className="acc-rubric-head">
        <b>{title}</b>
      </div>
      {lines}
    </div>
  );
  return (
    <>
      <PageHero
        icon={<FileCog size={26} />}
        title={t('Encoding profiles')}
        actions={
          <button type="button" className="st-btn primary" disabled={busy || !all} onClick={() => void create(NEW[kind], t('New profile'))}>
            <Plus size={14} /> {t('New profile')}
          </button>
        }
        tabs={PROFILE_TABS.map((x) => ({ id: x.slug, label: t(x.label), count: all ? count(x.kind) : undefined, pending: at(`/reglages/profils/${x.slug}`) }))}
        value={tab}
        onTab={(v) => navigate(`/reglages/profils/${v}`)}
      />
      {all && !list.length && <Empty text={t('No profile')} />}
      {all && list.length > 0 && (
        <div className="acc">
          <nav className="acc-groups" aria-label={t('Profiles')}>
            {list.map((p) => (
              <div
                key={p.id}
                role="button"
                tabIndex={0}
                className={`acc-group${p.id === cur?.id ? ' on' : ''}`}
                onClick={() => pick(p.id)}
                onKeyDown={(e) => e.key === 'Enter' && pick(p.id)}
              >
                <span className="acc-group-av">{(p.name || '?').slice(0, 1).toUpperCase()}</span>
                <span className="acc-group-txt">
                  <b>{p.name}</b>
                  <small>{summary(p).join(' · ')}</small>
                </span>
                <RowTag edits={pending.find((c) => c.kind === 'profile' && c.key === p.id)?.edits} />
                {!!p.usedBy?.length && (
                  <span className="st-badge" title={t('Used by')}>
                    {p.usedBy.length}
                  </span>
                )}
              </div>
            ))}
          </nav>
          {draft && o && (
            <section className="acc-detail">
              <header className="acc-head">
                <h2>{draft.name || '—'}</h2>
                <span className="st-spacer" />
                <button type="button" className="st-btn small" disabled={busy || dirty} onClick={() => void create({ ...draft, usedBy: undefined, $delete: undefined }, `${draft.name} 2`)}>
                  <Copy size={13} /> {t('Duplicate')}
                </button>
                <button type="button" className="st-btn small danger" disabled={busy || used.length > 0} title={used.length ? t('In use') : undefined} onClick={remove}>
                  <Trash2 size={13} /> {gone ? t('Keep') : t('Delete')}
                </button>
              </header>
              <div className="acc-rubrics">
                {rubric(t('Profile'), [
                  line(t('Name'), <input value={draft.name} aria-label={t('Name')} onChange={(e) => set({ name: e.target.value })} />, 'name'),
                  line(
                    t('Used by'),
                    <span className="core-prof-used">
                      {used.length ? (
                        used.map((u) => (
                          <span key={u.id} className="core-prof-pill">
                            {u.name}
                          </span>
                        ))
                      ) : (
                        <span className="st-muted">—</span>
                      )}
                    </span>,
                  ),
                ])}
                {draft.kind === 'video' && [
                  rubric(t('Video'), [
                    line(t('Codec'), <Dropdown value={draft.codec} options={opts(o.videoCodecs)} onChange={(v) => set({ codec: v })} />, 'codec'),
                    line(t('Bitrate'), <Num value={draft.rate} unit="Mb/s" onChange={(n) => set({ rate: n })} />, 'rate'),
                    line(t('Mode'), <Segmented value={draft.mode} options={opts(['CBR', 'VBR'])} onChange={(v) => set({ mode: v })} />, 'mode'),
                    line(t('Container'), <Dropdown value={draft.container} options={opts(o.videoBoxes)} onChange={(v) => set({ container: v })} />, 'container'),
                  ]),
                  rubric(t('Picture'), [
                    line(t('Resolution'), <Dropdown value={draft.size} options={opts(o.sizes)} onChange={(v) => set({ size: v })} />, 'size'),
                    line(t('Frame rate'), <Dropdown value={draft.fps} options={opts(o.rates)} onChange={(v) => set({ fps: v })} />, 'fps'),
                    line('GOP', <Num value={draft.gop} unit={t('fr.')} onChange={(n) => set({ gop: n })} />, 'gop'),
                  ]),
                  rubric(t('Sound'), [
                    line(
                      t('Audio'),
                      <Dropdown
                        value={draft.audio}
                        options={[{ value: '', label: '—' }, ...all.filter((p) => p.kind === 'audio').map((p) => ({ value: p.id, label: p.name }))]}
                        onChange={(v) => set({ audio: v })}
                      />,
                      'audio',
                    ),
                  ]),
                ]}
                {draft.kind === 'audio' &&
                  rubric(t('Sound'), [
                    line(t('Codec'), <Dropdown value={draft.codec} options={opts(o.audioCodecs)} onChange={(v) => set({ codec: v })} />, 'codec'),
                    line(t('Bitrate'), <Num value={draft.rate} unit="kb/s" onChange={(n) => set({ rate: n })} />, 'rate'),
                    line(t('Mode'), <Segmented value={draft.mode} options={opts(['CBR', 'VBR'])} onChange={(v) => set({ mode: v })} />, 'mode'),
                    line(t('Container'), <Dropdown value={draft.container} options={opts(o.audioBoxes)} onChange={(v) => set({ container: v })} />, 'container'),
                    line(t('Sample rate'), <Dropdown value={String(draft.hz)} options={o.hz.map((h) => ({ value: String(h), label: `${h / 1000} kHz` }))} onChange={(v) => set({ hz: Number(v) })} />, 'hz'),
                    line(t('Channels'), <Segmented value={String(draft.channels)} options={opts(o.channels)} onChange={(v) => set({ channels: Number(v) })} />, 'channels'),
                  ])}
                {draft.kind === 'image' &&
                  rubric(t('Image'), [
                    line(t('Format'), <Segmented value={draft.format} options={opts(o.images)} onChange={(v) => set({ format: v })} />, 'format'),
                    line(t('Max size'), <Num value={draft.max} unit="px" onChange={(n) => set({ max: n })} />, 'max'),
                    line(
                      t('Quality'),
                      <span className="core-prof-rng">
                        <input type="range" min={10} max={100} step={5} value={draft.quality} disabled={draft.format === 'PNG'} onChange={(e) => set({ quality: Number(e.target.value) })} />
                        <span className="st-num">{draft.quality} %</span>
                      </span>,
                      'quality',
                    ),
                  ])}
              </div>
            </section>
          )}
        </div>
      )}
    </>
  );
}
