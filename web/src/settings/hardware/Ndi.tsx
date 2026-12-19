// Flux › NDI : les sources vues et les destinations (ce que le Core envoie en NDI), en bandeaux ;
// une destination est alimentée par un plugin (à qui elle est réservée) ou une source du serveur.
// Réglages : la bibliothèque et le réseau NDI.
import { useState } from 'react';
import { Network as NetIcon, Plus, Radio, RefreshCw, Send } from 'lucide-react';
import { Dropdown, Field, Modal, PageHead, Segmented, SubTabs, t, tn, toast } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { FlowHead, NoFlow } from '../FlowHead';
import { useAsked } from '../flowAsk';
import { useHardware } from './common';
import { Preview } from './Inputs';
import { FlowLine, Plugins } from '../FlowCard';
import { Band, BandModal, Bands, EssenceTable, Lane, LaneAddr, SourceSw, withGone } from '../FlowBand';
import { dropChange, setEdits, usePendingStore } from '../../changes/store';
import { SourceName, SourceWindow } from '../SourceWindow';
import { BottomFilters, DestSwitch, DestUse, FeedBlock, passes, useDests, useDestsPoll, useFlowFilter, type FlowFilter } from './Dest';
import { useMounted, usePoll, useRepeat } from '../../poll';
import { windowMarks } from '../../changes/Marks';
import { changedIn, editHw, freshIn, useHwMark, switchHw, useHw, useSwitching, type NdiOutput } from './store';
import { useRememberedTab } from '../../remember';
import { refreshSources, setEnabled, useSources } from '../SourceIdentity';
import { NewFlowModal, Row } from '../NewFlow';
import { Bento, Tile } from '../Bento';
import { State } from './bits';
import type { HwConfig, Snapshot } from './store';
import { FluidityLine } from './Fluidity';
import type { Fluidity } from './fluidity';

const enc = encodeURIComponent;

interface OutStatus {
  state: 'starting' | 'live' | 'black' | 'error';
  format?: string | null;
  frames: number;
  connections?: number | null;
  audio: boolean;
  channels: number;
  repeats?: number;
  drops?: number;
  late?: number;
  fluidity?: Fluidity | null;
  error?: string | null;
}

interface OutputsView {
  outputs: (NdiOutput & { flow: string; status?: OutStatus | null; mxlFlow?: string })[];
  sources: { flow: string; label: string; kind: string; output?: string }[];
  on: boolean;
  mxl: boolean;
  sendError?: string | null;
}

