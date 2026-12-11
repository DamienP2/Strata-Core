// Production › Profils : les profils de fichiers vidéo, son et image, nommés une fois ici et choisis
// par les plugins (leurs champs « profil ») ; « Utilisé par » dit lesquels.
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { AudioLines, Copy, FileCog, Film, Image, Plus, Trash2 } from 'lucide-react';
import { Dropdown, Empty, Field, SaveBar, Segmented, confirmDialog, t, toast } from '@strata/ui';
import { api } from '../api';
import { navigate } from '../router';
import { friendly } from '../errors';
import { useDraft } from '../draft';
import { useResource } from '../resource';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';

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

const kbps = (v: number) => (v >= 1000 ? `${+(v / 1000).toFixed(2)} Mb/s` : `${v} kb/s`);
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

const KIND_ICON: Record<Kind, typeof Film> = { video: Film, audio: AudioLines, image: Image };

const opts = (l: (string | number)[]) => l.map((x) => ({ value: String(x), label: String(x) }));

function Num({ value, unit, onChange }: { value: number; unit: string; onChange: (n: number) => void }) {
  return (
    <div className="core-unit">
      <input inputMode="numeric" value={value || ''} onChange={(e) => onChange(Number(e.target.value.replace(/\D/g, '')) || 0)} />
      <em>{unit}</em>
    </div>
  );
}

