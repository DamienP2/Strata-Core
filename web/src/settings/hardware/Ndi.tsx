// Flux › NDI : les sources vues (avec leur aperçu) et les destinations (ce que le Core envoie en
// NDI). Matériel › NDI : la bibliothèque et le réseau NDI.
import { useState } from 'react';
import { Network as NetIcon, Pencil, Plus, Radio, RefreshCw, Search, Send, Trash2 } from 'lucide-react';
import { Dropdown, Empty, Field, Modal, PageHead, SubTabs, Switch, confirmDialog, t, tn } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { FlowHead } from '../FlowHead';
import { HwSaveBar, useHardware } from './common';
import { Preview } from './Inputs';
import { FlowCard, FlowEdit, FlowGrid, FlowLine, FlowState, PreviewHead, SourcePreview } from '../FlowCard';
import { DestUse, ModeCards, heldNames, type DestMode, type Holder } from './Dest';
import { useMounted, usePoll, useRepeat } from '../../poll';
import { nicOptions } from './Hardware';
import { editHw, switchHw, useSwitching, type NdiOutput } from './store';
import { useRememberedTab } from '../../remember';
import { useSources } from '../SourceIdentity';
import { EthernetPort } from 'lucide-react';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';
import { State } from './bits';
import type { HwConfig, Snapshot } from './store';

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
  error?: string | null;
}

interface OutputsView {
  outputs: (NdiOutput & { flow: string; status?: OutStatus | null; mxlFlow?: string; heldBy?: Holder[] })[];
  sources: { flow: string; label: string; kind: string; output?: string }[];
  on: boolean;
  mxl: boolean;
  sendError?: string | null;
}

