// Réglages › un plugin : ce que le Core règle pour lui (Droits ; Stockage : ses espaces et ses envois)
// et ses réglages propres, qu'il décrit (`settings` de sa fiche) et que le Core affiche avec ses composants.
// Le contrat : docs/APPLIS.md (« Les réglages d'une appli »).
import { plainName } from '../icons';
import { useCallback, useEffect, useState, type ComponentType } from 'react';
import {
  Activity,
  ArrowRight,
  Cast,
  Clock,
  Disc,
  Film,
  FolderLock,
  Gauge,
  HardDrive,
  Info,
  KeyRound,
  MonitorPlay,
  Radio,
  Scissors,
  Settings as Cog,
  SlidersHorizontal,
  Upload,
} from 'lucide-react';
import { Badge, Card, Dropdown, Field, FieldGrid, NumberField, PageHead, SaveBar, Switch, formatBytes, t, toast, type DropOption } from '@strata/ui';
import { api, revOf } from '../api';
import { putEntry, setValue, useDraft } from '../draft';
import { useResource } from '../resource';
import { friendly } from '../errors';
import { navigate } from '../router';
import type { ApiDecl, ControlDecl } from './AppControl';
import { SendsCard } from './AppAccess';

// ---------- Ce que le Core sait de l'appli ----------

interface StorageDecl {
  id: string;
  name: string;
  description?: string;
  local?: boolean;
  keep?: string;
}
export interface RightDecl {
  id: string;
  name: string;
  group?: string;
  default?: boolean;
}
interface Manifest {
  id: string;
  name: string;
  settings?: string;
  control?: ControlDecl | null;
  api?: ApiDecl | null;
  storage?: StorageDecl[];
  sends?: { name: string } | null;
  outputs?: { name: string } | null;
  rights?: RightDecl[];
  scopes?: { sources?: boolean; app_sources?: boolean };
  mos?: unknown;
}
interface Space {
  place: string;
  limitGb: number;
}
export interface AppConf {
  visible: string[];
  /** L'accès est limité à `visible`, même vide (aucun groupe : les administrateurs seuls). */
  restricted?: boolean;
  rights: Record<string, string[]>;
  sources: Record<string, string[]>;
  storage: Record<string, Space>;
  sends: string[];
}
interface Volume {
  mount: string;
  device: string;
  fs: string;
  total: number;
  free: number;
  data: boolean;
}
interface SpaceView {
  decl: StorageDecl;
  conf: Space;
  dir: string;
  mount: string;
  bytes: number | null;
  total: number;
  free: number;
}
export interface ConfView {
  manifest: Manifest;
  conf: AppConf;
  spaces: SpaceView[];
  volumes: Volume[];
  servers: { id: string; name: string; kind: string; address: string }[];
  groups: { id: string; name: string }[];
  sources: { key: string; label: string; kind: string }[];
}

// ---------- Ses réglages propres ----------

export interface SettingField {
  key: string;
  /** `sources` : une liste ordonnée de sources du Core (leurs clés). */
  /** `sets` : des ensembles nommés de choix (`[{name, items}]`, les choix dans `options`). */
  type: 'switch' | 'number' | 'select' | 'text' | 'secret' | 'sources' | 'list' | 'sets';
  label: string;
  hint?: string;
  value: unknown;
  unit?: string;
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
  options?: { value: string; label: string; sub?: string; group?: string }[];
  /** Montré avec cet espace de stockage (Stockage), et pas dans sa section. */
  space?: string;
  /** `list` : les colonnes d'une ligne. */
  columns?: ListColumn[];
}
interface ListColumn {
  key: string;
  label: string;
  type?: 'text' | 'number' | 'switch' | 'select';
  placeholder?: string;
  /** `select` : les choix. */
  options?: { value: string; label: string; sub?: string }[];
  /** Largeur relative (1 par défaut). */
  width?: number;
}
interface SettingCard {
  title: string;
  icon?: string;
  description?: string;
  fields: SettingField[];
}
export interface SettingSection {
  id: string;
  name: string;
  /** Montrée ailleurs que dans la page de l'appli : `newsroom/connectors`, `newsroom/rooms`,
   *  `newsroom/protocol` (Réglages › Rédaction). */
  place?: string;
  icon?: string;
  description?: string;
  /** Une page de l'appli (un chemin chez elle), montrée telle quelle dans l'onglet. */
  page?: string;
  cards: SettingCard[];
}
export interface SettingsDoc {
  sections: SettingSection[];
}

