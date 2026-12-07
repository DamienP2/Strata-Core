// Réglages › Production › MOS : l'appareil MOS du Core, sa rédaction, et chaque plugin qui déclare
// `[mos]` — partagé (dans l'appareil du Core), dédié (son appareil, avec sa rédaction) ou désactivé.
// Ce que les plugins règlent sur ce sujet (`place` : `newsroom/connectors`, `newsroom/protocol`,
// `app/mos`, docs/APPLIS.md) suit, en cartes.
import { useEffect, useRef, useState } from 'react';
import { Copy } from 'lucide-react';
import { Card, Dot, Dropdown, FieldGrid, PageHead, SaveBar, Segmented, t, tc, toast, type DropOption, type Tone } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useJsonState, useRepeat } from '../poll';
import { OwnFieldRow, sectionIcon, type SettingField, type SettingSection, type SettingsDoc } from './AppSettings';

export interface MosSettings {
  enabled: boolean;
  mosId: string;
  ncsId: string;
  lowerPort: number;
  upperPort: number;
  queryPort: number;
  /** `local`, `cluster:<serveur>` ou `external`. */
  source: string;
  ncsHost: string;
  ncsPort: number;
}

type Mode = 'shared' | 'dedicated' | 'off';

interface DevStatus {
  state: 'off' | 'listening' | 'connected';
  connections: number;
  error: string | null;
  /** Un autre appareil donne ce MOS ID à la même rédaction : son nom. */
  taken: string | null;
  report: { host: string | null; connected: boolean; error: string | null };
}

interface MosApp {
  id: string;
  name: string;
  icon: string;
  kind: string | null;
  running: boolean;
  plugin: string | null;
  url: string | null;
  mode: Mode;
  settings: MosSettings;
  status: DevStatus;
}

interface State {
  settings: MosSettings;
  status: DevStatus;
  /** Les Newsroom des serveurs reliés. */
  sources: { id: string; name: string }[];
  apps: MosApp[];
  /** Les plugins en marche qui décrivent des réglages. */
  settingsOf?: string[];
}

type AppDraft = { mode: Mode; settings: MosSettings };

const KINDS: Record<string, string> = { cg: 'Graphics', video: 'Video', stream: 'Streaming', playout: 'Playout' };

/** Un état : un point et un mot. */
function StateOf({ tone, text, title }: { tone?: Exclude<Tone, 'accent'>; text: string; title?: string }) {
  return (
    <span className="core-mos-state" title={title}>
      <Dot tone={tone} /> {text}
    </span>
  );
}

/** L'appareil : il écoute, la rédaction s'y connecte. */
function deviceState(s: DevStatus) {
  if (s.error && s.state === 'off') return <StateOf tone="bad" text={t('Error')} title={friendly(s.error)} />;
  if (s.state === 'off') return <StateOf text={t('Off')} />;
  if (s.taken) return <StateOf tone="warn" text={t('MOS ID in use')} title={s.taken} />;
  if (s.error) return <StateOf tone="warn" text={t('Error')} title={friendly(s.error)} />;
  if (s.state === 'connected' || s.report.connected) return <StateOf tone="ok" text={t('Connected')} />;
  return <StateOf text={t('Listening')} />;
}

/** La rédaction : l'état des éléments lui parvient. */
function newsroomState(s: DevStatus) {
  if (s.state === 'off') return <StateOf text="—" />;
  if (s.report.connected) return <StateOf tone="ok" text={t('Connected')} />;
  if (s.report.error) return <StateOf tone="bad" text={t('Unreachable')} title={friendly(s.report.error)} />;
  if (!s.report.host) return <StateOf tone="warn" text={t('Not found')} />;
  return <StateOf text={t('Not connected')} />;
}

const portOf = (v: string, old: number) => {
  const n = Number(v.replace(/\D/g, ''));
  return v.trim() === '' ? 0 : Number.isFinite(n) && n <= 65535 ? n : old;
};

/** Les trois ports d'un appareil : bas, haut, requête. */
function Ports({ s, edit }: { s: MosSettings; edit: (x: Partial<MosSettings>) => void }) {
  const one = (k: 'lowerPort' | 'upperPort' | 'queryPort', label: string) => (
    <input inputMode="numeric" aria-label={label} value={s[k] || ''} onChange={(e) => edit({ [k]: portOf(e.target.value, s[k]) })} />
  );
  return (
    <span className="core-mos-ports">
      {one('lowerPort', t('Lower port'))}
      {one('upperPort', t('Upper port'))}
      {one('queryPort', t('Query port'))}
    </span>
  );
}

/** Les rédactions qu'un appareil peut suivre : celle de ce serveur, celles des serveurs reliés, une externe. */
function sourceOptions(st: State, cur: string): DropOption[] {
  const opts: DropOption[] = [{ value: 'local', label: t('Strata Newsroom · this server') }];
  for (const x of st.sources) opts.push({ value: x.id, label: `Strata Newsroom · ${x.name}` });
  // Un serveur relié qui ne répond plus reste choisi.
  if (cur.startsWith('cluster:') && !st.sources.some((x) => x.id === cur)) opts.push({ value: cur, label: `Strata Newsroom · ${cur.slice(8)}` });
  opts.push({ value: 'external', label: t('External…'), group: '' });
  return opts;
}