/** NDI : `only` montre une partie seule (Sources, Destinations, ou Matériel : la bibliothèque et le réseau NDI). */
export function NdiPage({ only }: { only?: 'sources' | 'destinations' | 'settings' } = {}) {
  const hw = useHardware();
  const [tab0, setTab] = useRememberedTab<'sources' | 'destinations'>('ndi', 'sources', ['sources', 'destinations'] as const);
  const tab = only ?? tab0;
  const view = usePoll<OutputsView>('/api/hardware/ndi/outputs', tab === 'destinations' ? 1000 : 5000);
  const [editing, setEditing] = useState<NdiOutput | null>(null);
  // « Une source » choisi, la source pas encore.
  const [picking, setPicking] = useState<string[]>([]);
  // Les sources vues : relues pour les deux onglets (leur nombre est sur l'onglet Sources).
  const seen = useNdiSources((only === 'sources' || only === 'destinations') && !!hw?.[0]?.ndi.path);
  if (!hw) return null;
  const [snap, draft] = hw;
  const outs = draft.ndiOutputs ?? [];
  const newOutput: NdiOutput = { id: '', name: '', enabled: false, source: '', groups: '' };
  const addOut = (
    <button type="button" className="st-btn primary" onClick={() => setEditing(newOutput)}>
      <Plus size={14} /> {t('New destination')}
    </button>
  );
  return (
    <>
      {only === 'sources' || only === 'destinations' ? (
        <FlowHead kind="ndi" tab={only} counts={{ sources: seen.sources?.length, destinations: outs.length }}>
          {only === 'destinations' ? (
            addOut
          ) : (
            <button type="button" className="st-btn" disabled={seen.looking || !snap.ndi.path} onClick={() => void seen.look()}>
              <RefreshCw size={14} className={seen.looking ? 'st-spin' : undefined} /> {t('Look again')}
            </button>
          )}
        </FlowHead>
      ) : only === 'settings' ? (
        <PageHero icon={<EthernetPort size={26} />} title={t('Network')} />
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
          {tab === 'sources' && (snap.ndi.path ? <NdiSources seen={seen} /> : <p className="core-warn">{t('NDI is not installed on this server.')}</p>)}
        </>
      )}

      {tab === 'destinations' && (
        <>
          {view && !view.on && <p className="core-warn">{t('NDI is off in Features: nothing is sent.')}</p>}
          {view?.on && view.sendError && outs.some((o) => o.enabled) && <p className="core-warn">{t('Nothing is sent in NDI: {why}', { why: friendly(view.sendError) })}</p>}
          {view && !view.mxl && outs.length > 0 && <p className="core-warn">{t('MXL is not available: the NDI destinations need it.')}</p>}
          {outs.length === 0 ? (
            <Empty icon={Send} text={t('No NDI destination')} />
          ) : (
            <FlowGrid>
              {outs.map((o) => {
                const live = view?.outputs.find((x) => x.id === o.id);
                // Le statut n'est juste que pour ce qui est enregistré (pas un brouillon renommé).
                const st = live && live.name === o.name ? live.status : null;
                const held: Holder[] = o.app ? [{ id: o.app, name: o.app }] : (live?.heldBy ?? []);
                const mode: DestMode = o.source || picking.includes(o.id) ? 'source' : 'app';
                const meta = [st?.format, st?.audio ? tn(st.channels, '{n} audio channel', '{n} audio channels') : st ? t('no sound') : null].filter(Boolean).join(' · ');
                const edit = (f: (y: NdiOutput) => NdiOutput) => editHw((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).map((y) => (y.id === o.id ? f(y) : y))));
                return (
                  <FlowCard
                    key={o.id || o.name}
                    out
                    pic={<Preview src={`/api/hardware/ndi/outputs/${enc(o.id)}/preview.jpg`} on={st?.state === 'live'} empty={st?.state === 'black' ? t('Black and silence') : o.enabled ? t('No picture') : mode === 'app' && !o.app ? '' : t('Off')} />}
                    state={!o.enabled ? (mode === 'app' && !o.app ? <FlowState>{t('Ready: started by a plugin')}</FlowState> : null) : stateBadge(st)}
                    name={o.name}
                    meta={meta || undefined}
                    dim={!o.enabled}
                    toggle={o.app || (!held.length && o.source) ? <OutSwitch o={o} saved={!!snap.config.ndiOutputs?.some((y) => y.id === o.id)} onDraft={(on) => edit((y) => ({ ...y, enabled: on }))} /> : false}
                    error={o.enabled && st?.error ? friendly(st.error) : null}
                    address={o.groups ? t('Groups: {groups}', { groups: o.groups }) : t('Public group')}
                    plain
                    actions={
                      <>
                        {!o.app && (
                          <button type="button" className="st-icon-btn ghost" title={t('Edit')} aria-label={t('Edit')} onClick={() => setEditing(o)}>
                            <Pencil size={14} />
                          </button>
                        )}
                        <button
                          type="button"
                          className="st-icon-btn ghost"
                          disabled={!o.app && held.length > 0}
                          title={!o.app && held.length > 0 ? t('Reserved for {app}', { app: heldNames(held) }) : t('Delete')}
                          onClick={async () => {
                            if (await confirmDialog({ title: t('Delete {name}?', { name: o.name }), confirm: t('Delete'), danger: true })) {
                              editHw((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).filter((y) => y.id !== o.id)));
                            }
                          }}
                        >
                          <Trash2 size={14} />
                        </button>
                      </>
                    }
                  >
                    {st?.connections != null && <FlowLine label={t('Receivers')}>{st.connections}</FlowLine>}
                    {st?.repeats || st?.drops ? <FlowLine label={t('Repeated / dropped')}>{`${st.repeats ?? 0} / ${st.drops ?? 0}`}</FlowLine> : null}
                    <DestUse
                      mode={mode}
                      held={held}
                      onMode={(m) => {
                        if (m === 'source') setPicking((p) => [...p, o.id]);
                        else {
                          setPicking((p) => p.filter((x) => x !== o.id));
                          edit((y) => ({ ...y, source: '', enabled: false }));
                        }
                      }}
                      source={o.source}
                      sources={(view?.sources ?? []).filter((x) => x.output !== o.id)}
                      onSource={(v) => {
                        setPicking((p) => p.filter((x) => x !== o.id));
                        edit((y) => ({ ...y, source: v }));
                      }}
                    />
                    {mode === 'app' && !held.length ? (
                      <FlowLine label={t('Sends')}>
                        <span className="core-fc-none" title={live?.mxlFlow ? `MXL : ${live.mxlFlow}` : undefined}>
                          {t('A plugin')}
                        </span>
                      </FlowLine>
                    ) : null}
                  </FlowCard>
                );
              })}
            </FlowGrid>
          )}
        </>
      )}

      {editing && (
        <OutputEditor
          value={editing}
          sources={view?.sources ?? []}
          held={editing.id ? (view?.outputs.find((x) => x.id === editing.id)?.heldBy ?? []) : []}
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
      <HwSaveBar />
    </>
  );
}