const ICONS: Record<string, ComponentType<{ size?: number }>> = {
  activity: Activity,
  cast: Cast,
  clock: Clock,
  film: Film,
  gauge: Gauge,
  'key-round': KeyRound,
  'monitor-play': MonitorPlay,
  radio: Radio,
  scissors: Scissors,
  settings: Cog,
  'sliders-horizontal': SlidersHorizontal,
  upload: Upload,
};
export const sectionIcon = (name?: string): ComponentType<{ size?: number }> => (name && ICONS[name]) || SlidersHorizontal;

/** Les sections qui ont encore des champs une fois ceux des espaces de stockage mis à part, et
 *  celles montrées ailleurs (`place`) laissées de côté. */
export const ownSections = (doc: SettingsDoc | null) =>
  (doc?.sections ?? []).filter((s) => !s.place && (!!s.page || (s.cards ?? []).some((c) => c.fields.some((f) => !f.space))));

/** Les sections faites de champs : des cartes de l'onglet Réglages. */
export const fieldSections = (doc: SettingsDoc | null) => ownSections(doc).filter((s) => !s.page);
/** Les sections qui sont des éditeurs (une page de l'appli) : chacune son onglet. */
export const pageSections = (doc: SettingsDoc | null) => ownSections(doc).filter((s) => !!s.page);

/** Une section qui est une page de l'appli : elle s'y règle elle-même. */
export function AppFramePage({ url, title }: { url: string; title: string }) {
  return <iframe className="core-appframe" src={url} title={title} />;
}

/** Ce que le Core règle pour l'appli : relu quand l'appli, les accès ou les sources changent. */
export function useConf(id: string) {
  const [error, setError] = useState<string | null>(null);
  const res = useResource<ConfView>(`/api/apps/${id}/conf`, ['apps', 'access', 'sources', 'groups', 'storage', 'streams', 'hardware'], { quiet: true });
  const reload = useCallback(async () => {
    try {
      const v = await res.reload();
      setError(null);
      return v;
    } catch (e) {
      setError(friendly(e));
    }
  }, [res.reload]); // eslint-disable-line react-hooks/exhaustive-deps
  return { view: res.data, error, reload };
}

/** Ses réglages propres (l'appli doit tourner) : relus quand l'appli change. */
export function useOwnSettings(id: string, declared: boolean) {
  const res = useResource<SettingsDoc>(declared ? `/api/apps/${id}/settings` : null, 'apps', { quiet: true });
  return { doc: res.data, error: null as string | null, setDoc: (d: SettingsDoc) => res.set(d) };
}

type SourceRef = { key: string; label: string; kind: string };

/** Des sources du Core, dans un ordre : retirées d'un clic, ajoutées par la liste. */
function SourcesField({ value, onChange, sources }: { value: string[]; onChange: (v: string[]) => void; sources: SourceRef[] }) {
  const label = (k: string) => sources.find((s) => s.key === k)?.label ?? k;
  const left = sources.filter((s) => !value.includes(s.key));
  return (
    <div className="core-sources-field">
      <div className="core-chips">
        {value.length === 0 && <span className="st-muted">{t('None')}</span>}
        {value.map((k, i) => (
          <span key={k} className="core-chip on core-chip-x">
            <span className="st-muted">{i + 1}</span> {label(k)}
            <button type="button" aria-label={t('Remove')} onClick={() => onChange(value.filter((x) => x !== k))}>
              ×
            </button>
          </span>
        ))}
      </div>
      {left.length > 0 && (
        <Dropdown value="" placeholder={t('+ Add a source')} options={left.map((s) => ({ value: s.key, label: s.label, note: s.kind }))} onChange={(k) => onChange([...value, k])} />
      )}
    </div>
  );
}

