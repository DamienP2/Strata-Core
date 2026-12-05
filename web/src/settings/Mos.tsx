// Réglages › Production : MOS et Régies. MOS : le service MOS du Core (un appareil partagé) et les
// plugins qui y sont (Connecteurs), l'appareil et la rédaction externe (Externes). Chaque plugin a
// aussi son appareil propre, pour une autre rédaction (Réglages › <plugin> › MOS). Ce qu'un plugin
// règle sur ce sujet se montre ici : ses sections de réglages qui portent `place` (docs/APPLIS.md).
import { Fragment, useEffect, useRef, useState } from 'react';
import { Cast, Copy, Newspaper, Puzzle } from 'lucide-react';
import { Badge, Card, Empty, Field, FieldGrid, NumberField, PageHead, SaveBar, Switch, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useJsonState, useRepeat } from '../poll';
import { remember } from '../remember';
import { navigate } from '../router';
import { OwnFieldRow, sectionIcon, useEdits, type SettingField, type SettingSection, type SettingsDoc } from './AppSettings';

export interface MosSettings {
  enabled: boolean;
  mosId: string;
  ncsId: string;
  lowerPort: number;
  upperPort: number;
  ncsHost: string;
  ncsPort: number;
}

type DevState = 'off' | 'listening' | 'connected';

interface DevStatus {
  state: DevState;
  connections: number;
  lastMessage: string | null;
  error: string | null;
  report: { host: string | null; connected: boolean; error: string | null; lastStatus: string | null };
}

interface Connector {
  id: string;
  name: string;
  icon: string;
  kind: string | null;
  running: boolean;
  objects: number | null;
  channels: { id: string; name: string }[];
  plugin: string | null;
  url: string | null;
  inCore: boolean;
  device: DevState;
}

interface State {
  settings: MosSettings;
  status: DevStatus;
  apps: Connector[];
  /** Les plugins en marche qui décrivent des réglages. */
  settingsOf?: string[];
}

type Tab = 'connecteurs' | 'externes';

const KINDS: Record<string, string> = { cg: 'Graphics', video: 'Video', stream: 'Streaming' };

/** Une section d'un plugin montrée ici, et le plugin qui la règle. */
interface Placed {
  app: string;
  section: SettingSection;
}

/** L'état d'un appareil MOS. */
function DevPill({ s }: { s: Pick<DevStatus, 'state' | 'error'> & { connections?: number } }) {
  if (s.error && s.state === 'off')
    return (
      <Badge tone="bad" title={friendly(s.error)}>
        {t('Error')}
      </Badge>
    );
  if (s.state === 'connected')
    return (
      <Badge tone="ok">
        {t('Connected')}
        {s.connections ? ` · ${s.connections}` : ''}
      </Badge>
    );
  if (s.state === 'listening')
    return (
      <Badge tone={s.error ? 'warn' : 'accent'} title={s.error ? friendly(s.error) : undefined}>
        {t('Listening')}
      </Badge>
    );
  return <Badge>{t('Off')}</Badge>;
}

const port = (v: number) => Math.min(65535, Math.max(1, Math.round(v)));

