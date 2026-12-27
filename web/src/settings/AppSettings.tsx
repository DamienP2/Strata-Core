// Réglages › un plugin : ce que le Core règle pour lui (Droits ; Fichiers : ses espaces, les serveurs où il lit et ceux où il envoie)
// et ses réglages propres, qu'il décrit (`settings` de sa fiche) et que le Core affiche avec ses composants.
// Le contrat : docs/APPLIS.md (« Les réglages d'une appli »).
import { plainName } from '../icons';
import { useCallback, useEffect, useState, type ComponentType } from 'react';
import {
  Activity,
  Cast,
  Clock,
  Film,
  FolderLock,
  Gauge,
  HardDrive,
  KeyRound,
  MonitorPlay,
  Radio,
  Scissors,
  Settings as Cog,
  SlidersHorizontal,
  Upload,
} from 'lucide-react';
import { Dropdown, Field, NumberField, SaveBar, Switch, formatBytes, KeyValue, t, type FieldChange } from '@strata/ui';
import { api } from '../api';
import { navigate } from '../router';
import { setValue } from '../edits';
import { useResource } from '../resource';
import { friendly } from '../errors';
import type { ApiDecl, ControlDecl } from './AppControl';
import { FilesCard } from './AppAccess';
import { Tile } from './Bento';
import { GB, NO_SPACE, SpaceFault, fillTone, pct, placeOptions, type Space, type StorageServer, type Thresholds, type Volume } from './SpaceControls';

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
  /** Séparé de ces droits plus larges (repris par le Core). */
  was?: string[];
}
interface Manifest {
  id: string;
  name: string;
  settings?: string;
  control?: ControlDecl | null;
  api?: ApiDecl | null;
  storage?: StorageDecl[];
  sends?: { name: string } | null;
  /** Elle lit des fichiers sur les serveurs du Core (`[reads]`). */
  reads?: { name: string } | null;
  outputs?: { name: string } | null;
  inputs?: { path: string } | null;
  rights?: RightDecl[];
  scopes?: { sources?: boolean; app_sources?: boolean };
  mos?: unknown;
}
export interface AppConf {
  visible: string[];
  /** L'accès est limité à `visible`, même vide (aucun groupe : les administrateurs seuls). */
  restricted?: boolean;
  /** Ouverte à tous sauf ces groupes (créés après coup : sans accès tant qu'on ne le leur donne pas). */
  denied?: string[];
  rights: Record<string, string[]>;
  sources: Record<string, string[]>;
  storage: Record<string, Space>;
  sends: string[];
  /** Les serveurs où elle lit (à part de ceux où elle envoie). */
  reads?: string[];
}
interface SpaceView {
  decl: StorageDecl;
  conf: Space;
  dir: string;
  mount: string;
  bytes: number | null;
  total: number;
  free: number;
  /** Le détail par type de fichier, donné par le plugin (`usage` de l'espace) ; null : aucun. */
  parts?: { name: string; bytes: number }[] | null;
  /** En défaut : son serveur de fichiers pas monté, injoignable. */
  fault?: string | null;
}
export interface ConfView {
  manifest: Manifest;
  conf: AppConf;
  spaces: SpaceView[];
  volumes: Volume[];
  servers: StorageServer[];
  /** Les seuils de remplissage (Envoi des alertes). */
  thresholds?: Thresholds;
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
  /** Des ensembles dont les noms viennent d'ailleurs (les régies : page Postes). */
  fixed?: boolean;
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
  /** La page règle aussi les entrées et les sorties de l'appli : pas d'onglet Flux. */
  flows?: boolean;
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
  return { doc: res.data, error: res.data ? null : res.error, setDoc: (d: SettingsDoc) => res.set(d) };
}

type SourceRef = { key: string; label: string; kind: string };