/** Les sections que les plugins placent ici (`place`), et leurs changements. */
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
  const placed = (place: string): { app: string; section: SettingSection }[] =>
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
  /** Les champs des sections placées, dans leurs cartes ; `named` : le nom du plugin devant le titre. */
  const cards = (list: { app: string; section: SettingSection }[], named?: (app: string) => string | undefined) =>
    list.flatMap(({ app, section }) =>
      section.cards.map((c, i) => {
        const fields = c.fields.filter((f) => !f.space);
        if (!fields.length) return null;
        const Icon = sectionIcon(c.icon ?? section.icon);
        const who = named?.(app);
        return (
          <Card key={`${app}.${section.id}.${i}`} icon={<Icon size={16} />} title={who ? `${who} · ${c.title}` : c.title}>
            <FieldGrid>
              {fields.map((f) => (
                <OwnFieldRow key={f.key} f={f} value={valueOf(app, f)} onChange={(v) => setField(app, f, v)} />
              ))}
            </FieldGrid>
          </Card>
        );
      }),
    );
  return { placed, dirty, save, discard: () => setEdits({}), cards };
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

/** Une ligne « Rédaction » : la source, et pour une externe son adresse, son port, son NCS ID. */
function SourceRow({ st, s, edit }: { st: State; s: MosSettings; edit: (x: Partial<MosSettings>) => void }) {
  return (
    <>
      <Dropdown className="core-mos-src" value={s.source} options={sourceOptions(st, s.source)} onChange={(v) => edit({ source: v })} />
      {s.source === 'external' && (
        <>
          <input className="core-mos-host" aria-label={t('Address')} placeholder={t('Address')} value={s.ncsHost} onChange={(e) => edit({ ncsHost: e.target.value })} />
          <input className="core-mos-port" inputMode="numeric" aria-label={t('Port')} value={s.ncsPort || ''} onChange={(e) => edit({ ncsPort: portOf(e.target.value, s.ncsPort) })} />
          <input className="core-mos-ncs" aria-label="NCS ID" placeholder="NCS ID" value={s.ncsId} onChange={(e) => edit({ ncsId: e.target.value })} />
        </>
      )}
    </>
  );
}