function stateBadge(st: OutStatus | null | undefined) {
  switch (st?.state) {
    case 'live':
      return <FlowState tone="ok">{t('On air')}</FlowState>;
    case 'black':
      return <FlowState tone="warn">{t('Black on air')}</FlowState>;
    case 'error':
      return <FlowState tone="bad">{t('Error')}</FlowState>;
    default:
      return <FlowState>{st ? t('Starting…') : t('Not saved')}</FlowState>;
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

function NdiSources({ seen }: { seen: ReturnType<typeof useNdiSources> }) {
  const { sources, error } = seen;
  // Les sources NDI activées un jour mais plus vues : grisées, à couper pour les retirer.
  const all = useSources();
  const gone = sources === null ? [] : (all ?? []).filter((s) => s.key.startsWith('ndi-in/') && s.enabled && !sources.includes(s.key.slice('ndi-in/'.length)));
  return (
    <>
      {error && <p className="core-warn">{error}</p>}
      {sources !== null && sources.length === 0 && gone.length === 0 ? (
        <Empty icon={Search} text={t('No source seen')} />
      ) : (
        <FlowGrid>
          {gone.map((s) => {
            const name = s.key.slice('ndi-in/'.length);
            const m = /^(.*?) \((.*)\)$/.exec(name);
            return (
              <FlowCard
                key={s.key}
                source={s.key}
                dim
                pic={
                  <div className="core-input-pic">
                    <span>{t('Source gone')}</span>
                  </div>
                }
                state={<FlowState tone="warn">{t('Gone')}</FlowState>}
                name={m ? m[2] : name}
              >
                {m && (
                  <FlowLine label={t('Machine')}>
                    <span className="st-mono">{m[1]}</span>
                  </FlowLine>
                )}
              </FlowCard>
            );
          })}
          {(sources ?? []).map((name) => {
            const m = /^(.*?) \((.*)\)$/.exec(name);
            return (
              <FlowCard key={name} source={`ndi-in/${name}`} pic={<Preview src={`/api/hardware/ndi/${enc(name)}/preview.jpg`} on empty={t('No picture')} />} name={m ? m[2] : name}>
                {m && (
                  <FlowLine label={t('Machine')}>
                    <span className="st-mono">{m[1]}</span>
                  </FlowLine>
                )}
              </FlowCard>
            );
          })}
        </FlowGrid>
      )}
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

function OutputEditor({ value, sources, held, taken, onClose, onSave }: { value: NdiOutput; sources: OutputsView['sources']; held: Holder[]; taken: string[]; onClose: () => void; onSave: (v: NdiOutput) => void }) {
  const [v, setV] = useState<NdiOutput>(value);
  const [mode, setMode] = useState<DestMode>(value.source ? 'source' : 'app');
  const set = <K extends keyof NdiOutput>(k: K, x: NdiOutput[K]) => setV({ ...v, [k]: x });
  const name = v.name.trim();
  const locked = held.length > 0;
  const valid = name && !/[()]/.test(name) && (locked || mode === 'app' || v.source);
  const save = () => {
    if (!valid) return;
    const id = v.id || slug(name, taken);
    // Réservée : l'appli la pilote (le serveur garde ce qu'elle envoie). Pour une appli : rien ne
    // part avant qu'elle la lance. Une source : envoyée dès l'enregistrement.
    const use = locked ? {} : mode === 'app' ? { source: '', enabled: false } : { enabled: value.id ? v.enabled : false };
    onSave({ ...v, ...use, name, id });
  };
  return (
    <Modal
      title={value.name ? t('Edit {name}', { name: value.name }) : t('New NDI destination')}
      icon={<Send size={16} />}
      wide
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
      <FlowEdit
        preview={
          !locked && mode === 'source' ? (
            <SourcePreview source={v.source} />
          ) : value.id ? (
            <>
              <PreviewHead>{locked ? heldNames(held) : t('A plugin')}</PreviewHead>
              <Preview src={`/api/hardware/ndi/outputs/${encodeURIComponent(value.id)}/preview.jpg`} on={value.enabled} empty={t('Nothing sent')} />
            </>
          ) : (
            <SourcePreview source="" none={t('The programme of a plugin')} />
          )
        }
      >
        <Field label={t('NDI name')} hint={t('Receivers see “MACHINE (name)”. No brackets.')}>
          <input value={v.name} autoFocus placeholder={t('Programme, Clean feed…')} onChange={(e) => set('name', e.target.value)} />
        </Field>
        <Field label={t('Used by')} group>
          <ModeCards mode={mode} held={held} onChange={setMode} />
        </Field>
        {!locked && mode === 'source' && (
          <Field label={t('Source')} group>
            <Dropdown
              value={v.source}
              placeholder={t('Choose a source')}
              options={sources.filter((s) => !s.output || s.output !== value.id).map((s) => ({ value: s.flow, label: s.kind === 'app' || s.kind === 'ndi' ? t('Same stream as {name}', { name: s.label }) : s.kind === 'pattern' ? `${t('Test pattern')} · ${s.label}` : s.label }))}
              onChange={(x) => set('source', x)}
            />
          </Field>
        )}
        <Field label={t('NDI groups')} hint={t('Separated by commas. Empty: the public group.')}>
          <input value={v.groups} placeholder="public" onChange={(e) => set('groups', e.target.value)} />
        </Field>
      </FlowEdit>
    </Modal>
  );
}

/** Réseau › NDI : la bibliothèque NDI, puis le réseau NDI (interface, découverte, nom de machine). */
function NdiSettings({ snap, draft }: { snap: Snapshot; draft: HwConfig }) {
  return (
    <Bento>
      <Tile icon={<Radio size={15} />} title={t('NDI library')} span={1}>
        <div className="core-ndi-lib">
          {snap.ndi.path ? <State tone="ok">{t('Installed')}</State> : <State tone="warn">{t('Not installed')}</State>}
          {snap.ndi.version && <span className="st-mono st-muted">{snap.ndi.version}</span>}
        </div>
      </Tile>
      <Tile icon={<NetIcon size={15} />} title={t('NDI network')} span={3}>
        <div className="core-fields">
          <Field label={t('Interface')} group>
            <Dropdown value={draft.network.ndi} options={nicOptions(snap.nics)} onChange={(v) => editHw((x) => void (x.network.ndi = v))} />
          </Field>
          <Field label={t('Discovery server')}>
            <input className="st-mono" value={draft.ndi.discovery} placeholder="10.0.0.2" onChange={(e) => editHw((x) => void (x.ndi.discovery = e.target.value))} />
          </Field>
          <Field label={t('Machine name')}>
            <input value={draft.ndi.machine} placeholder={t('The computer’s')} onChange={(e) => editHw((x) => void (x.ndi.machine = e.target.value))} />
          </Field>
        </div>
      </Tile>
    </Bento>
  );
}

/** À l'antenne / coupée : aussitôt (une destination pas encore enregistrée suit la barre). */
function OutSwitch({ o, saved, onDraft }: { o: NdiOutput; saved: boolean; onDraft: (on: boolean) => void }) {
  const busy = useSwitching(`ndi:${o.id}`);
  return (
    <Switch
      checked={o.enabled}
      disabled={busy}
      title={o.enabled ? t('On air') : t('Cut')}
      onChange={(on) => (saved ? void switchHw('ndi', o.id, on, (x) => void (x.ndiOutputs ?? []).forEach((y) => y.id === o.id && (y.enabled = on))) : onDraft(on))}
    />
  );
}
