// Réglages › Production › MOS : l'appareil MOS du Core, sa rédaction, et chaque plugin qui déclare
// `[mos]` — partagé (dans l'appareil du Core), dédié (son appareil, avec sa rédaction) ou désactivé.
// Ce que les plugins règlent sur ce sujet (`place` : `newsroom/connectors`, `newsroom/protocol`,
// `app/mos`, docs/APPLIS.md) suit, en cartes.
import { useEffect, useMemo, useRef, useState } from 'react';
import { Copy, Newspaper, Package, Radio } from 'lucide-react';
import { ChangeTag, Dropdown, Field, FieldGrid, Segmented, t, tc, toast, type DropOption, type Tone, Status } from '@strata/ui';
import { api } from '../api';
import { copyText } from '../copy';
import { pruneEdits, recordEdits, applyEdits } from '../edits';
import { editsOf, markOf, setEdits, usePending, usePendingStore } from '../changes/store';
import { appValues } from '../changes/kinds';
import { useRevs } from '../resource';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useJsonState, useRepeat } from '../poll';
import { OwnFieldRow, sectionIcon, type SettingField, type SettingSection, type SettingsDoc } from './AppSettings';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';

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
  /** La dernière adresse refusée : pas la rédaction choisie. */
  refused?: string | null;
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

/** Un état : un point et un mot. */
function StateOf({ tone, text, title }: { tone?: Exclude<Tone, 'accent'>; text: string; title?: string }) {
  return (
    <Status tone={tone} title={title}>
      {text}
    </Status>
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
  if (s.refused && !s.connections) return <StateOf tone="warn" text={t('{ip} refused', { ip: s.refused })} />;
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
function usePlaced(ids: string, nameOf: (id: string) => string | undefined) {
  const [docs, setDocs] = useState<Record<string, SettingsDoc>>({});
  const pending = usePendingStore((s) => s.list);
  const appsRev = useRevs('apps');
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
  }, [ids, appsRev]);
  const placed = (place: string): { app: string; section: SettingSection }[] =>
    Object.entries(docs).flatMap(([app, d]) => d.sections.filter((s) => s.place === place).map((section) => ({ app, section })));
  // Leurs changements attendent l'enregistrement (en haut), comme ceux du Core.
  const values = useMemo(() => Object.fromEntries(Object.entries(docs).map(([app, d]) => [app, appValues(d)])), [docs]);
  useEffect(() => {
    for (const [app, v] of Object.entries(values)) {
      const es = editsOf('app.values', app);
      const kept = es.length ? pruneEdits(v, es) : es;
      if (kept.length !== es.length) setEdits('app.values', app, kept);
    }
  }, [values]);
  const editsFor = (app: string) => pending.find((c) => c.kind === 'app.values' && c.key === app)?.edits ?? [];
  const valueOf = (app: string, f: SettingField) => editsFor(app).find((e) => e.path[0] === f.key)?.value ?? f.value;
  const setField = (app: string, f: SettingField, v: unknown) => {
    const server = values[app];
    if (!server) return;
    const es = editsOf('app.values', app);
    const cur = applyEdits(server, es);
    setEdits('app.values', app, recordEdits(server, es, cur, { ...cur, [f.key]: v }), { item: nameOf(app) ?? app });
  };
  /** Les champs des sections placées, en cartes du bento (large pour une liste) ; `named` : le nom du
   * plugin devant le titre. */
  const cards = (list: { app: string; section: SettingSection }[], named?: (app: string) => string | undefined) =>
    list.flatMap(({ app, section }) =>
      section.cards.flatMap((c, i) => {
        const fields = c.fields.filter((f) => !f.space);
        if (!fields.length) return [];
        const Icon = sectionIcon(c.icon ?? section.icon);
        const who = named?.(app);
        const wide = fields.some((f) => f.type === 'list' || f.type === 'sets');
        return [
          <Tile key={`${app}.${section.id}.${i}`} icon={<Icon size={15} />} title={who ? `${who} · ${c.title}` : c.title} span={wide ? 3 : 1}>
            <FieldGrid>
              {fields.map((f) => (
                <OwnFieldRow key={f.key} f={f.type === 'sets' ? { ...f, fixed: true } : f} value={valueOf(app, f)} onChange={(v) => setField(app, f, v)} changed={markOf('app.values', app, values[app], editsFor(app), f.key).changed} />
              ))}
            </FieldGrid>
          </Tile>,
        ];
      }),
    );
  return { placed, cards };
}