/** Des sources du Core, dans un ordre, en lecture : le routage se fait dans Flux › Routage. */
function SourcesField({ value, sources }: { value: string[]; sources: SourceRef[] }) {
  const label = (k: string) => sources.find((s) => s.key === k)?.label ?? k;
  return (
    <div className="core-sources-field">
      <div className="core-chips">
        {value.length === 0 && <span className="st-muted">—</span>}
        {value.map((k, i) => (
          <span key={k} className="core-chip on">
            <span className="st-muted">{i + 1}</span> {label(k)}
          </span>
        ))}
      </div>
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
function SetsField({ options, value, onChange, placeholder, fixed }: { options: NonNullable<SettingField['options']>; value: NamedSet[]; onChange: (v: NamedSet[]) => void; placeholder?: string; fixed?: boolean }) {
  const groups = [...new Set(options.map((o) => o.group ?? ''))];
  const set = (i: number, p: Partial<NamedSet>) => onChange(value.map((r, j) => (j === i ? { ...r, ...p } : r)));
  return (
    <div className="core-sets">
      {value.map((r, i) => (
        <div key={i} className="core-set">
          <div className="core-set-head">
            {fixed ? (
              <b>{r.name}</b>
            ) : (
              <>
                <input value={r.name} placeholder={placeholder} onChange={(e) => set(i, { name: e.target.value })} />
                <button type="button" className="st-icon-btn ghost" aria-label={t('Remove')} onClick={() => onChange(value.filter((_, j) => j !== i))}>
                  ×
                </button>
              </>
            )}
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
      {!fixed && (
        <div>
          <button type="button" className="st-btn small ghost" onClick={() => onChange([...value, { name: '', items: [] }])}>
            {t('+ Add')}
          </button>
        </div>
      )}
    </div>
  );
}

/** Un réglage tel que l'appli l'a décrit. */
export function OwnField({ f, value, onChange, sources = [] }: { f: SettingField; value: unknown; onChange: (v: unknown) => void; sources?: SourceRef[] }) {
  switch (f.type) {
    case 'list':
      return <ListField columns={f.columns ?? []} value={Array.isArray(value) ? (value as Row[]) : []} onChange={onChange} />;
    case 'sets':
      return <SetsField options={f.options ?? []} value={Array.isArray(value) ? (value as NamedSet[]) : []} onChange={onChange} placeholder={f.placeholder} fixed={f.fixed} />;
    case 'sources':
      return <SourcesField value={Array.isArray(value) ? (value as string[]) : []} sources={sources} />;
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
export function OwnFieldRow({ f, value, onChange, changed }: { f: SettingField; value: unknown; onChange: (v: unknown) => void; changed?: FieldChange }) {
  return (
    <Field label={f.type === 'switch' ? '' : f.label} hint={f.hint} group={!LABELLED.includes(f.type)} className={f.type === 'list' || f.type === 'sets' ? 'core-wide' : undefined} changed={changed}>
      <OwnField f={f} value={value} onChange={onChange} />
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

// ---------- Fichiers ----------

export function StoragePageOfApp({ id, appName, view, doc, setDoc }: { id: string; appName: string; view: ConfView; doc: SettingsDoc | null; setDoc: (d: SettingsDoc) => void }) {
  // La place et la limite de chaque espace se règlent dans Système › Stockage, seul endroit : ici,
  // en lecture. Les champs du plugin rangés avec un espace restent ici, enregistrés par le plugin.
  const conf = view.conf;
  const e = useEdits(id, doc, setDoc);
  const spaceFields = (space: string) => (doc?.sections ?? []).flatMap((s) => s.cards.flatMap((c) => c.fields.filter((f) => f.space === space)));
  const spaceOf = (sid: string): Space => conf.storage[sid] ?? NO_SPACE;
  const toStorage = (
    <button type="button" className="st-btn small" onClick={() => navigate('/reglages/stockage')}>
      <HardDrive size={14} /> {t('Storage')}
    </button>
  );
  return (
    <>
      <div className="core-spaces">
        {view.spaces.map((sv) => {
          const decl = sv.decl;
          const sp = spaceOf(decl.id);
          const limit = sp.limitGb * GB;
          const bytes = sv.bytes ?? 0;
          const fields = spaceFields(decl.id);
          const place = placeOptions(view.volumes, view.servers, decl.local).find((o) => o.value === sp.place)?.label ?? (sp.place || '—');
          return (
            <Tile key={decl.id} icon={<FolderLock size={15} />} title={<span title={decl.description || undefined}>{decl.name}</span>} right={toStorage}>
              <div className="core-space-big">
                <b>{sv.fault ? '—' : sv.bytes === null ? '…' : formatBytes(bytes)}</b>
                <span>{limit > 0 ? t('of {total}', { total: formatBytes(limit) }) : t('without limit')}</span>
              </div>
              <div className="core-space-bar">
                <i className={sv.fault ? undefined : limit > 0 ? fillTone(bytes, limit, view.thresholds) : fillTone(sv.total - sv.free, sv.total, view.thresholds)} style={{ width: `${Math.max(pct(bytes, limit > 0 ? limit : sv.total), bytes > 0 ? 0.6 : 0)}%` }} />
              </div>
              {(sv.parts ?? []).length > 0 && (
                <div className="core-space-kinds">
                  {sv.parts!.map((k) => (
                    <span key={k.name}>
                      {k.name} <b>{formatBytes(k.bytes)}</b>
                    </span>
                  ))}
                </div>
              )}
              <div className="st-kvs">
                <KeyValue k={t('Place')}>{place}</KeyValue>
              </div>
              <SpaceFault fault={sv.fault} />
              {fields.map((f) => (
                <div key={f.key} title={f.hint}>
                  <Field label={f.label}>
                    <OwnField f={f.type === 'switch' ? { ...f, label: '' } : f} value={e.valueOf(f)} onChange={(v) => e.set(f, v)} />
                  </Field>
                </div>
              ))}
            </Tile>
          );
        })}
      </div>
      {(view.manifest.sends || view.manifest.reads) && <FilesCard id={id} appName={appName} view={view} />}
      <SaveBar dirty={e.dirty} saving={e.saving} error={e.error} onSave={() => void e.save()} onDiscard={e.discard} />
    </>
  );
}