/** Les sections que les plugins placent ailleurs (`place`), et leurs changements. */
function usePlaced(ids: string) {
  const [docs, setDocs] = useState<Record<string, SettingsDoc>>({});
  const [edits, setEdits] = useState<Record<string, Record<string, unknown>>>({});
  useEffect(() => {
    let gone = false;
    void Promise.all(
      ids
        .split(',')
        .filter(Boolean)
        .map(async (id) => [id, await api<SettingsDoc>('GET', `/api/apps/${id}/settings`).catch(() => null)] as const),
    ).then((all) => {
      if (!gone) setDocs(Object.fromEntries(all.filter((x): x is readonly [string, SettingsDoc] => !!x[1])));
    });
    return () => {
      gone = true;
    };
  }, [ids]);
  const placed = (place: string): Placed[] =>
    Object.entries(docs).flatMap(([app, d]) => d.sections.filter((s) => s.place === place).map((section) => ({ app, section })));
  const valueOf = (app: string, f: SettingField) => (edits[app] && f.key in edits[app] ? edits[app][f.key] : f.value);
  const setField = (app: string, f: SettingField, v: unknown) => setEdits((e) => ({ ...e, [app]: { ...e[app], [f.key]: v } }));
  const dirty = Object.values(edits).some((e) => Object.keys(e).length > 0);
  const save = async () => {
    for (const [app, values] of Object.entries(edits)) {
      if (!Object.keys(values).length) continue;
      const d = await api<SettingsDoc>('PUT', `/api/apps/${app}/settings`, { values });
      setDocs((all) => ({ ...all, [app]: d }));
      setEdits((e) => ({ ...e, [app]: {} }));
    }
  };
  /** Les champs d'une section placée, dans ses cartes. */
  const cards = (list: Placed[]) =>
    list.flatMap(({ app, section }) =>
      section.cards.map((c, i) => {
        const fields = c.fields.filter((f) => !f.space);
        if (!fields.length) return null;
        const Icon = sectionIcon(c.icon ?? section.icon);
        return (
          <Card key={`${app}.${section.id}.${i}`} icon={<Icon size={16} />} title={c.title}>
            <FieldGrid>
              {fields.map((f) => (
                <OwnFieldRow key={f.key} f={f} value={valueOf(app, f)} onChange={(v) => setField(app, f, v)} />
              ))}
            </FieldGrid>
          </Card>
        );
      }),
    );
  return { placed, valueOf, setField, dirty, save, discard: () => setEdits({}), cards };
}

/** L'état MOS du Core, relu toutes les 3 s. */
function useMos() {
  const [st, setSt] = useJsonState<State | null>(null);
  const first = useRef(true);
  useRepeat('mos', 3000, async (alive) => {
    const isFirst = first.current;
    try {
      const r = await api<State>('GET', '/api/mos');
      first.current = false;
      if (alive()) setSt(r);
    } catch (e) {
      first.current = false;
      if (isFirst && alive()) toast(friendly(e), 'error');
    }
  });
  return [st, setSt] as const;
}