export function MosPage() {
  const [st, setSt] = useMos();
  const p = usePlaced((st?.settingsOf ?? []).join(','));
  const [core, setCore] = useState<MosSettings | null>(null);
  const [apps, setApps] = useState<Record<string, AppDraft>>({});
  const [saving, setSaving] = useState(false);

  if (!st) return <PageHead title="MOS" />;
  const cur = core ?? st.settings;
  const edit = (x: Partial<MosSettings>) => setCore({ ...cur, ...x });
  const draftOf = (a: MosApp): AppDraft => apps[a.id] ?? { mode: a.mode, settings: a.settings };
  const editApp = (a: MosApp, x: Partial<AppDraft>) => setApps((m) => ({ ...m, [a.id]: { ...draftOf(a), ...x } }));
  const trio = (s: MosSettings) => [s.lowerPort, s.upperPort, s.queryPort];
  /** Un plugin qui devient dédié : des ports libres (par dizaines depuis 10640) si les siens sont pris. */
  const setMode = (a: MosApp, mode: Mode) => {
    let settings = draftOf(a).settings;
    if (mode === 'dedicated') {
      const others = st.apps.filter((x) => x.id !== a.id).map(draftOf);
      const taken = new Set([...(others.some((x) => x.mode === 'shared') ? trio(cur) : []), ...others.filter((x) => x.mode === 'dedicated').flatMap((x) => trio(x.settings))]);
      for (let base = 10640; trio(settings).some((p) => taken.has(p)) && base < 65000; base += 10) settings = { ...settings, lowerPort: base, upperPort: base + 1, queryPort: base + 2 };
    }
    editApp(a, { mode, settings });
  };
  const coreDirty = !!core && JSON.stringify(core) !== JSON.stringify(st.settings);
  const changed = st.apps.filter((a) => apps[a.id] && JSON.stringify(apps[a.id]) !== JSON.stringify({ mode: a.mode, settings: a.settings }));
  const dirty = coreDirty || changed.length > 0 || p.dirty;
  const discard = () => (setCore(null), setApps({}), p.discard());
  const save = async () => {
    setSaving(true);
    try {
      let error: string | null = null;
      if (coreDirty || changed.length) {
        const body = { settings: cur, apps: Object.fromEntries(changed.map((a) => [a.id, apps[a.id]])) };
        const r = await api<State>('PUT', '/api/mos', body);
        error = r.status.error ?? r.apps.find((a) => a.status.error)?.status.error ?? null;
        setSt(r);
        setCore(null);
        setApps({});
      }
      await p.save();
      if (error) toast(friendly(error), 'error');
      else toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };
  const external = cur.source === 'external';
  const ports = (s: MosSettings) => `${s.lowerPort} · ${s.upperPort} · ${s.queryPort}`;
  const nameOf = (id: string) => {
    const a = st.apps.find((x) => x.id === id);
    return a ? plainName(a.name) : undefined;
  };

  return (
    <>
      <PageHead title="MOS">
        <span className="st-muted">MOS 2.8.5</span>
      </PageHead>
      <div className="core-mos">
        <div className="core-mos-two">
          <Card title={t('Strata device')} actions={deviceState(st.status)}>
            <div className="core-mos-fields">
              <label className="core-mos-f">
                <span>MOS ID</span>
                <input className="core-mono" value={cur.mosId} onChange={(e) => edit({ mosId: e.target.value })} />
              </label>
              <div className="core-mos-f">
                <span>{t('Ports')}</span>
                <Ports s={cur} edit={edit} />
              </div>
            </div>
          </Card>
          <Card title={t('Newsroom')} actions={newsroomState(st.status)}>
            <div className="core-mos-fields">
              <div className="core-mos-f">
                <span>{t('Source')}</span>
                <Dropdown value={cur.source} options={sourceOptions(st, cur.source)} onChange={(v) => edit({ source: v })} />
              </div>
              <label className={`core-mos-f ${external ? '' : 'off'}`}>
                <span>NCS ID</span>
                <input className="core-mono" disabled={!external} value={external ? cur.ncsId : ''} placeholder={t('Automatic')} onChange={(e) => edit({ ncsId: e.target.value })} />
              </label>
              <div className={`core-mos-f ${external ? '' : 'off'}`}>
                <span>{t('Address')}</span>
                <span className="core-mos-ports">
                  <input className="core-mos-host" disabled={!external} aria-label={t('Address')} placeholder="iNews, ENPS…" value={external ? cur.ncsHost : ''} onChange={(e) => edit({ ncsHost: e.target.value })} />
                  <input disabled={!external} inputMode="numeric" aria-label={t('Port')} value={cur.ncsPort || ''} onChange={(e) => edit({ ncsPort: portOf(e.target.value, cur.ncsPort) })} />
                </span>
              </div>
            </div>
          </Card>
        </div>

        {st.apps.length > 0 && (
          <div className="core-mosl">
            <div className="core-mosl-hdr">
              <span />
              <span>{t('Plugin')}</span>
              <span>MOS</span>
              <span>MOS ID</span>
              <span>{t('Ports')}</span>
              <span>{t('State')}</span>
              <span />
            </div>
            {st.apps.map((a) => {
              const Icon = appIcon(a.icon);
              const d = draftOf(a);
              const s = d.settings;
              const editDev = (x: Partial<MosSettings>) => editApp(a, { settings: { ...s, ...x } });
              const url = a.url && d.mode === 'dedicated' ? a.url.replace(/mosID=[^&]*/, `mosID=${encodeURIComponent(s.mosId)}`) : a.url;
              return (
                <div key={a.id} className={`core-mosl-row ${d.mode === 'off' ? 'off' : ''}`}>
                  <span className={`core-app-icon ${a.running ? '' : 'off'}`}>
                    <Icon size={18} />
                  </span>
                  <span className="core-mosl-name">
                    <strong>{plainName(a.name)}</strong>
                    {a.kind && <span>{tc('kind', KINDS[a.kind] ?? a.kind)}</span>}
                  </span>
                  <Segmented<Mode>
                    value={d.mode}
                    onChange={(mode) => setMode(a, mode)}
                    options={[
                      { value: 'shared', label: t('Shared') },
                      { value: 'dedicated', label: t('Dedicated') },
                      { value: 'off', label: t('Off') },
                    ]}
                  />
                  {d.mode === 'dedicated' ? (
                    <input className="core-mono" aria-label="MOS ID" value={s.mosId} onChange={(e) => editDev({ mosId: e.target.value })} />
                  ) : (
                    <span className="core-mos-mut">{d.mode === 'shared' ? cur.mosId : '—'}</span>
                  )}
                  {d.mode === 'dedicated' ? <Ports s={s} edit={editDev} /> : <span className="core-mos-mut">{d.mode === 'shared' ? ports(cur) : '—'}</span>}
                  {d.mode === 'off' ? <StateOf text="—" /> : !a.running ? <StateOf text={tc('plugin', 'Stopped')} /> : deviceState(d.mode === 'shared' ? st.status : a.status)}
                  {url && d.mode !== 'off' ? (
                    <button type="button" className="st-btn small ghost" data-tip={t('Copy the address of the HTML5 plugin')} aria-label={t('Copy the address of the HTML5 plugin')} onClick={() => void navigator.clipboard?.writeText(url).then(() => toast(t('Copied')))}>
                      <Copy size={14} />
                    </button>
                  ) : (
                    <span />
                  )}
                  {d.mode === 'dedicated' && (
                    <div className="core-mosl-sub">
                      {t('Newsroom')}
                      <SourceRow st={st} s={s} edit={editDev} />
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {p.cards([...p.placed('newsroom/connectors'), ...p.placed('newsroom/protocol')])}
        {p.cards(p.placed('app/mos'), nameOf)}
      </div>

      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={discard} />
    </>
  );
}