/** NDI : `only` montre une partie seule (Sources, Destinations, ou Matériel : la bibliothèque et le réseau NDI). */
export function NdiPage({ only, bare }: { only?: 'sources' | 'destinations' | 'settings'; bare?: boolean } = {}) {
  const hw = useHardware();
  const [tab0, setTab] = useRememberedTab<'sources' | 'destinations'>('ndi', 'sources', ['sources', 'destinations'] as const);
  const tab = only ?? tab0;
  const view = usePoll<OutputsView>('/api/hardware/ndi/outputs', tab === 'destinations' ? 1000 : 5000);
  const [editing, setEditing] = useState<NdiOutput | null>(null);
  const [adding, setAdding] = useState(false);
  const [opened, setOpened] = useState<string | null>(null);
  const [filter, setFilter] = useFlowFilter('ndi.out', true);
  useAsked('ndi', 'out', (a) => (a.add ? setAdding(true) : a.id && setOpened(a.id)));
  useAsked('ndi', 'in', () => setAdding(true), (a) => !!a.add);
  useDestsPoll();
  const dests = useDests();
  // Les sources vues : relues pour les deux onglets (leur nombre est sur l'onglet Sources).
  const seen = useNdiSources((only === 'sources' || only === 'destinations') && !!hw?.[0]?.ndi.path);
  if (!hw) return null;
  const [snap, draft] = hw;
  const outs = draft.ndiOutputs ?? [];
  const newOutput: NdiOutput = { id: '', name: '', enabled: false, source: '', groups: '' };
  const addOut = (
    <button type="button" className="st-btn primary" onClick={() => (only ? setAdding(true) : setEditing(newOutput))}>
      <Plus size={14} /> {t('New flow')}
    </button>
  );
  const pass = (f: FlowFilter, o: NdiOutput) => passes(f, o.enabled, dests.find((d) => d.id === `ndi:${o.id}`));
  const statusOf = (o: NdiOutput) => {
    const live = view?.outputs.find((x) => x.id === o.id);
    // Le statut n'est juste que pour ce qui est enregistré (pas un brouillon renommé).
    return live && live.name === o.name ? live.status : null;
  };
  const saved = (o: NdiOutput) => !!snap.config.ndiOutputs?.some((y) => y.id === o.id);
  const sw = (o: NdiOutput) => <OutSwitch o={o} saved={saved(o)} onDraft={(on) => editHw((x) => void (x.ndiOutputs ?? []).forEach((y) => y.id === o.id && (y.enabled = on)))} />;
  const pic = (o: NdiOutput, st: OutStatus | null | undefined) => <Preview src={`/api/hardware/ndi/outputs/${enc(o.id)}/preview.jpg`} on={st?.state === 'live'} empty={st?.state === 'black' ? t('Black and silence') : o.enabled ? t('No picture') : t('Off')} />;
  const lane = (o: NdiOutput, st: OutStatus | null | undefined) => {
    const meta = [st?.format, st?.audio ? tn(st.channels, '{n} audio channel', '{n} audio channels') : st ? t('no sound') : null].filter(Boolean).join(' · ');
    return { meta, groups: o.groups ? t('Groups: {groups}', { groups: o.groups }) : t('Public group') };
  };
  const openOut = outs.find((o) => o.id === opened);
  // Supprimée en attente, elle reste barrée (Rétablir la remet comme sur le serveur).
  const rows = withGone(snap.config.ndiOutputs ?? [], outs, (o) => o.id);
  const removeOut = (id: string) => {
    setOpened(null);
    editHw((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).filter((y) => y.id !== id)));
  };
  const restoreOut = (id: string) =>
    editHw((x) => {
      const back = snap.config.ndiOutputs?.find((y) => y.id === id);
      if (back && !x.ndiOutputs?.some((y) => y.id === id)) x.ndiOutputs = [...(x.ndiOutputs ?? []), back];
    });
  return (
    <>
      {bare ? null : only === 'sources' || only === 'destinations' ? (
        <FlowHead kind="ndi" tab={only} counts={{ sources: seen.sources?.length, destinations: outs.length }}>
          {only === 'destinations' ? (
            addOut
          ) : (
            <div className="core-actions">
              <button type="button" className="st-btn" disabled={seen.looking || !snap.ndi.path} onClick={() => void seen.look()}>
                <RefreshCw size={14} className={seen.looking ? 'st-spin' : undefined} /> {t('Look again')}
              </button>
              <button type="button" className="st-btn primary" disabled={!snap.ndi.path} onClick={() => setAdding(true)}>
                <Plus size={14} /> {t('New flow')}
              </button>
            </div>
          )}
        </FlowHead>
      ) : only === 'settings' ? (
        <FlowHead kind="ndi" tab="reglages" counts={{ destinations: outs.length }} />
      ) : (
        <PageHead title="NDI" sub={snap.ndi.version ? `NDI ${snap.ndi.version}` : undefined} />
      )}
      {!only && <SubTabs<'sources' | 'destinations'>
        items={[
          { id: 'sources', label: t('Sources · received') },
          { id: 'destinations', label: t('Destinations · sent'), count: outs.length },
        ]}
        value={tab0}
        onChange={setTab}
      >
        {tab === 'destinations' && addOut}
      </SubTabs>}

      {(tab === 'sources' || tab === 'settings') && (
        <>
          {tab !== 'sources' || !only ? (
          <NdiSettings snap={snap} draft={draft} />
          ) : null}
          {tab === 'sources' &&
            (snap.ndi.path || bare ? (
              <NdiSources seen={seen} bare={bare} />
            ) : (
              <>
                <p className="core-warn">{t('NDI is not installed on this server.')}</p>
                <NoFlow icon={Radio} />
              </>
            ))}
        </>
      )}

      {tab === 'destinations' && (
        <>
          {!bare && view && !view.on && <p className="core-warn">{t('NDI is off in Features: nothing is sent.')}</p>}
          {!bare && view?.on && view.sendError && outs.some((o) => o.enabled) && <p className="core-warn">{t('Nothing is sent in NDI: {why}', { why: friendly(view.sendError) })}</p>}
          {!bare && view && !view.mxl && outs.length > 0 && <p className="core-warn">{t('MXL is not available: the NDI destinations need it.')}</p>}
          {bare ? null : rows.length === 0 ? (
            <NoFlow icon={Radio} />
          ) : (
            <>
              <Bands>
                {rows
                  .filter((r) => pass(filter, r.x))
                  .map(({ x: o, gone }) => {
                    const st = statusOf(o);
                    const b = badge(o, st);
                    const l = lane(o, st);
                    return (
                      <Band
                        key={o.id || o.name}
                        dirty={changedIn(useHw.getState().edits, 'ndiOutputs', o.id)}
                        fresh={freshIn(useHw.getState().edits, 'ndiOutputs', o.id)}
                        gone={gone}
                        onDelete={() => removeOut(o.id)}
                        onRestore={() => restoreOut(o.id)}
                        pic={pic(o, st)}
                        name={o.name}
                        tone={b.tone}
                        state={b.text}
                        use={<DestUse id={`ndi:${o.id}`} sources={view?.sources ?? []} />}
                        on={o.enabled}
                        lanes={
                          <>
                            <Lane title={t('Video')} what={st?.format || undefined}>
                              <LaneAddr tone={b.tone}>{l.groups}</LaneAddr>
                            </Lane>
                            {st?.audio && <Lane title={t('Audio')} what={t('{n} ch', { n: st.channels })} />}
                          </>
                        }
                        sw={sw(o)}
                        onOpen={() => setOpened(o.id)}
                      />
                    );
                  })}
              </Bands>
              <BottomFilters out value={filter} onChange={setFilter} count={(f) => outs.filter((o) => pass(f, o)).length} />
            </>
          )}
          {openOut &&
            !editing &&
            (() => {
              const o = openOut;
              const st = statusOf(o);
              const b = badge(o, st);
              const l = lane(o, st);
              return (
                <BandModal
                  name={o.name}
                  dest={`ndi:${o.id}`}
                  tone={b.tone}
                  state={b.text}
                  sw={sw(o)}
                  media={pic(o, st)}
                  onClose={() => setOpened(null)}
                  onDelete={() => removeOut(o.id)}
                  actions={
                    <button type="button" className="st-btn primary" onClick={() => setEditing(o)}>
                      {t('Edit')}
                    </button>
                  }
                >
                  <FeedBlock id={`ndi:${o.id}`} sources={(view?.sources ?? []).filter((x) => x.output !== o.id)} />
                  {st?.connections != null && <FlowLine label={t('Receivers')}>{st.connections}</FlowLine>}
                  {st?.frames ? <FlowLine label={t('Sent / repeated / dropped')}>{`${st.frames} / ${st.repeats ?? 0} / ${(st.drops ?? 0) + (st.late ?? 0)}`}</FlowLine> : null}
                  <FluidityLine p={st?.fluidity} />
                  <EssenceTable heads={[t('NDI groups')]} rows={[{ key: 'n', name: 'NDI', what: l.meta || undefined, cells: [{ tone: b.tone, text: l.groups }] }]} />
                  {o.enabled && st?.error && <p className="core-warn core-fm-err">{friendly(st.error)}</p>}
                </BandModal>
              );
            })()}
        </>
      )}

      {editing && (
        <OutputEditor
          value={editing}
          taken={outs.filter((o) => o.id !== editing.id).map((o) => o.id)}
          onClose={() => setEditing(null)}
          onSave={(v) => {
            editHw((x) => {
              const list = [...(x.ndiOutputs ?? [])];
              const k = editing.id ? list.findIndex((y) => y.id === editing.id) : -1;
              if (k < 0) list.push(v);
              else list[k] = v;
              x.ndiOutputs = list;
            });
            setEditing(null);
          }}
        />
      )}
      {adding && tab === 'sources' && <NewNdiSource seen={seen.sources ?? []} onClose={() => setAdding(false)} />}
      {adding && tab === 'destinations' && <NewNdiOutput taken={outs.map((o) => o.id)} onClose={() => setAdding(false)} />}
    </>
  );
}