type Row = Record<string, unknown>;

/** Des lignes de même forme (des appareils, des adresses…) : ajoutées, changées, retirées. */
function ListField({ columns, value, onChange }: { columns: ListColumn[]; value: Row[]; onChange: (v: Row[]) => void }) {
  const grid = { gridTemplateColumns: `${columns.map((c) => (c.type === 'switch' ? 'auto' : `${c.width ?? 1}fr`)).join(' ')} 28px` };
  const blank = (): Row => Object.fromEntries(columns.map((c) => [c.key, c.type === 'switch' ? true : c.type === 'number' ? 0 : '']));
  const set = (i: number, k: string, v: unknown) => onChange(value.map((r, j) => (j === i ? { ...r, [k]: v } : r)));
  return (
    <div className="core-list-field">
      {value.length > 0 && (
        <div className="core-list-row head" style={grid}>
          {columns.map((c) => (
            <span key={c.key}>{c.label}</span>
          ))}
          <span />
        </div>
      )}
      {value.map((r, i) => (
        <div key={i} className="core-list-row" style={grid}>
          {columns.map((c) =>
            c.type === 'switch' ? (
              <Switch key={c.key} checked={!!r[c.key]} onChange={(v) => set(i, c.key, v)} label="" />
            ) : c.type === 'number' ? (
              <input key={c.key} type="number" value={typeof r[c.key] === 'number' ? String(r[c.key]) : ''} placeholder={c.placeholder} onChange={(e) => set(i, c.key, e.target.value === '' ? 0 : Number(e.target.value))} />
            ) : c.type === 'select' ? (
              <Dropdown key={c.key} value={String(r[c.key] ?? '')} options={[{ value: '', label: c.placeholder ?? '—' }, ...(c.options ?? [])]} onChange={(v) => set(i, c.key, v)} />
            ) : (
              <input key={c.key} value={String(r[c.key] ?? '')} placeholder={c.placeholder} onChange={(e) => set(i, c.key, e.target.value)} />
            ),
          )}
          <button type="button" className="st-icon-btn ghost" aria-label={t('Remove')} onClick={() => onChange(value.filter((_, j) => j !== i))}>
            ×
          </button>
        </div>
      ))}
      <div>
        <button type="button" className="st-btn small ghost" onClick={() => onChange([...value, blank()])}>
          {t('+ Add')}
        </button>
      </div>
    </div>
  );
}

type NamedSet = { name: string; items: string[] };

/** Des ensembles nommés (des régies…) : chacun coche ses choix parmi ceux proposés. */
function SetsField({ options, value, onChange, placeholder }: { options: NonNullable<SettingField['options']>; value: NamedSet[]; onChange: (v: NamedSet[]) => void; placeholder?: string }) {
  const groups = [...new Set(options.map((o) => o.group ?? ''))];
  const set = (i: number, p: Partial<NamedSet>) => onChange(value.map((r, j) => (j === i ? { ...r, ...p } : r)));
  return (
    <div className="core-sets">
      {value.map((r, i) => (
        <div key={i} className="core-set">
          <div className="core-set-head">
            <input value={r.name} placeholder={placeholder} onChange={(e) => set(i, { name: e.target.value })} />
            <button type="button" className="st-icon-btn ghost" aria-label={t('Remove')} onClick={() => onChange(value.filter((_, j) => j !== i))}>
              ×
            </button>
          </div>
          {groups.map((g) => (
            <div key={g} className="core-set-line">
              {g && <span className="st-muted">{plainName(g)}</span>}
              <div className="core-chips">
                {options
                  .filter((o) => (o.group ?? '') === g)
                  .map((o) => {
                    const on = r.items.includes(o.value);
                    return (
                      <button key={o.value} type="button" aria-pressed={on} className={`core-pick${on ? ' on' : ''}`} onClick={() => set(i, { items: on ? r.items.filter((x) => x !== o.value) : [...r.items, o.value] })}>
                        {o.label}
                      </button>
                    );
                  })}
              </div>
            </div>
          ))}
        </div>
      ))}
      <div>
        <button type="button" className="st-btn small ghost" onClick={() => onChange([...value, { name: '', items: [] }])}>
          {t('+ Add')}
        </button>
      </div>
    </div>
  );
}

