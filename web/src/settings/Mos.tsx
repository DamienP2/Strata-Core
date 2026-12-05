// Réglages › Rédaction : tout ce qui relie le serveur à une rédaction (NRCS), en un seul
// endroit. Les connecteurs (les plugins qui ont des objets ou des canaux, et les appareils d'ailleurs),
// les régies, les conducteurs reçus et le protocole (MOS). Ce qu'un plugin règle sur ce sujet se
// montre ici : ses sections de réglages qui portent `place` (docs/APPLIS.md).
import { Fragment, useEffect, useRef, useState } from 'react';
import { Cast, Copy, ListOrdered, Newspaper, Puzzle } from 'lucide-react';
import { Badge, Card, Empty, Field, FieldGrid, NumberField, PageHead, SaveBar, Switch, t, timeAgo, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useJsonState, useRepeat } from '../poll';
import { remember } from '../remember';
import { navigate } from '../router';
import { OwnFieldRow, sectionIcon, type SettingField, type SettingSection, type SettingsDoc } from './AppSettings';

interface Settings {
  enabled: boolean;
  mosId: string;
  ncsId: string;
  lowerPort: number;
  upperPort: number;
  ncsHost: string;
  ncsPort: number;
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
}

interface State {
  settings: Settings;
  status: {
    state: 'off' | 'listening' | 'connected';
    connections: number;
    lastMessage: string | null;
    error: string | null;
    report: { host: string | null; connected: boolean; error: string | null; lastStatus: string | null };
  };
  runningOrders: { id: string; slug: string; room?: string; stories: number; items: number; updated: number }[];
  apps: Connector[];
  /** Les plugins en marche qui décrivent des réglages. */
  settingsOf?: string[];
}

type Tab = 'connecteurs' | 'regies' | 'conducteurs' | 'protocole';

const KINDS: Record<string, string> = { cg: 'Graphics', video: 'Video', stream: 'Streaming' };

/** Une section d'un plugin montrée ici, et le plugin qui la règle. */
interface Placed {
  app: string;
  section: SettingSection;
}