type Tone = 'ok' | 'warn' | 'bad';

/** L'état d'une destination : sa pastille et ce qu'elle dit. */
function badge(o: NdiOutput, st: OutStatus | null | undefined): { tone?: Tone; text: string } {
  if (!o.enabled) return { text: t('Cut') };
  switch (st?.state) {
    case 'live':
      return { tone: 'ok', text: t('On air') };
    case 'black':
      return { tone: 'warn', text: t('Black on air') };
    case 'error':
      return { tone: 'bad', text: t('Error') };
    default:
      return { text: st ? t('Starting…') : t('Not saved') };
  }
}

/** Les sources NDI vues sur le réseau, relues toutes les 10 s (`on` : sinon, aucune). */
function useNdiSources(on: boolean) {
  const [sources, setSources] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [looking, setLooking] = useState(false);
  const mounted = useMounted();
  // `alive` : faux une fois la page quittée (ou la recherche régulière arrêtée) ; rien ne change alors.
  const look = async (alive: () => boolean = mounted) => {
    setLooking(true);
    try {
      const r = await api<{ sources: string[] }>('GET', '/api/hardware/ndi/sources');
      if (alive()) {
        setSources((cur) => (JSON.stringify(cur) === JSON.stringify(r.sources) ? cur : r.sources));
        setError(null);
      }
    } catch (e) {
      if (alive()) setError(friendly(e));
    }
    if (mounted()) setLooking(false);
  };
  useRepeat(on && 'ndi', 10000, (alive) => look(alive));
  return { sources, error, looking, look };
}