/** Un réglage tel que l'appli l'a décrit. */
export function OwnField({ f, value, onChange, sources = [] }: { f: SettingField; value: unknown; onChange: (v: unknown) => void; sources?: SourceRef[] }) {
  switch (f.type) {
    case 'list':
      return <ListField columns={f.columns ?? []} value={Array.isArray(value) ? (value as Row[]) : []} onChange={onChange} />;
    case 'sets':
      return <SetsField options={f.options ?? []} value={Array.isArray(value) ? (value as NamedSet[]) : []} onChange={onChange} placeholder={f.placeholder} />;
    case 'sources':
      return <SourcesField value={Array.isArray(value) ? (value as string[]) : []} onChange={onChange} sources={sources} />;
    case 'switch':
      return <Switch checked={!!value} onChange={onChange} label={f.label} />;
    case 'number':
      return (
        <div className="core-limit">
          <NumberField value={typeof value === 'number' ? value : 0} min={f.min} max={f.max} step={f.step ?? 1} onChange={onChange} />
          {f.unit && <span className="st-muted">{f.unit}</span>}
        </div>
      );
    case 'select':
      return <Dropdown value={String(value ?? '')} options={(f.options ?? []).map((o) => ({ value: o.value, label: o.label, sub: o.sub }))} onChange={onChange} />;
    case 'secret':
      return <input type="password" value={String(value ?? '')} placeholder={f.placeholder} autoComplete="new-password" onChange={(e) => onChange(e.target.value)} />;
    default:
      return <input value={String(value ?? '')} placeholder={f.placeholder} onChange={(e) => onChange(e.target.value)} />;
  }
}

/**
 * Les champs qu'un <label> peut porter : un seul contrôle. Les autres (interrupteur, nombre, listes)
 * dans un <div>, sinon un clic sur le libellé ou l'aide change la valeur (l'interrupteur s'inverse).
 */
const LABELLED: SettingField['type'][] = ['select', 'text', 'secret'];

/** Un champ et son libellé (un interrupteur porte son libellé lui-même). */
export function OwnFieldRow({ f, value, onChange, by, sources }: { f: SettingField; value: unknown; onChange: (v: unknown) => void; by?: string; sources?: SourceRef[] }) {
  const label = (
    <>
      {f.type === 'switch' ? '' : f.label}
      {by && <span className="core-declared" title={t('Setting of {app}, shown by the Core', { app: by })}>{by}</span>}
    </>
  );
  return (
    <Field label={label} hint={f.hint} group={!LABELLED.includes(f.type)} className={f.type === 'list' || f.type === 'sets' ? 'core-wide' : undefined}>
      <OwnField f={f} value={value} onChange={onChange} sources={sources} />
    </Field>
  );
}

/** Les valeurs changées d'un document de réglages, et leur enregistrement. */
export function useEdits(id: string, doc: SettingsDoc | null, setDoc: (d: SettingsDoc) => void) {
  const [edits, setEdits] = useState<Record<string, unknown>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const valueOf = (f: SettingField) => (f.key in edits ? edits[f.key] : f.value);
  const set = (f: SettingField, v: unknown) => {
    setEdits((e) => setValue(e, f.key, v, f.value));
    setError(null);
  };
  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      setDoc(await api<SettingsDoc>('PUT', `/api/apps/${id}/settings`, { values: edits }));
      setEdits({});
      return true;
    } catch (e) {
      setError(friendly(e));
      return false;
    } finally {
      setSaving(false);
    }
  };
  useEffect(() => setEdits({}), [id, doc === null]);
  const discard = () => {
    setEdits({});
    setError(null);
  };
  return { edits, dirty: Object.keys(edits).length > 0, saving, error, valueOf, set, save, discard };
}

