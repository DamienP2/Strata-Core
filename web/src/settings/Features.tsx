// Réglages › Système › Fonctions : les fonctions du Core qu'on active ou qu'on coupe (ST 2110,
// JPEG XS, IPMX et ses options, Dante, NDI, flux réseau). Une fonction coupée disparaît des
// réglages et ne tourne plus ; une bibliothèque ou une licence qui manque est dite, sans bloquer.
import { Fragment, useRef } from 'react';
import { create } from 'zustand';
import { FileKey, Radio, ToggleRight, Trash2, Upload, Waves } from 'lucide-react';
import { Switch, confirmDialog, formatBytes, t, toast } from '@strata/ui';
import { ApiError, api, useApp } from '../api';
import { friendly } from '../errors';
import { useRepeat } from '../poll';
import { PageHero } from './PageHero';
import { Tile } from './Bento';
import { Row, State } from './Rows';

export interface Feature {
  id: string;
  name: string;
  /** Réglée active (sans regarder celles qu'elle demande). */
  chosen: boolean;
  /** Active, et celles qu'elle demande aussi. */
  on: boolean;
  default: boolean;
  needs: string[];
  available: boolean;
  why?: string | null;
  license?: { present: boolean; bytes?: number | null; sha256?: string | null } | null;
}

/** Les fonctions, relues par la page et par la navigation (une coupée n'y est plus). */
export const useFeatures = create<{ list: Feature[] | null; busy: string[] }>(() => ({ list: null, busy: [] }));

export async function loadFeatures() {
  try {
    const r = await api<{ features: Feature[] }>('GET', '/api/features');
    useFeatures.setState({ list: r.features });
  } catch {
    /* pas administrateur, ou serveur absent : tout reste montré */
  }
}

// Changées ailleurs (un autre administrateur) : relues aussitôt (la page et la navigation).
useApp.subscribe((st, prev) => {
  if (prev.revs.features !== undefined && st.revs.features !== prev.revs.features && useFeatures.getState().list) void loadFeatures();
});

/** Active (vrai tant que la liste n'est pas lue : rien ne disparaît par erreur). */
export function featureOn(list: Feature[] | null, id: string) {
  return list?.find((f) => f.id === id)?.on ?? true;
}

const GROUPS = [
  { title: 'Media over IP', icon: Waves, ids: ['st2110', 'jpegxs', 'ipmx', 'ipmx-privacy', 'hdcp', 'dante'] },
  { title: 'Other sources and outputs', icon: Radio, ids: ['ndi', 'streams'] },
];