/** « MACHINE (nom) » : le nom, et la machine. */
function split(full: string): { name: string; machine: string } {
  const m = /^(.*?) \((.*)\)$/.exec(full);
  return m ? { name: m[2], machine: m[1] } : { name: full, machine: '' };
}

function NdiSources({ seen, bare }: { seen: ReturnType<typeof useNdiSources>; bare?: boolean }) {
  const { sources, error } = seen;
  const [filter, setFilter] = useFlowFilter('ndi.in', false);
  const [opened, setOpened] = useState<string | null>(null);
  useAsked('ndi', 'in', (a) => setOpened(a.id!), (a) => !!a.id);
  const all = useSources();
  // Les sources NDI activées un jour mais plus vues : grisées, à couper pour les retirer.
  const gone = sources === null ? [] : (all ?? []).filter((s) => s.key.startsWith('ndi-in/') && s.enabled && !sources.includes(s.key.slice('ndi-in/'.length)));
  const rows = [...gone.map((s) => ({ full: s.key.slice('ndi-in/'.length), gone: true })), ...(sources ?? []).map((full) => ({ full, gone: false }))];
  const info = (full: string) => all?.find((s) => s.key === `ndi-in/${full}`);
  // Les sources supprimées en attente (reçues par le Core : plus reçues une fois enregistré).
  const deleted = usePendingStore((st) => st.list.filter((c) => c.kind === 'source' && c.edits.some((e) => e.path[0] === '$delete')).map((c) => c.key).join('\n'));
  const isDeleted = (full: string) => deleted.split('\n').includes(`ndi-in/${full}`);
  const remove = (full: string) => {
    const s = info(full);
    setEdits('source', `ndi-in/${full}`, [{ path: ['$delete'], base: undefined, value: true }], { page: location.pathname, item: s?.label || split(full).name });
  };
  const on = (full: string) => !!info(full)?.enabled;
  const view = (r: { full: string; gone: boolean }) => {
    const s = info(r.full);
    const { name, machine } = split(r.full);
    const st: { tone?: Tone; text: string } = r.gone ? { tone: 'warn', text: t('Gone') } : s?.enabled ? { tone: 'ok', text: t('Received') } : { text: t('Off') };
    const pic = r.gone ? (
      <div className="core-input-pic">
        <span>{t('Source gone')}</span>
      </div>
    ) : (
      <Preview src={`/api/hardware/ndi/${enc(r.full)}/preview.jpg`} on empty={t('No picture')} />
    );
    return { name, machine, st, pic, users: (s?.usedBy ?? []).map((id) => ({ id })) };
  };
  // Une source reçue mais plus vue sur le réseau s'ouvre quand même (depuis Entrées).
  const open = rows.find((r) => r.full === opened) ?? (opened && bare ? { full: opened, gone: false } : undefined);
  return (
    <>
      {!bare && error && <p className="core-warn">{error}</p>}
      {bare ? null : sources !== null && rows.length === 0 ? (
        <NoFlow icon={Radio} />
      ) : (
        <Bands>
          {rows
            .filter((r) => passes(filter, on(r.full)))
            .map((r) => {
              const v = view(r);
              return (
                <Band
                  key={r.full}
                  gone={isDeleted(r.full)}
                  onDelete={on(r.full) ? () => remove(r.full) : undefined}
                  onRestore={() => dropChange('source', `ndi-in/${r.full}`)}
                  pic={v.pic}
                  src={`ndi-in/${r.full}`}
                  name={<SourceName k={`ndi-in/${r.full}`} name={v.name} />}
                  from={v.machine || undefined}
                  tone={v.st.tone}
                  state={v.st.text}
                  use={<Plugins list={v.users} none="—" />}
                  on={on(r.full) && !r.gone}
                  lanes={
                    <Lane title="NDI">
                      <LaneAddr tone={v.st.tone}>{r.full}</LaneAddr>
                    </Lane>
                  }
                  sw={<SourceSw k={`ndi-in/${r.full}`} />}
                  onOpen={() => setOpened(r.full)}
                />
              );
            })}
        </Bands>
      )}
      {!bare && rows.length > 0 && <BottomFilters out={false} value={filter} onChange={setFilter} count={(f) => rows.filter((r) => passes(f, on(r.full))).length} />}
      {open &&
        (() => {
          const v = view(open);
          return (
            <SourceWindow
              key={open.full}
              k={`ndi-in/${open.full}`}
              name={v.name}
              tag="NDI"
              tone={v.st.tone}
              state={v.st.text}
              media={v.pic}
              info={
                <>
                  {v.machine && (
                    <FlowLine label={t('Machine')}>
                      <span className="st-mono">{v.machine}</span>
                    </FlowLine>
                  )}
                  <FlowLine label={t('NDI name')}>
                    <span className="st-mono">{open.full}</span>
                  </FlowLine>
                </>
              }
              limits="ndi"
              onClose={() => setOpened(null)}
            />
          );
        })()}
    </>
  );
}