/** L'onglet Réglages : les cartes de toutes ses sections faites de champs, enregistrées ensemble. */
export function SettingsTab({ id, doc, setDoc, sources }: { id: string; doc: SettingsDoc; setDoc: (d: SettingsDoc) => void; sources?: SourceRef[] }) {
  const e = useEdits(id, doc, setDoc);
  const cards = fieldSections(doc).flatMap((s) =>
    s.cards.map((c, i) => ({ key: `${s.id}/${i}`, title: c.title, icon: c.icon ?? s.icon, fields: c.fields.filter((f) => !f.space) })),
  );
  const wide = (f: SettingField) => f.type === 'list' || f.type === 'sets' || f.type === 'sources';
  return (
    <>
      <div className="ctl-cards">
        {cards
          .filter((c) => c.fields.length)
          .map((c) => {
            const Icon = sectionIcon(c.icon);
            return (
              <section key={c.key} className="ctl-card">
                <header>
                  <Icon size={15} />
                  <span>{c.title}</span>
                </header>
                <div className="ctl-rows">
                  {c.fields.map((f) => (
                    <div key={f.key} className={`ctl-row${wide(f) ? ' wide' : ''}`} title={f.hint}>
                      <span>{f.label}</span>
                      <div className="ctl-field">
                        <OwnField f={f.type === 'switch' ? { ...f, label: '' } : f} value={e.valueOf(f)} onChange={(v) => e.set(f, v)} sources={sources} />
                      </div>
                    </div>
                  ))}
                </div>
              </section>
            );
          })}
      </div>
      <SaveBar dirty={e.dirty} saving={e.saving} error={e.error} onSave={() => void e.save()} onDiscard={e.discard} />
    </>
  );
}

// ---------- Stockage ----------

/** Un Go des limites : 1024³ octets (comme les tailles montrées). */
const GB = 1024 ** 3;
/** Un espace sans réglage : le dossier donné par le Core, sans limite. */
const NO_SPACE: Space = { place: '', limitGb: 0 };
const pct = (v: number, of: number) => (of > 0 ? Math.max(0, Math.min(100, (v / of) * 100)) : 0);