export function MosPage({ tab }: { tab: Tab }) {
  const [st, setSt] = useJsonState<State | null>(null);
  const [docs, setDocs] = useState<Record<string, SettingsDoc>>({});
  const [edits, setEdits] = useState<Record<string, Record<string, unknown>>>({});
  const [draft, setDraft] = useState<Settings | null>(null);
  const [saving, setSaving] = useState(false);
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
  // Les réglages décrits par les plugins, relus à chaque onglet (leurs choix suivent les connecteurs).
  const ids = (st?.settingsOf ?? []).join(',');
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
  }, [ids, tab]);
  useEffect(() => remember('mos', tab), [tab]);

  if (!st) return <PageHead title={t('Newsroom system')} />;
  const placed = (place: string): Placed[] =>
    Object.entries(docs).flatMap(([app, d]) => d.sections.filter((s) => s.place === place).map((section) => ({ app, section })));
  const rooms = placed('newsroom/rooms');
  const tabs: { id: Tab; label: string }[] = [
    { id: 'connecteurs', label: t('Connectors') },
    ...(rooms.length ? [{ id: 'regies' as Tab, label: t('Control rooms') }] : []),
    { id: 'conducteurs', label: t('Running orders') },
    { id: 'protocole', label: t('Protocol') },
  ];
  const shown: Tab = tabs.some((x) => x.id === tab) ? tab : 'connecteurs';

  const valueOf = (app: string, f: SettingField) => (edits[app] && f.key in edits[app] ? edits[app][f.key] : f.value);
  const setField = (app: string, f: SettingField, v: unknown) => setEdits((e) => ({ ...e, [app]: { ...e[app], [f.key]: v } }));
  const cur = draft ?? st.settings;
  const edit = (p: Partial<Settings>) => setDraft({ ...cur, ...p });
  const coreDirty = !!draft && JSON.stringify(draft) !== JSON.stringify(st.settings);
  const dirty = coreDirty || Object.values(edits).some((e) => Object.keys(e).length > 0);
  const discard = () => (setDraft(null), setEdits({}));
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
      for (const [app, values] of Object.entries(edits)) {
        if (!Object.keys(values).length) continue;
        const d = await api<SettingsDoc>('PUT', `/api/apps/${app}/settings`, { values });
        setDocs((all) => ({ ...all, [app]: d }));
        setEdits((e) => ({ ...e, [app]: {} }));
      }
      if (error) toast(friendly(error), 'error');
      else toast(t('Settings saved'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSaving(false);
  };

  const s = st.status;
  const pill =
    s.error && s.state === 'off' ? (
      <Badge tone="bad" title={friendly(s.error)}>
        {t('Error')}
      </Badge>
    ) : s.state === 'connected' ? (
      <Badge tone="ok">
        {t('Connected')} · {s.connections}
      </Badge>
    ) : s.state === 'listening' ? (
      <Badge tone={s.error ? 'warn' : 'accent'} title={s.error ? friendly(s.error) : undefined}>
        {t('Listening')}
      </Badge>
    ) : (
      <Badge>{t('Off')}</Badge>
    );

  /** Les champs d'une section placée, dans ses cartes. */
  const cards = (list: Placed[]) =>
    list.flatMap(({ app, section }) =>
      section.cards.map((c, i) => {
        const fields = c.fields.filter((f) => !f.space);
        if (!fields.length) return null;
        const Icon = sectionIcon(c.icon ?? section.icon);
        return (
          <Card key={`${app}.${section.id}.${i}`} icon={<Icon size={16} />} title={c.title}>
            <FieldGrid two={fields.length > 1 && fields.length % 3 !== 0}>
              {fields.map((f) => (
                <OwnFieldRow key={f.key} f={f} value={valueOf(app, f)} onChange={(v) => setField(app, f, v)} />
              ))}
            </FieldGrid>
          </Card>
        );
      }),
    );
  const port = (v: number) => Math.min(65535, Math.max(1, Math.round(v)));
  const here = placed('newsroom/connectors');
  // Ce qu'un connecteur règle lui-même se montre sur sa ligne ; le reste, dans des cartes.
  const onRow = (id: string) => here.filter((p) => p.app === id).flatMap((p) => p.section.cards.flatMap((c) => c.fields.filter((f) => !f.space)));
  const apart = here.filter((p) => !st.apps.some((a) => a.id === p.app));

  return (
    <>
      <PageHead title={t('Newsroom system')}>{pill}</PageHead>
      <div className="core-ptabs" role="tablist">
        {tabs.map((x) => (
          <button key={x.id} type="button" role="tab" aria-selected={shown === x.id} className={shown === x.id ? 'on' : ''} onClick={() => navigate(`/reglages/redaction/${x.id}`)}>
            {x.label}
          </button>
        ))}
      </div>

      {shown === 'connecteurs' && (
        <>
          <Card icon={<Puzzle size={16} />} title={t('Plugins')}>
            {st.apps.length === 0 ? (
              <Empty text={t('None')} />
            ) : (
              <table className="core-table core-conn">
                <thead>
                  <tr>
                    <th>{t('Name')}</th>
                    <th>{t('Type')}</th>
                    <th>{t('State')}</th>
                    <th className="num">{t('Objects')}</th>
                    <th>{t('Channels')}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {st.apps.map((a) => {
                    const Icon = appIcon(a.icon);
                    const fields = onRow(a.id);
                    return (
                      <Fragment key={a.id}>
                        <tr className={fields.length ? 'has-own' : undefined}>
                          <td>
                            <span className="core-conn-name">
                              <Icon size={15} /> {plainName(a.name)}
                            </span>
                          </td>
                          <td className="st-muted">{a.kind ? t(KINDS[a.kind] ?? a.kind) : '—'}</td>
                          <td>{a.running ? <Badge tone="ok">{t('Running')}</Badge> : <Badge>{t('Stopped')}</Badge>}</td>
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
                        </tr>
                        {fields.length > 0 && (
                          <tr className="core-conn-own">
                            <td colSpan={6}>
                              {fields.map((f) => (
                                <OwnFieldRow key={f.key} f={f} value={valueOf(a.id, f)} onChange={(v) => setField(a.id, f, v)} />
                              ))}
                            </td>
                          </tr>
                        )}
                      </Fragment>
                    );
                  })}
                </tbody>
              </table>
            )}
          </Card>
          {cards(apart)}
        </>
      )}

      {shown === 'regies' && cards(rooms)}

      {shown === 'conducteurs' && (
        <Card icon={<ListOrdered size={16} />} title={t('Running orders')}>
          {st.runningOrders.length === 0 ? (
            <Empty text={t('None')} />
          ) : (
            <table className="core-table">
              <thead>
                <tr>
                  <th>{t('Name')}</th>
                  <th>{t('Control room')}</th>
                  <th className="num">{t('Stories')}</th>
                  <th className="num">{t('Items')}</th>
                  <th className="num">{t('Updated')}</th>
                </tr>
              </thead>
              <tbody>
                {st.runningOrders.map((r) => (
                  <tr key={r.id}>
                    <td title={r.id}>{r.slug || r.id}</td>
                    <td className="st-muted">{r.room || '—'}</td>
                    <td className="num">{r.stories}</td>
                    <td className="num">{r.items}</td>
                    <td className="num st-muted">{r.updated ? timeAgo(r.updated) : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Card>
      )}

      {shown === 'protocole' && (
        <>
          <Card icon={<Cast size={16} />} title={t('MOS device')}>
            <FieldGrid>
              <Field label="" className="core-wide">
                <Switch checked={cur.enabled} onChange={(v) => edit({ enabled: v })} label={t('Enabled')} />
              </Field>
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
          </Card>
          {cards(placed('newsroom/protocol'))}
          <Card icon={<Newspaper size={16} />} title={t('External newsroom system')}>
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
          </Card>
        </>
      )}

      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={discard} leave={{ keeps: (to) => to.startsWith('/reglages/redaction'), onDiscard: discard }} />
    </>
  );
}