/** Un identifiant d'après le nom : « Caméra 2 » → « camera-2 ». */
function slug(name: string, taken: string[]): string {
  const base =
    name
      .normalize('NFD')
      .replace(/[̀-ͯ]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 40) || 'ndi';
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** Déclare une destination NDI (son nom, ses groupes) ; ce qui l'alimente se choisit dans sa fenêtre. */
function OutputEditor({ value, taken, onClose, onSave }: { value: NdiOutput; taken: string[]; onClose: () => void; onSave: (v: NdiOutput) => void }) {
  const [v, setV] = useState<NdiOutput>(value);
  const set = <K extends keyof NdiOutput>(k: K, x: NdiOutput[K]) => setV((cur) => ({ ...cur, [k]: x }));
  // Enregistrée : ses champs changés le montrent.
  const base = useHw((x) => (value.id ? x.snap?.config.ndiOutputs?.find((y) => y.id === value.id) : undefined));
  const ch = windowMarks<NdiOutput>(v, base, set);
  const name = v.name.trim();
  const valid = name && !/[()]/.test(name);
  const save = () => {
    if (!valid) return;
    onSave({ ...v, name, id: v.id || slug(name, taken) });
  };
  return (
    <Modal
      title={value.name ? t('Edit {name}', { name: value.name }) : t('New flow')}
      icon={<Send size={16} />}
      onClose={onClose}
      onSubmit={save}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!valid}>
            {value.name ? t('OK') : t('Create')}
          </button>
        </>
      }
    >
      <Field label={t('NDI name')} changed={ch('name')} hint={t('Receivers see “MACHINE (name)”. No brackets.')}>
        <input value={v.name} autoFocus placeholder={t('Programme, Clean feed…')} onChange={(e) => set('name', e.target.value)} />
      </Field>
      <Field label={t('NDI groups')} changed={ch('groups', (g) => g || 'public')} hint={t('Separated by commas. Empty: the public group.')}>
        <input value={v.groups} placeholder="public" onChange={(e) => set('groups', e.target.value)} />
      </Field>
    </Modal>
  );
}

/** Réseau › NDI : la bibliothèque NDI, puis le réseau NDI (interface, découverte, nom de machine). */
/** Système › Réseau › NDI : la bibliothèque, le serveur de découverte et le nom de machine (la carte
 *  réseau du NDI est dans les rôles, au-dessus). */
export function NdiNetwork() {
  const hw = useHardware();
  if (!hw) return null;
  return <NdiSettings snap={hw[0]} draft={hw[1]} />;
}