export function MosPage({ tab }: { tab: Tab }) {
  const [st, setSt] = useMos();
  const p = usePlaced((st?.settingsOf ?? []).join(','));
  const [draft, setDraft] = useState<MosSettings | null>(null);
  const [inCore, setInCore] = useState<Record<string, boolean>>({});
  const [saving, setSaving] = useState(false);
  useEffect(() => remember('mos', tab), [tab]);

  if (!st) return <PageHead title="MOS" />;
  const tabs: { id: Tab; label: string }[] = [
    { id: 'connecteurs', label: t('Connectors') },
    { id: 'externes', label: t('External') },
  ];
  const shown: Tab = tabs.some((x) => x.id === tab) ? tab : 'connecteurs';

  const cur = draft ?? st.settings;
  const edit = (x: Partial<MosSettings>) => setDraft({ ...cur, ...x });
  const coreDirty = !!draft && JSON.stringify(draft) !== JSON.stringify(st.settings);
  const inCoreOf = (a: Connector) => inCore[a.id] ?? a.inCore;
  const appsDirty = st.apps.filter((a) => inCore[a.id] !== undefined && inCore[a.id] !== a.inCore);
  const dirty = coreDirty || appsDirty.length > 0 || p.dirty;
  const discard = () => (setDraft(null), setInCore({}), p.discard());
  const save = async () => {
    setSaving(true);
    try {
      let error: string | null = null;
      if (coreDirty) {
        const r = await api<State>('PUT', '/api/mos', draft);
        error = r.status.error;
        setSt(r);
        setDraft(null);
      }
      for (const a of appsDirty) await api('PUT', `/api/mos/apps/${a.id}`, { inCore: inCore[a.id] });
      if (appsDirty.length) {
        setSt(await api<State>('GET', '/api/mos'));
        setInCore({});
      }
      await p.save();
      if (error) toast(friendly(error), 'error');
      else toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };

  const here = p.placed('newsroom/connectors');
  // Ce qu'un connecteur règle lui-même se montre sur sa ligne ; le reste, dans des cartes.
  const onRow = (id: string) => here.filter((x) => x.app === id).flatMap((x) => x.section.cards.flatMap((c) => c.fields.filter((f) => !f.space)));
  const apart = here.filter((x) => !st.apps.some((a) => a.id === x.app));

  return (
    <>
      <PageHead title="MOS">
        <DevPill s={st.status} />
      </PageHead>
      <div className="core-ptabs" role="tablist">
        {tabs.map((x) => (
          <button key={x.id} type="button" role="tab" aria-selected={shown === x.id} className={shown === x.id ? 'on' : ''} onClick={() => navigate(`/reglages/mos/${x.id}`)}>
            {x.label}
          </button>
        ))}
      </div>

      {shown === 'connecteurs' && (
        <>
          <Card icon={<Puzzle size={16} />} title={t('Connectors')}>
            <table className="core-table core-conn">
              <thead>
                <tr>
                  <th>{t('Name')}</th>
                  <th>{t('Type')}</th>
                  <th>{t('State')}</th>
                  <th className="num">{t('Objects')}</th>
                  <th>{t('Channels')}</th>
                  <th />
                  <th className="num">MOS</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>
                    <span className="core-conn-name">
                      <Cast size={15} /> Strata Core
                    </span>
                  </td>
                  <td className="st-muted">—</td>
                  <td>
                    <DevPill s={st.status} />
                  </td>
                  <td className="num">—</td>
                  <td className="st-muted">—</td>
                  <td />
                  <td className="num">
                    <Switch checked={cur.enabled} onChange={(v) => edit({ enabled: v })} label="" />
                  </td>
                </tr>
                {st.apps.map((a) => {
                  const Icon = appIcon(a.icon);
                  const fields = onRow(a.id);
                  return (
                    <Fragment key={a.id}>
                      <tr className={fields.length ? 'has-own' : undefined}>
                        <td>
                          <button type="button" className="core-conn-name core-linkish" onClick={() => navigate(`/reglages/applis/${a.id}/mos`)}>
                            <Icon size={15} /> {plainName(a.name)}
                          </button>
                        </td>
                        <td className="st-muted">{a.kind ? t(KINDS[a.kind] ?? a.kind) : '—'}</td>
                        <td>
                          {a.running ? <Badge tone="ok">{t('Running')}</Badge> : <Badge>{t('Stopped')}</Badge>}
                          {a.device !== 'off' && (
                            <>
                              {' '}
                              <Badge tone="accent">{a.device === 'connected' ? t('Own device · connected') : t('Own device')}</Badge>
                            </>
                          )}
                        </td>
                        <td className="num">{a.objects ?? '—'}</td>
                        <td className="st-muted" title={a.channels.map((c) => c.name || c.id).join(', ')}>
                          {a.channels.length === 0 ? '—' : a.channels.length > 3 ? a.channels.length : a.channels.map((c) => c.name || c.id).join(', ')}
                        </td>
                        <td className="num">
                          {a.url && (
                            <button type="button" className="st-btn small ghost" data-tip={a.url} aria-label={t('Copy')} onClick={() => void navigator.clipboard?.writeText(a.url!).then(() => toast(t('Copied')))}>
                              <Copy size={13} />
                            </button>
                          )}
                        </td>
                        <td className="num">
                          <Switch checked={inCoreOf(a)} onChange={(v) => setInCore((m) => ({ ...m, [a.id]: v }))} label="" />
                        </td>
                      </tr>
                      {fields.length > 0 && (
                        <tr className="core-conn-own">
                          <td colSpan={7}>
                            {fields.map((f) => (
                              <OwnFieldRow key={f.key} f={f} value={p.valueOf(a.id, f)} onChange={(v) => p.setField(a.id, f, v)} />
                            ))}
                          </td>
                        </tr>
                      )}
                    </Fragment>
                  );
                })}
              </tbody>
            </table>
          </Card>
          {p.cards(apart)}
        </>
      )}

      {shown === 'externes' && (
        <>
          <Card icon={<Cast size={16} />} title={t('MOS device')}>
            <DeviceFields cur={cur} edit={edit} />
          </Card>
          {p.cards(p.placed('newsroom/protocol'))}
          <Card icon={<Newspaper size={16} />} title={t('External newsroom system')}>
            <NcsFields cur={cur} edit={edit} />
          </Card>
        </>
      )}

      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={discard} leave={{ keeps: (to) => to.startsWith('/reglages/mos'), onDiscard: discard }} />
    </>
  );
}

/** MOS ID et ports d'un appareil. */
function DeviceFields({ cur, edit }: { cur: MosSettings; edit: (x: Partial<MosSettings>) => void }) {
  return (
    <FieldGrid>
      <Field label="MOS ID">
        <input value={cur.mosId} onChange={(e) => edit({ mosId: e.target.value })} />
      </Field>
      <Field label={t('Lower port')} group>
        <div className="core-limit">
          <NumberField value={cur.lowerPort} min={1} max={65535} onChange={(v) => edit({ lowerPort: port(v) })} />
        </div>
      </Field>
      <Field label={t('Upper port')} group>
        <div className="core-limit">
          <NumberField value={cur.upperPort} min={1} max={65535} onChange={(v) => edit({ upperPort: port(v) })} />
        </div>
      </Field>
    </FieldGrid>
  );
}

/** La rédaction externe : NCS ID, adresse, port. */
function NcsFields({ cur, edit }: { cur: MosSettings; edit: (x: Partial<MosSettings>) => void }) {
  return (
    <FieldGrid>
      <Field label="NCS ID">
        <input value={cur.ncsId} placeholder={t('Automatic')} onChange={(e) => edit({ ncsId: e.target.value })} />
      </Field>
      <Field label={t('Address')}>
        <input value={cur.ncsHost} placeholder="10.0.0.20" onChange={(e) => edit({ ncsHost: e.target.value })} />
      </Field>
      <Field label={t('Port')} group>
        <div className="core-limit">
          <NumberField value={cur.ncsPort} min={1} max={65535} onChange={(v) => edit({ ncsPort: port(v) })} />
        </div>
      </Field>
    </FieldGrid>
  );
}

/** Production › Régies : ce que les plugins règlent par régie (`newsroom/rooms`). */
export function RoomsPage() {
  const [st] = useMos();
  const p = usePlaced((st?.settingsOf ?? []).join(','));
  const [saving, setSaving] = useState(false);
  const rooms = p.cards(p.placed('newsroom/rooms')).filter(Boolean);
  const save = async () => {
    setSaving(true);
    try {
      await p.save();
      toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  return (
    <>
      <PageHead title={t('Control rooms')} />
      {st && (rooms.length ? rooms : <Empty text={t('None')} />)}
      <SaveBar dirty={p.dirty} saving={saving} onSave={() => void save()} onDiscard={p.discard} />
    </>
  );
}

interface AppMos {
  inCore: boolean;
  settings: MosSettings;
  status: DevStatus;
  runningOrders: number;
  url: string | null;
}

/** Réglages › <plugin> › MOS : dans le MOS du Core ou non, et son appareil propre pour une autre
 *  rédaction. Ses sections `place: "app/mos"` suivent. */
export function AppMosPage({ id, doc, setDoc }: { id: string; doc: SettingsDoc | null; setDoc: (d: SettingsDoc) => void }) {
  const [st, setSt] = useJsonState<AppMos | null>(null);
  const [draft, setDraft] = useState<MosSettings | null>(null);
  const [inCore, setInCore] = useState<boolean | null>(null);
  const [saving, setSaving] = useState(false);
  const e = useEdits(id, doc, setDoc);
  useRepeat(`mos.${id}`, 3000, async (alive) => {
    try {
      const r = await api<AppMos>('GET', `/api/mos/apps/${id}`);
      if (alive()) setSt(r);
    } catch {
      /* rien : l'onglet reste vide */
    }
  });
  if (!st) return null;
  const cur = draft ?? st.settings;
  const edit = (x: Partial<MosSettings>) => setDraft({ ...cur, ...x });
  const devDirty = !!draft && JSON.stringify(draft) !== JSON.stringify(st.settings);
  const coreDirty = inCore !== null && inCore !== st.inCore;
  const dirty = devDirty || coreDirty || e.dirty;
  const discard = () => (setDraft(null), setInCore(null), e.discard());
  const save = async () => {
    setSaving(true);
    try {
      if (devDirty || coreDirty) {
        const r = await api<AppMos>('PUT', `/api/mos/apps/${id}`, { ...(coreDirty ? { inCore } : {}), ...(devDirty ? { settings: draft } : {}) });
        setSt(r);
        setDraft(null);
        setInCore(null);
        if (r.status.error) toast(friendly(r.status.error), 'error');
      }
      if (e.dirty) await e.save();
      else toast(t('Settings saved'));
    } catch (err) {
      toast(friendly(err), 'error');
    }
    setSaving(false);
  };
  const own = (doc?.sections ?? []).filter((s) => s.place === 'app/mos');
  const url = st.url ? st.url.replace(/mosID=[^&]*/, `mosID=${encodeURIComponent(cur.mosId)}`) : null;
  return (
    <>
      <Card icon={<Puzzle size={16} />} title="Strata Core">
        <FieldGrid>
          <Field label="" className="core-wide">
            <Switch checked={inCore ?? st.inCore} onChange={setInCore} label={t('In the MOS of Strata Core')} />
          </Field>
        </FieldGrid>
      </Card>
      <Card icon={<Cast size={16} />} title={t('Own MOS device')} actions={<DevPill s={st.status} />}>
        <FieldGrid>
          <Field label="" className="core-wide">
            <Switch checked={cur.enabled} onChange={(v) => edit({ enabled: v })} label={t('Enabled')} />
          </Field>
        </FieldGrid>
        <DeviceFields cur={cur} edit={edit} />
        {url && (
          <FieldGrid>
            <Field label={t('Plugin')} className="core-wide">
              <div className="core-copyline">
                <input readOnly value={url} />
                <button type="button" className="st-btn small ghost" aria-label={t('Copy')} onClick={() => void navigator.clipboard?.writeText(url).then(() => toast(t('Copied')))}>
                  <Copy size={13} />
                </button>
              </div>
            </Field>
          </FieldGrid>
        )}
      </Card>
      <Card icon={<Newspaper size={16} />} title={t('External newsroom system')}>
        <NcsFields cur={cur} edit={edit} />
      </Card>
      {own.flatMap((section) =>
        section.cards.map((c, i) => {
          const fields = c.fields.filter((f) => !f.space);
          if (!fields.length) return null;
          const Icon = sectionIcon(c.icon ?? section.icon);
          return (
            <Card key={`${section.id}.${i}`} icon={<Icon size={16} />} title={c.title}>
              <FieldGrid>
                {fields.map((f) => (
                  <OwnFieldRow key={f.key} f={f} value={e.valueOf(f)} onChange={(v) => e.set(f, v)} />
                ))}
              </FieldGrid>
            </Card>
          );
        }),
      )}
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={discard} />
    </>
  );
}
