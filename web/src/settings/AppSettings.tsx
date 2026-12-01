// Réglages › une appli : ce que le Core règle pour elle (Accès et droits, Stockage) et ses réglages
// propres, qu'elle décrit (`settings` de sa fiche) et que le Core affiche avec ses composants.
// Le contrat : docs/APPLIS.md (« Les réglages d'une appli »).
import { useEffect, useMemo, useState, type ComponentType } from 'react';
import {
  Activity,
  ArrowRight,
  Cable,
  Cast,
  Clock,
  Disc,
  Eye,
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
import { Badge, Card, Dropdown, Empty, Field, FieldGrid, NumberField, PageHead, SaveBar, Switch, formatBytes, t, toast, type DropOption } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { navigate } from '../router';

// ---------- Ce que le Core sait de l'appli ----------

interface StorageDecl {
  id: string;
  name: string;
  description?: string;
  local?: boolean;
  keep?: string;
}
interface RightDecl {
  id: string;
  name: string;
  group?: string;
  default?: boolean;
}
interface Manifest {
  id: string;
  name: string;
  settings?: string;
  storage?: StorageDecl[];
  sends?: { name: string } | null;
  outputs?: { name: string } | null;
  rights?: RightDecl[];
  scopes?: { sources?: boolean };
}
interface Space {
  place: string;
  limitGb: number;
}
interface AppConf {
  visible: string[];
  rights: Record<string, string[]>;
  sources: Record<string, string[]>;
  storage: Record<string, Space>;
  sends: string[];
  outputs: string[];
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
  outputs: { id: string; name: string; url: string; kind?: 'stream' | 'ndi' | 'sdi' }[];
  groups: { id: string; name: string }[];
  sources: { key: string; label: string; kind: string }[];
}

// ---------- Ses réglages propres ----------

export interface SettingField {
  key: string;
  /** `sources` : une liste ordonnée de sources du Core (leurs clés). */
  type: 'switch' | 'number' | 'select' | 'text' | 'secret' | 'sources';
  label: string;
  hint?: string;
  value: unknown;
  unit?: string;
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
  options?: { value: string; label: string; sub?: string }[];
  /** Montré avec cet espace de stockage (Stockage), et pas dans sa section. */
  space?: string;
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
  icon?: string;
  description?: string;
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

/** Les sections qui ont encore des champs une fois ceux des espaces de stockage mis à part. */
export const ownSections = (doc: SettingsDoc | null) =>
  (doc?.sections ?? []).filter((s) => s.cards.some((c) => c.fields.some((f) => !f.space)));

/** Ce que le Core règle pour l'appli, relu à la demande. */
export function useConf(id: string) {
  const [view, setView] = useState<ConfView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = async () => {
    try {
      setView(await api<ConfView>('GET', `/api/apps/${id}/conf`));
      setError(null);
    } catch (e) {
      setError(friendly(e));
    }
  };
  useEffect(() => {
    setView(null);
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);
  return { view, error, reload: load };
}

/** Ses réglages propres (l'appli doit tourner). */
export function useOwnSettings(id: string, declared: boolean) {
  const [doc, setDoc] = useState<SettingsDoc | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = async () => {
    if (!declared) return;
    try {
      setDoc(await api<SettingsDoc>('GET', `/api/apps/${id}/settings`));
      setError(null);
    } catch (e) {
      setError(friendly(e));
    }
  };
  useEffect(() => {
    setDoc(null);
    setError(null);
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, declared]);
  return { doc, error, setDoc };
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

/** Un réglage tel que l'appli l'a décrit. */
function OwnField({ f, value, onChange, sources = [] }: { f: SettingField; value: unknown; onChange: (v: unknown) => void; sources?: SourceRef[] }) {
  switch (f.type) {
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

/** Un champ et son libellé (un interrupteur porte son libellé lui-même). */
function OwnFieldRow({ f, value, onChange, by, sources }: { f: SettingField; value: unknown; onChange: (v: unknown) => void; by?: string; sources?: SourceRef[] }) {
  const label = (
    <>
      {f.type === 'switch' ? '' : f.label}
      {by && <span className="core-declared" title={t('Setting of {app}, shown by the Core', { app: by })}>{by}</span>}
    </>
  );
  return (
    <Field label={label} hint={f.hint}>
      <OwnField f={f} value={value} onChange={onChange} sources={sources} />
    </Field>
  );
}

/** Les valeurs changées d'un document de réglages, et leur enregistrement. */
function useEdits(id: string, doc: SettingsDoc | null, setDoc: (d: SettingsDoc) => void) {
  const [edits, setEdits] = useState<Record<string, unknown>>({});
  const [saving, setSaving] = useState(false);
  const valueOf = (f: SettingField) => (f.key in edits ? edits[f.key] : f.value);
  const set = (f: SettingField, v: unknown) => setEdits((e) => ({ ...e, [f.key]: v }));
  const save = async () => {
    setSaving(true);
    try {
      setDoc(await api<SettingsDoc>('PUT', `/api/apps/${id}/settings`, { values: edits }));
      setEdits({});
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  useEffect(() => setEdits({}), [id, doc === null]);
  return { edits, dirty: Object.keys(edits).length > 0, saving, valueOf, set, save, discard: () => setEdits({}) };
}

/** Une section de réglages propres à l'appli. */
export function OwnSectionPage({ id, appName, section, doc, setDoc, sources }: { id: string; appName: string; section: SettingSection; doc: SettingsDoc; setDoc: (d: SettingsDoc) => void; sources?: SourceRef[] }) {
  const e = useEdits(id, doc, setDoc);
  const Icon = sectionIcon(section.icon);
  return (
    <>
      <PageHead title={section.name} sub={section.description ?? t('Settings of {app}.', { app: appName })} />
      {section.cards.map((c, i) => {
        const fields = c.fields.filter((f) => !f.space);
        if (!fields.length) return null;
        const CIcon = c.icon ? sectionIcon(c.icon) : Icon;
        return (
          <Card key={i} icon={<CIcon size={16} />} title={c.title}>
            {c.description && <p className="st-muted core-note">{c.description}</p>}
            <FieldGrid two={fields.length > 1 && fields.length % 3 !== 0}>
              {fields.map((f) => (
                <OwnFieldRow key={f.key} f={f} value={e.valueOf(f)} onChange={(v) => e.set(f, v)} sources={sources} />
              ))}
            </FieldGrid>
          </Card>
        );
      })}
      <SaveBar dirty={e.dirty} saving={e.saving} onSave={() => void e.save()} onDiscard={e.discard} />
    </>
  );
}

// ---------- Accès et droits ----------

export function AccessPage({ id, appName, view, reload }: { id: string; appName: string; view: ConfView; reload: () => Promise<void> }) {
  const m = view.manifest;
  const [conf, setConf] = useState<AppConf>(view.conf);
  const [saving, setSaving] = useState(false);
  useEffect(() => setConf(view.conf), [view]);
  const dirty = JSON.stringify(conf) !== JSON.stringify(view.conf);
  const rights = m.rights ?? [];
  const defaults = rights.filter((r) => r.default).map((r) => r.id);
  const given = (g: string) => conf.rights[g] ?? defaults;
  const toggle = (g: string, r: string) =>
    setConf((c) => {
      const cur = c.rights[g] ?? defaults;
      return { ...c, rights: { ...c.rights, [g]: cur.includes(r) ? cur.filter((x) => x !== r) : [...cur, r] } };
    });
  const allSources = (g: string) => !conf.sources[g] || conf.sources[g].includes('*');
  const toggleSource = (g: string, key: string) =>
    setConf((c) => {
      const cur = !c.sources[g] || c.sources[g].includes('*') ? view.sources.map((s) => s.key) : c.sources[g];
      const next = cur.includes(key) ? cur.filter((x) => x !== key) : [...cur, key];
      return { ...c, sources: { ...c.sources, [g]: next.length === view.sources.length ? ['*'] : next } };
    });
  const groupsOf = useMemo(() => {
    const out: { name: string; list: RightDecl[] }[] = [];
    for (const r of rights) {
      const name = r.group ?? '';
      const g = out.find((x) => x.name === name);
      if (g) g.list.push(r);
      else out.push({ name, list: [r] });
    }
    return out;
  }, [rights]);
  const save = async () => {
    setSaving(true);
    try {
      await api('PUT', `/api/apps/${id}/conf`, conf);
      await reload();
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  const visibleAll = conf.visible.length === 0;
  return (
    <>
      <PageHead title={t('Access and rights')} sub={t('Who sees {app} and what each group of the Core can do in it. Accounts and groups are managed in People.', { app: appName })} />
      <Card icon={<Eye size={16} />} title={t('Who sees the app')}>
        {view.groups.length === 0 ? (
          <p className="st-muted core-note">{t('No group yet: everyone signed in sees the app. Groups are made in People › Groups.')}</p>
        ) : (
          <>
            <div className="core-chips">
              <button type="button" className={`core-chip ${visibleAll ? 'on' : ''}`} onClick={() => setConf((c) => ({ ...c, visible: [] }))}>
                {t('Everyone')}
              </button>
              {view.groups.map((g) => {
                const on = conf.visible.includes(g.id);
                return (
                  <button key={g.id} type="button" className={`core-chip ${on ? 'on' : ''}`} onClick={() => setConf((c) => ({ ...c, visible: on ? c.visible.filter((x) => x !== g.id) : [...c.visible, g.id] }))}>
                    {g.name}
                  </button>
                );
              })}
            </div>
            <span className="st-field-hint">{t('The server’s administrators always see it.')}</span>
          </>
        )}
      </Card>
      {rights.length > 0 && (
        <Card icon={<KeyRound size={16} />} title={<>{t('Rights')}<span className="core-declared">{appName}</span></>}>
          {view.groups.length === 0 ? (
            <p className="st-muted core-note">{t('No group yet: make groups in People › Groups, then give them rights here. Administrators have every right.')}</p>
          ) : (
            <div className="core-matrix-wrap">
              <table className="core-matrix">
                <thead>
                  <tr>
                    <th>{t('Right')}</th>
                    {view.groups.map((g) => (
                      <th key={g.id}>{g.name}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {groupsOf.map((grp) => [
                    grp.name ? (
                      <tr key={`g-${grp.name}`} className="grp">
                        <td colSpan={view.groups.length + 1}>{grp.name}</td>
                      </tr>
                    ) : null,
                    ...grp.list.map((r) => (
                      <tr key={r.id}>
                        <td>{r.name}</td>
                        {view.groups.map((g) => (
                          <td key={g.id}>
                            <input type="checkbox" checked={given(g.id).includes(r.id)} onChange={() => toggle(g.id, r.id)} aria-label={`${r.name} · ${g.name}`} />
                          </td>
                        ))}
                      </tr>
                    )),
                  ])}
                </tbody>
              </table>
            </div>
          )}
          <span className="st-field-hint">{t('The rights are declared by the app; the Core gives them to the groups and tells the app those of the person signed in. Administrators have every right.')}</span>
        </Card>
      )}
      {m.scopes?.sources && view.groups.length > 0 && (
        <Card icon={<MonitorPlay size={16} />} title={t('Sources it can use')}>
          {view.sources.length === 0 ? (
            <p className="st-muted core-note">{t('No source on this server yet.')}</p>
          ) : (
            <div className="core-matrix-wrap">
              <table className="core-matrix">
                <thead>
                  <tr>
                    <th>{t('Source of the Core')}</th>
                    {view.groups.map((g) => (
                      <th key={g.id}>{g.name}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {view.sources.map((s) => (
                    <tr key={s.key}>
                      <td>
                        {s.label}
                        <small>{s.kind}</small>
                      </td>
                      {view.groups.map((g) => (
                        <td key={g.id}>
                          <input type="checkbox" checked={allSources(g.id) || conf.sources[g.id].includes(s.key)} onChange={() => toggleSource(g.id, s.key)} aria-label={`${s.label} · ${g.name}`} />
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <span className="st-field-hint">{t('A group sees only these sources in {app}; a new source is given to the groups that have them all.', { app: appName })}</span>
        </Card>
      )}
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setConf(view.conf)} />
    </>
  );
}

// ---------- Stockage ----------

/** Un Go des limites : 1024³ octets (comme les tailles montrées). */
const GB = 1024 ** 3;
const pct = (v: number, of: number) => (of > 0 ? Math.max(0, Math.min(100, (v / of) * 100)) : 0);

export function StoragePageOfApp({ id, appName, view, reload, doc, setDoc }: { id: string; appName: string; view: ConfView; reload: () => Promise<void>; doc: SettingsDoc | null; setDoc: (d: SettingsDoc) => void }) {
  const m = view.manifest;
  const [conf, setConf] = useState<AppConf>(view.conf);
  const [saving, setSaving] = useState(false);
  useEffect(() => setConf(view.conf), [view]);
  const e = useEdits(id, doc, setDoc);
  const confDirty = JSON.stringify(conf) !== JSON.stringify(view.conf);
  const spaceFields = (space: string) => (doc?.sections ?? []).flatMap((s) => s.cards.flatMap((c) => c.fields.filter((f) => f.space === space)));
  const spaceOf = (sid: string): Space => conf.storage[sid] ?? { place: '', limitGb: 0 };
  const setSpace = (sid: string, patch: Partial<Space>) => setConf((c) => ({ ...c, storage: { ...c.storage, [sid]: { ...spaceOf(sid), ...patch } } }));
  const dataMount = view.volumes.find((v) => v.data)?.mount ?? '/';
  const save = async () => {
    setSaving(true);
    try {
      if (confDirty) {
        const r = await api<{ restarted: boolean }>('PUT', `/api/apps/${id}/conf`, conf);
        await reload();
        if (r.restarted) toast(t('{app} restarted with its new folders', { app: appName }));
      }
      if (e.dirty) await e.save();
      else toast(t('Settings saved'));
    } catch (err) {
      toast(friendly(err), 'error');
    } finally {
      setSaving(false);
    }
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
              <Field label={t('Space limit')} hint={sp.limitGb > 0 ? t('Past it, {app} frees its space (the oldest files first).', { app: appName }) : t('All the space of the volume ({free} free).', { free: formatBytes(sv.free) })}>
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
      {m.sends && (
        <Card
          icon={<Upload size={16} />}
          title={m.sends.name}
          actions={
            <button type="button" className="st-btn small" onClick={() => navigate('/reglages/stockage')}>
              <Cog size={13} /> {t('Manage the storage servers')}
            </button>
          }
        >
          <p className="st-muted core-note">{t('The storage servers of the Core {app} may send to. {app} hands the file to the Core, which copies it.', { app: appName })}</p>
          {view.servers.length === 0 ? (
            <Empty icon={HardDrive} text={t('No storage server yet: add one in Storage servers.')} />
          ) : (
            <div className="core-rows">
              {view.servers.map((s) => (
                <div key={s.id} className="core-row-line">
                  <HardDrive size={16} />
                  <div className="st-grow">
                    <b>{s.name}</b> <Badge>{s.kind.toUpperCase()}</Badge>
                    <small className="st-mono">{s.address}</small>
                  </div>
                  <Switch
                    checked={conf.sends.includes(s.id)}
                    label={t('Allowed')}
                    onChange={(on) => setConf((c) => ({ ...c, sends: on ? [...c.sends, s.id] : c.sends.filter((x) => x !== s.id) }))}
                  />
                </div>
              ))}
            </div>
          )}
        </Card>
      )}
      <SaveBar
        dirty={confDirty || e.dirty}
        saving={saving || e.saving}
        onSave={() => void save()}
        onDiscard={() => {
          setConf(view.conf);
          e.discard();
        }}
      />
    </>
  );
}

// ---------- Destinations ----------

export function OutputsPageOfApp({ id, appName, view, reload }: { id: string; appName: string; view: ConfView; reload: () => Promise<void> }) {
  const m = view.manifest;
  const [conf, setConf] = useState<AppConf>(view.conf);
  const [saving, setSaving] = useState(false);
  useEffect(() => setConf(view.conf), [view]);
  const dirty = JSON.stringify(conf) !== JSON.stringify(view.conf);
  const save = async () => {
    setSaving(true);
    try {
      await api('PUT', `/api/apps/${id}/conf`, conf);
      await reload();
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  return (
    <>
      <PageHead title={m.outputs?.name ?? t('Destinations')} sub={t('The destinations of the Core {app} may send to: network streams, NDI and SDI outputs. They are set in the Core.', { app: appName })} />
      <Card
        icon={<Cast size={16} />}
        title={t('Destinations of the Core')}
        actions={
          <button type="button" className="st-btn small" onClick={() => navigate('/reglages/destinations')}>
            <Cog size={13} /> {t('Manage the destinations')}
          </button>
        }
      >
        {(view.outputs ?? []).length === 0 ? (
          <Empty icon={Cast} text={t('No destination yet: add one in Destinations (network streams, NDI, SDI outputs).')} />
        ) : (
          <div className="core-rows">
            {view.outputs.map((o) => (
              <div key={o.id} className="core-row-line">
                {o.kind === 'ndi' ? <Radio size={16} /> : o.kind === 'sdi' ? <Cable size={16} /> : <Cast size={16} />}
                <div className="st-grow">
                  <b>{o.name}</b>
                  <small className="st-mono">{o.kind === 'ndi' ? 'NDI' : o.kind === 'sdi' ? t('SDI output') : o.url}</small>
                </div>
                <Switch
                  checked={(conf.outputs ?? []).includes(o.id)}
                  label={t('Usable')}
                  onChange={(on) => setConf((c) => ({ ...c, outputs: on ? [...(c.outputs ?? []), o.id] : (c.outputs ?? []).filter((x) => x !== o.id) }))}
                />
              </div>
            ))}
          </div>
        )}
      </Card>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setConf(view.conf)} />
    </>
  );
}