function NdiSettings({ snap, draft }: { snap: Snapshot; draft: HwConfig }) {
  const mk = useHwMark();
  return (
    <Bento>
      <Tile icon={<Radio size={15} />} title={t('NDI library')} span={1}>
        <div className="core-ndi-lib">
          {snap.ndi.path ? <State tone="ok">{t('Installed')}</State> : <State tone="warn">{t('Not installed')}</State>}
          {snap.ndi.version && <span className="st-num st-muted">{snap.ndi.version}</span>}
        </div>
      </Tile>
      <Tile icon={<NetIcon size={15} />} title={t('NDI network')} span={3}>
        <div className="core-fields">
          <Field label={t('Discovery server')} changed={mk(['ndi', 'discovery'])}>
            <input className="st-mono" value={draft.ndi.discovery} placeholder="10.0.0.2" onChange={(e) => editHw((x) => void (x.ndi.discovery = e.target.value))} />
          </Field>
          <Field label={t('Machine name')} changed={mk(['ndi', 'machine'])}>
            <input value={draft.ndi.machine} placeholder={t('The computer’s')} onChange={(e) => editHw((x) => void (x.ndi.machine = e.target.value))} />
          </Field>
        </div>
      </Tile>
    </Bento>
  );
}

/** À l'antenne / coupée : aussitôt (une destination pas encore enregistrée suit la barre) ; même
 * quand son plugin s'en sert (coupure d'urgence, confirmée). */
function OutSwitch({ o, saved, onDraft }: { o: NdiOutput; saved: boolean; onDraft: (on: boolean) => void }) {
  const busy = useSwitching(`ndi:${o.id}`);
  return (
    <DestSwitch
      id={`ndi:${o.id}`}
      name={o.name}
      on={o.enabled}
      disabled={busy}
      onChange={(on) => (saved ? void switchHw('ndi', o.id, on, (x) => void (x.ndiOutputs ?? []).forEach((y) => y.id === o.id && (y.enabled = on))) : onDraft(on))}
    />
  );
}

// ---------- Nouveau flux ----------

/** Une source NDI vue sur le réseau, reçue par le Core (activée), avec son nom et sa bande passante. */
function NewNdiSource({ seen, onClose }: { seen: string[]; onClose: () => void }) {
  const all = useSources();
  const free = seen.filter((full) => !all?.find((s) => s.key === `ndi-in/${full}`)?.enabled);
  const [full, setFull] = useState(free[0] ?? '');
  const [name, setName] = useState('');
  const [low, setLow] = useState(false);
  const [busy, setBusy] = useState(false);
  const create = async () => {
    const key = `ndi-in/${full}`;
    setBusy(true);
    try {
      if (name.trim()) await api('PUT', '/api/sources/meta', { key, label: name.trim(), logo: '' });
      if (!(await setEnabled(key, true))) return;
      if (low) await api('PUT', '/api/sources/limits', { key, limits: { decode: '', threads: 0, maxHeight: 0, maxFps: 0, bandwidth: 'low' } });
      await refreshSources();
      onClose();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  return (
    <NewFlowModal title={t('New NDI flow')} sub={t('Source')} icon={<Radio size={16} />} valid={!!full} busy={busy} onClose={onClose} onCreate={() => void create()}>
      <Row label={t('Source')}>
        <Dropdown value={full} placeholder={free.length ? t('Choose…') : t('No source seen')} options={free.map((x) => ({ value: x, label: x }))} onChange={setFull} />
      </Row>
      <Row label={t('Name')}>
        <input value={name} placeholder={full ? split(full).name : ''} onChange={(e) => setName(e.target.value)} />
      </Row>
      <Row label={t('Bandwidth')}>
        <Segmented<'full' | 'low'> value={low ? 'low' : 'full'} onChange={(v) => setLow(v === 'low')} options={[{ value: 'full', label: t('Full') }, { value: 'low', label: t('Low') }]} />
      </Row>
    </NewFlowModal>
  );
}

/** Une destination NDI : son nom NDI et ses groupes ; ce qui l'alimente se choisit dans sa fenêtre. */
export function NewNdiOutput({ taken, onClose }: { taken: string[]; onClose: () => void }) {
  const [name, setName] = useState('');
  const [groups, setGroups] = useState('');
  const n = name.trim();
  const create = () => {
    const id = slug(n, taken);
    editHw((x) => void (x.ndiOutputs = [...(x.ndiOutputs ?? []), { id, name: n, enabled: false, source: '', groups: groups.trim() }]));
    onClose();
  };
  return (
    <NewFlowModal title={t('New NDI flow')} sub={t('Destination')} icon={<Radio size={16} />} valid={!!n && !/[()]/.test(n)} onClose={onClose} onCreate={create}>
      <Row label={t('NDI name')}>
        <input value={name} placeholder={t('Programme, Clean feed…')} onChange={(e) => setName(e.target.value)} />
      </Row>
      <Row label={t('NDI groups')}>
        <input value={groups} placeholder="public" onChange={(e) => setGroups(e.target.value)} />
      </Row>
    </NewFlowModal>
  );
}