/** L'état MOS du Core, relu toutes les 3 s. */
function useMos() {
  const [st, setSt] = useJsonState<State | null>(null);
  const first = useRef(true);
  // Relu aussitôt quand MOS change ailleurs (et toutes les 3 s : l'état des connexions).
  const rev = useRevs('mos');
  useRepeat(`mos-${rev}`, 3000, async (alive) => {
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

type MosDoc = { settings: MosSettings; apps: Record<string, AppDraft> };

export function MosPage() {
  const [st] = useMos();
  const nameOf = (id: string) => {
    const a = st?.apps.find((x) => x.id === id);
    return a ? plainName(a.name) : undefined;
  };
  const p = usePlaced((st?.settingsOf ?? []).join(','), nameOf);
  // L'appareil du Core et ceux des plugins : leurs changements attendent l'enregistrement (en haut).
  const server = useMemo<MosDoc | null>(() => (st ? { settings: st.settings, apps: Object.fromEntries(st.apps.map((a) => [a.id, { mode: a.mode, settings: a.settings }])) } : null), [st]);
  const d = usePending<MosDoc>('mos', '', server);

  if (!st || !server) return <PageHero title="MOS" />;
  const view = d.view ?? server;
  const cur = view.settings;
  const mark = (...k: string[]) => d.mark(k).changed;
  const edit = (x: Partial<MosSettings>) => d.edit((m) => Object.assign(m.settings, x));
  const draftOf = (a: MosApp): AppDraft => view.apps[a.id] ?? { mode: a.mode, settings: a.settings };
  const editApp = (a: MosApp, x: Partial<AppDraft>) => d.edit((m) => (m.apps[a.id] = { ...draftOf(a), ...x }));
  const trio = (s: MosSettings) => [s.lowerPort, s.upperPort, s.queryPort];
  const TRIO = ['lowerPort', 'upperPort', 'queryPort'];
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
  const external = cur.source === 'external';
  const ports = (s: MosSettings) => `${s.lowerPort} · ${s.upperPort} · ${s.queryPort}`;

  return (
    <>
      <PageHero
        title="MOS"
      />
      <Bento className="core-mos">
        <Tile icon={<Radio size={15} />} title={t('Strata device')} right={deviceState(st.status)} span={2}>
          <Field label="MOS ID" changed={mark('settings', 'mosId')}>
            <input className="core-mono" value={cur.mosId} onChange={(e) => edit({ mosId: e.target.value })} />
          </Field>
          <Field label={t('Ports')} changed={TRIO.some((k) => d.changed('settings', k)) ? { old: ports(server.settings), revert: () => TRIO.forEach((k) => d.mark(['settings', k]).changed?.revert()) } : undefined}>
            <Ports s={cur} edit={edit} />
          </Field>
        </Tile>
        <Tile icon={<Newspaper size={15} />} title={t('Newsroom')} right={newsroomState(st.status)} span={2}>
          <div className="core-mos-nr">
            <Field label={t('Source')} changed={mark('settings', 'source')}>
              <Dropdown value={cur.source} options={sourceOptions(st, cur.source)} onChange={(v) => edit({ source: v })} />
            </Field>
            <Field label="NCS ID" changed={mark('settings', 'ncsId')}>
              <input className="core-mono" disabled={!external} value={external ? cur.ncsId : ''} placeholder={t('Automatic')} onChange={(e) => edit({ ncsId: e.target.value })} />
            </Field>
            <Field label={t('Address')} changed={mark('settings', 'ncsHost')}>
              <input className="core-mono" disabled={!external} placeholder="iNews, ENPS…" value={external ? cur.ncsHost : ''} onChange={(e) => edit({ ncsHost: e.target.value })} />
            </Field>
            <Field label={t('Port')} changed={mark('settings', 'ncsPort')}>
              <input className="core-mono" disabled={!external} inputMode="numeric" value={cur.ncsPort || ''} onChange={(e) => edit({ ncsPort: portOf(e.target.value, cur.ncsPort) })} />
            </Field>
          </div>
        </Tile>

        {st.apps.length > 0 && (
          <Tile icon={<Package size={15} />} title={t('Plugins')} right={<span className="st-badge">{st.apps.length}</span>} span={4}>
            <div className="core-mosl">
              <div className="core-mosl-hdr">
                <span>{t('Plugin')}</span>
                <span>MOS</span>
                <span>MOS ID</span>
                <span>{t('Ports')}</span>
                <span>{t('State')}</span>
                <span />
              </div>
              {st.apps.map((a) => {
                const Icon = appIcon(a.icon);
                const dd = draftOf(a);
                const s = dd.settings;
                const editDev = (x: Partial<MosSettings>) => editApp(a, { settings: { ...s, ...x } });
                const url = a.url && dd.mode === 'dedicated' ? a.url.replace(/mosID=[^&]*/, `mosID=${encodeURIComponent(s.mosId)}`) : a.url;
                return (
                  <div key={a.id} className={`core-mosl-row ${dd.mode === 'off' ? 'off' : ''}${d.changed('apps', a.id) ? ' core-dirty' : ''}`}>
                    <span className="core-mosl-name">
                      <span className={`core-room-logo ${a.running ? '' : 'off'}`}>
                        <Icon size={20} />
                      </span>
                      {plainName(a.name)}
                      {d.changed('apps', a.id) && <ChangeTag kind="changed" />}
                    </span>
                    <Segmented<Mode>
                      value={dd.mode}
                      onChange={(mode) => setMode(a, mode)}
                      options={[
                        { value: 'shared', label: t('Shared') },
                        { value: 'dedicated', label: t('Dedicated') },
                        { value: 'off', label: t('Off') },
                      ]}
                    />
                    {dd.mode === 'dedicated' ? (
                      <input className="core-mono" aria-label="MOS ID" value={s.mosId} onChange={(e) => editDev({ mosId: e.target.value })} />
                    ) : (
                      <span className="core-mos-mut">{dd.mode === 'shared' ? cur.mosId : '—'}</span>
                    )}
                    {dd.mode === 'dedicated' ? <Ports s={s} edit={editDev} /> : <span className="core-mos-mut">{dd.mode === 'shared' ? ports(cur) : '—'}</span>}
                    {dd.mode === 'off' ? <StateOf text="—" /> : !a.running ? <StateOf text={tc('plugin', 'Stopped')} /> : deviceState(dd.mode === 'shared' ? st.status : a.status)}
                    {url && dd.mode !== 'off' ? (
                      <button type="button" className="st-icon-btn ghost core-ov-get" data-tip={t('Copy the address of the HTML5 plugin')} aria-label={t('Copy the address of the HTML5 plugin')} onClick={() => void copyText(url)}>
                        <Copy size={14} />
                      </button>
                    ) : (
                      <span />
                    )}
                    {dd.mode === 'dedicated' && (
                      <div className="core-mosl-sub">
                        <span className="st-field-label">{t('Newsroom')}</span>
                        <div>
                          <SourceRow st={st} s={s} edit={editDev} />
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </Tile>
        )}

        {p.cards(p.placed('newsroom/rooms').filter((x) => x.app === 'newsroom'))}
        {p.cards([...p.placed('newsroom/connectors'), ...p.placed('newsroom/protocol')])}
        {p.cards(p.placed('app/mos'), nameOf)}
      </Bento>
    </>
  );
}