/** La liste des profils : une carte du bento, sans en-tête. */
function ListCard({ span = 1, children }: { span?: number; children: ReactNode }) {
  return (
    <section className="st-card core-prof-list" style={{ gridColumn: `span ${span}` }}>
      {children}
    </section>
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
  const d = useDraft<Profile>(cur, {
    read: async () => {
      const p = (await res.reload()).profiles.find((x) => x.id === curId);
      if (!p) throw new Error('this profile no longer exists');
      return p;
    },
    write: (body) => api('PUT', `/api/profiles/${body.id}`, body, { rev: res.rev() }),
  });
  const draft = d.view;
  const dirty = d.dirty;
  const set = d.set;
  const count = (k: Kind) => (all ?? []).filter((p) => p.kind === k).length;
  /** Un autre profil : les changements de celui-ci se perdraient, on demande. */
  const pick = async (id: string) => {
    if (id === curId) return;
    if (dirty && !(await confirmDialog({ title: t('Discard the changes?'), confirm: t('Discard'), danger: true }))) return;
    d.discard();
    setSel(id);
  };

  const create = async (base: Partial<Profile>, name: string) => {
    if (dirty && !(await confirmDialog({ title: t('Discard the changes?'), confirm: t('Discard'), danger: true }))) return;
    setBusy(true);
    try {
      const p = await api<Profile>('POST', '/api/profiles', { ...base, id: '', kind, name });
      d.discard();
      await res.reload();
      setSel(p.id);
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    if (!draft || !(await confirmDialog({ title: t('Delete {name}?', { name: draft.name }), confirm: t('Delete'), danger: true }))) return;
    try {
      await api('DELETE', `/api/profiles/${draft.id}`);
      d.discard();
      setSel(null);
      await res.reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };

  const used = cur?.usedBy ?? [];
  const Icon = KIND_ICON[kind];
  return (
    <>
      <PageHero
        icon={<FileCog size={26} />}
        title={t('Profiles')}
        actions={
          <button type="button" className="st-btn primary" disabled={busy || !all} onClick={() => void create(NEW[kind], t('New profile'))}>
            <Plus size={14} /> {t('New profile')}
          </button>
        }
        tabs={PROFILE_TABS.map((x) => ({ id: x.slug, label: t(x.label), count: all ? count(x.kind) : undefined }))}
        value={tab}
        onTab={(v) => navigate(`/reglages/profils/${v}`)}
      />
      {all && !list.length && <Empty text={t('No profile')} />}
      {all && list.length > 0 && (
        <Bento>
          <ListCard>
            {list.map((p) => (
              <button key={p.id} type="button" className={`core-prof-item${p.id === cur?.id ? ' on' : ''}`} onClick={() => void pick(p.id)}>
                <span>
                  <b>{p.name}</b>
                  <small className="st-mono">{summary(p).join(' · ')}</small>
                </span>
                {!!p.usedBy?.length && <span className="st-badge">{p.usedBy.length}</span>}
              </button>
            ))}
          </ListCard>
          {draft && o && (
            <Tile
              icon={<Icon size={15} />}
              title={draft.name || '—'}
              span={3}
              right={
                <>
                  <button type="button" className="st-btn small ghost" disabled={busy || dirty} onClick={() => void create({ ...draft, usedBy: undefined }, `${draft.name} 2`)}>
                    <Copy size={14} /> {t('Duplicate')}
                  </button>
                  <button type="button" className="st-btn small ghost" disabled={busy || used.length > 0} title={used.length ? t('In use') : undefined} onClick={() => void remove()}>
                    <Trash2 size={14} /> {t('Delete')}
                  </button>
                </>
              }
            >
              <div className="core-prof-grid">
                <Field label={t('Name')} className="core-prof-2">
                  <input value={draft.name} onChange={(e) => set({ name: e.target.value })} />
                </Field>
                <Field label={t('Used by')} className="core-prof-2">
                  <div className="core-prof-used">
                    {used.length ? (
                      used.map((u) => (
                        <span key={u.id} className="core-prof-pill">
                          {u.name}
                        </span>
                      ))
                    ) : (
                      <span className="st-muted">—</span>
                    )}
                  </div>
                </Field>
                {draft.kind === 'video' && (
                  <>
                    <Field label={t('Codec')}>
                      <Dropdown value={draft.codec} options={opts(o.videoCodecs)} onChange={(v) => set({ codec: v })} />
                    </Field>
                    <Field label={t('Bitrate')}>
                      <Num value={draft.rate} unit="Mb/s" onChange={(n) => set({ rate: n })} />
                    </Field>
                    <Field label={t('Mode')} group>
                      <Segmented value={draft.mode} options={opts(['CBR', 'VBR'])} onChange={(v) => set({ mode: v })} />
                    </Field>
                    <Field label={t('Container')}>
                      <Dropdown value={draft.container} options={opts(o.videoBoxes)} onChange={(v) => set({ container: v })} />
                    </Field>
                    <Field label={t('Resolution')}>
                      <Dropdown value={draft.size} options={opts(o.sizes)} onChange={(v) => set({ size: v })} />
                    </Field>
                    <Field label={t('Frame rate')}>
                      <Dropdown value={draft.fps} options={opts(o.rates)} onChange={(v) => set({ fps: v })} />
                    </Field>
                    <Field label="GOP">
                      <Num value={draft.gop} unit={t('fr.')} onChange={(n) => set({ gop: n })} />
                    </Field>
                    <Field label={t('Audio')}>
                      <Dropdown
                        value={draft.audio}
                        options={[{ value: '', label: '—' }, ...all.filter((p) => p.kind === 'audio').map((p) => ({ value: p.id, label: p.name }))]}
                        onChange={(v) => set({ audio: v })}
                      />
                    </Field>
                  </>
                )}
                {draft.kind === 'audio' && (
                  <>
                    <Field label={t('Codec')}>
                      <Dropdown value={draft.codec} options={opts(o.audioCodecs)} onChange={(v) => set({ codec: v })} />
                    </Field>
                    <Field label={t('Bitrate')}>
                      <Num value={draft.rate} unit="kb/s" onChange={(n) => set({ rate: n })} />
                    </Field>
                    <Field label={t('Mode')} group>
                      <Segmented value={draft.mode} options={opts(['CBR', 'VBR'])} onChange={(v) => set({ mode: v })} />
                    </Field>
                    <Field label={t('Container')}>
                      <Dropdown value={draft.container} options={opts(o.audioBoxes)} onChange={(v) => set({ container: v })} />
                    </Field>
                    <Field label={t('Sample rate')}>
                      <Dropdown value={String(draft.hz)} options={o.hz.map((h) => ({ value: String(h), label: `${h / 1000} kHz` }))} onChange={(v) => set({ hz: Number(v) })} />
                    </Field>
                    <Field label={t('Channels')} group>
                      <Segmented value={String(draft.channels)} options={opts(o.channels)} onChange={(v) => set({ channels: Number(v) })} />
                    </Field>
                  </>
                )}
                {draft.kind === 'image' && (
                  <>
                    <Field label={t('Format')} group>
                      <Segmented value={draft.format} options={opts(o.images)} onChange={(v) => set({ format: v })} />
                    </Field>
                    <Field label={t('Max size')}>
                      <Num value={draft.max} unit="px" onChange={(n) => set({ max: n })} />
                    </Field>
                    <Field label={t('Quality')}>
                      <div className="core-prof-rng">
                        <input type="range" min={10} max={100} step={5} value={draft.quality} disabled={draft.format === 'PNG'} onChange={(e) => set({ quality: Number(e.target.value) })} />
                        <span className="st-mono">{draft.quality} %</span>
                      </div>
                    </Field>
                  </>
                )}
              </div>
            </Tile>
          )}
        </Bento>
      )}
      <SaveBar {...d.bar} />
    </>
  );
}