export function FeaturesPage() {
  const list = useFeatures((s) => s.list);
  const busy = useFeatures((s) => s.busy);
  const hero = <PageHero icon={<ToggleRight size={26} />} title={t('Features')} />;
  // Pas encore lue (le serveur redémarre) : redemandée.
  useRepeat(!list && 'features', 3000, () => loadFeatures());
  if (!list) return hero;
  // Un interrupteur : montré aussitôt, désactivé pendant l'envoi, remis comme avant si refusé.
  const set = async (f: Feature, on: boolean) => {
    const before = list;
    useFeatures.setState({ list: list.map((x) => (x.id === f.id ? { ...x, chosen: on } : x)), busy: [...useFeatures.getState().busy, f.id] });
    try {
      const r = await api<{ features: Feature[] }>('PUT', `/api/features/${encodeURIComponent(f.id)}`, { on });
      useFeatures.setState({ list: r.features });
    } catch (e) {
      useFeatures.setState({ list: before });
      toast(friendly(e), 'error');
    } finally {
      useFeatures.setState((st) => ({ busy: st.busy.filter((x) => x !== f.id) }));
    }
  };
  const nameOf = (id: string) => t(list.find((f) => f.id === id)?.name ?? id);
  // Ce que l'interrupteur ne dit pas : pas disponible, ou en attente d'une autre fonction.
  const state = (f: Feature) =>
    f.on ? (
      !f.available && <State tone="warn">{t('Not available')}</State>
    ) : f.chosen ? (
      <State>{t('Waiting for {name}', { name: f.needs.filter((n) => !featureOn(list, n)).map(nameOf).join(', ') })}</State>
    ) : null;
  const licensed = list.filter((f) => f.license);
  // La première carte tient deux rangées, les autres à côté.
  const [first, ...rest] = GROUPS;
  const card = (g: (typeof GROUPS)[number], className?: string) => (
    <Tile key={g.title} icon={<g.icon size={15} />} title={t(g.title)} span={2} className={className}>
      <div className="core-sys-rows core-sys-feat">
        {list
          .filter((f) => g.ids.includes(f.id))
          .map((f) => (
            <Fragment key={f.id}>
              <Row label={t(f.name)} className={f.needs.length ? 'sub' : undefined}>
                {state(f)}
                <Switch checked={f.chosen} disabled={busy.includes(f.id)} onChange={(on) => void set(f, on)} title={t(f.name)} />
              </Row>
              {f.chosen && !f.available && f.why && <p className="core-sys-why">{friendly(f.why)}</p>}
            </Fragment>
          ))}
      </div>
    </Tile>
  );
  return (
    <>
      {hero}
      <div className="core-bento">
        {card(first, licensed.length + rest.length > 1 ? 'core-sys-tall' : undefined)}
        {rest.map((g) => card(g))}
        {licensed.map((f) => (
          <License key={f.id} f={f} onList={(l) => useFeatures.setState({ list: l })} />
        ))}
      </div>
    </>
  );
}

/** La licence d'une fonction (HDCP : le fichier de clés fourni par DCP LLC). */
function License({ f, onList }: { f: Feature; onList: (l: Feature[]) => void }) {
  const picker = useRef<HTMLInputElement>(null);
  const send = async (file: File) => {
    try {
      const res = await fetch(`/api/features/${encodeURIComponent(f.id)}/license`, { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/octet-stream' }, body: file });
      if (!res.ok) throw new ApiError(res.status, await res.text());
      onList(((await res.json()) as { features: Feature[] }).features);
      toast(t('License added'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const remove = async () => {
    if (!(await confirmDialog({ title: t('Remove the license?'), confirm: t('Remove'), danger: true }))) return;
    try {
      onList((await api<{ features: Feature[] }>('DELETE', `/api/features/${encodeURIComponent(f.id)}/license`)).features);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const l = f.license!;
  const sha = l.sha256 ?? '';
  return (
    <Tile
      icon={<FileKey size={15} />}
      title={f.id === 'hdcp' ? t('HDCP license') : `${t('License')} · ${t(f.name)}`}
      span={2}
      right={l.present ? <State tone="ok">{t('Present')}</State> : <State>{t('No license')}</State>}
    >
      {l.present && (
        <div className="core-sys-rows">
          <Row label={t('Key file')}>
            <span className="st-num">{formatBytes(l.bytes ?? 0)}</span>
          </Row>
          <Row label="SHA-256" title={sha}>
            <span className="st-mono">{sha.length > 16 ? `${sha.slice(0, 8)}…${sha.slice(-4)}` : sha}</span>
          </Row>
        </div>
      )}
      <div className="core-sys-foot">
        <button type="button" className="st-btn small" onClick={() => picker.current?.click()}>
          <Upload size={13} /> {l.present ? t('Replace') : t('Add the license')}
        </button>
        {l.present && (
          <button type="button" className="st-btn small danger" onClick={() => void remove()}>
            <Trash2 size={13} /> {t('Remove')}
          </button>
        )}
      </div>
      <input ref={picker} type="file" hidden onChange={(e) => {
        const file = e.target.files?.[0];
        // Vidé : le même fichier peut être choisi de nouveau.
        e.target.value = '';
        if (file) void send(file);
      }} />
    </Tile>
  );
}