export function StoragePageOfApp({ id, appName, view, reload, doc, setDoc }: { id: string; appName: string; view: ConfView; reload: () => Promise<ConfView | void>; doc: SettingsDoc | null; setDoc: (d: SettingsDoc) => void }) {
  // Seuls les champs changés ici sont gardés : une relecture n'efface pas une saisie en cours.
  const d = useDraft<AppConf>(view.conf, {
    read: async () => {
      const v = await reload();
      return v ? v.conf : view.conf;
    },
    write: async (body) => {
      const r = await api<{ restarted: boolean }>('PUT', `/api/apps/${id}/conf`, body, { rev: revOf(`/api/apps/${id}/conf`) });
      if (r.restarted) toast(t('{app} restarted with its new folders', { app: appName }));
    },
  });
  const conf = d.view ?? view.conf;
  const e = useEdits(id, doc, setDoc);
  const spaceFields = (space: string) => (doc?.sections ?? []).flatMap((s) => s.cards.flatMap((c) => c.fields.filter((f) => f.space === space)));
  const spaceOf = (sid: string): Space => conf.storage[sid] ?? NO_SPACE;
  // Revenu à ce qu'a le serveur (absent : place du Core, sans limite), plus un changement.
  const setSpace = (sid: string, patch: Partial<Space>) => d.edit((c) => void (c.storage = putEntry(c.storage, sid, { ...(c.storage[sid] ?? NO_SPACE), ...patch }, view.conf.storage, NO_SPACE)));
  const dataMount = view.volumes.find((v) => v.data)?.mount ?? '/';
  const save = async () => {
    if (d.dirty && !(await d.save())) return;
    if (e.dirty) await e.save();
  };
  return (
    <>
      <PageHead title={t('Storage')} sub={t('Where {app} may write, and how much.', { app: appName })} />
      <div className="core-hint-row">
        <Info size={15} />
        <span>{t('The disks of the server, their volumes and their extension are managed in Strata Core.')}</span>
        <span className="st-spacer" />
        <button type="button" className="st-btn small ghost" onClick={() => navigate('/reglages/disques')}>
          {t('Strata Core › Disks')} <ArrowRight size={13} />
        </button>
      </div>
      {view.manifest.sends && <SendsCard id={id} appName={appName} view={view} reload={reload} />}
      {view.spaces.map((sv) => {
        const d = sv.decl;
        const sp = spaceOf(d.id);
        const place = sp.place || '';
        const options: DropOption[] = [
          ...view.volumes.map((v) => ({
            value: v.mount === dataMount ? '' : v.mount,
            label: v.mount === '/' ? t('System disk') : v.mount,
            group: t('Disks of this server'),
            note: t('{free} free', { free: formatBytes(v.free) }),
            icon: <Disc size={14} />,
            sub: v.data ? t('With the data of the Core') : `${v.device} · ${v.fs}`,
          })),
          ...view.servers
            .filter((s) => s.kind === 'dir')
            .map((s) => ({
              value: `server:${s.id}`,
              label: s.name,
              group: t('Storage servers'),
              icon: <HardDrive size={14} />,
              sub: d.local ? t('A disk of this server only: {app} writes without a pause', { app: appName }) : s.address,
              disabled: !!d.local,
            })),
        ];
        const limit = sp.limitGb * GB;
        const bytes = sv.bytes ?? 0;
        const fields = spaceFields(d.id);
        const moved = place !== (view.conf.storage[d.id]?.place ?? '');
        return (
          <Card
            key={d.id}
            icon={<FolderLock size={16} />}
            title={
              <>
                {d.name}
                {d.local && <Badge title={t('{app} writes without a pause: a disk of this server', { app: appName })}>{t('Local disk')}</Badge>}
              </>
            }
            actions={<span className="st-muted">{sv.bytes === null ? t('Measuring…') : limit > 0 ? t('{used} of {total}', { used: formatBytes(bytes), total: formatBytes(limit) }) : formatBytes(bytes)}</span>}
          >
            {d.description && <p className="st-muted core-note">{d.description}</p>}
            <div className="core-space-bar" title={limit > 0 ? t('{p} % of its limit', { p: Math.round(pct(bytes, limit)) }) : undefined}>
              <i style={{ width: `${pct(bytes, limit > 0 ? limit : sv.total)}%` }} />
            </div>
            <FieldGrid two>
              <Field label={t('Place')} hint={moved ? t('Saved: {app} restarts and writes in the new folder; the files already written stay in the old one.', { app: appName }) : <>{t('Folder given by the Core:')} <span className="st-mono">{sv.dir}</span></>}>
                <Dropdown value={place} options={options} onChange={(v) => setSpace(d.id, { place: v })} />
              </Field>
              <Field group label={t('Space limit')} hint={sp.limitGb > 0 ? t('Past it, {app} frees its space (the oldest files first).', { app: appName }) : t('All the space of the volume ({free} free).', { free: formatBytes(sv.free) })}>
                <div className="core-limit">
                  <Switch checked={sp.limitGb > 0} label={t('Limit')} onChange={(on) => setSpace(d.id, { limitGb: on ? Math.max(1, Math.round(Math.max(bytes, sv.total / 2) / GB)) : 0 })} />
                  {sp.limitGb > 0 && (
                    <>
                      <NumberField value={sp.limitGb} min={1} max={Math.max(1, Math.floor(sv.total / GB))} step={10} onChange={(v) => setSpace(d.id, { limitGb: Math.max(1, Math.round(v)) })} />
                      <span className="st-muted">{t('GB')}</span>
                    </>
                  )}
                </div>
              </Field>
            </FieldGrid>
            {fields.length > 0 && (
              <FieldGrid two>
                {fields.map((f) => (
                  <OwnFieldRow key={f.key} f={f} value={e.valueOf(f)} onChange={(v) => e.set(f, v)} by={appName} />
                ))}
              </FieldGrid>
            )}
          </Card>
        );
      })}
      <SaveBar
        dirty={d.dirty || e.dirty}
        saving={d.saving || e.saving}
        error={d.error ?? e.error}
        conflict={d.conflict}
        onSave={() => void save()}
        onDiscard={() => {
          d.discard();
          e.discard();
        }}
        onReload={d.bar.onReload}
      />
    </>
  );
}
