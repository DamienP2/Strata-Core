// Flux › NDI : les entrées choisies (NdiPicker.tsx) et les destinations (ce que le Core envoie en NDI), en bandeaux ;
// une destination est alimentée par un plugin (à qui elle est réservée) ou une source du serveur.
// Ses réglages (bibliothèque, réseau NDI) : Système › Réseau (Network.tsx).
import { useEffect, useRef, useState } from 'react';
import { Plus, Radio } from 'lucide-react';
import { Field, PageHead, SubTabs, t, tn } from '@strata/ui';
import { friendly } from '../../errors';
import { FlowHead, NoFlow } from '../FlowHead';
import { useAsked } from '../flowAsk';
import { useHardware } from './common';
import { Preview } from './Inputs';
import { FlowLine } from '../FlowCard';
import { Band, BandModal, Bands, EssenceTable, Lane, LaneAddr, withGone } from '../FlowBand';
import { deleteFlow } from '../deleteFlow';
import { SourceWindow } from '../SourceWindow';
import { BottomFilters, DestSwitch, DestUse, FeedBlock, passes, useDests, useDestsPoll, useFlowFilter, type FlowFilter } from './Dest';
import { usePoll } from '../../poll';
import { windowMarks } from '../../changes/Marks';
import { changedIn, editHw, freshIn, switchHw, useHw, useSwitching, type NdiOutput } from './store';
import { useRememberedTab } from '../../remember';
import { useSources } from '../SourceIdentity';
import { NewFlowModal, Row } from '../NewFlow';
import { NdiPicker, split } from './NdiPicker';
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

/** NDI : `only` montre une partie seule (Sources ou Destinations). Ses réglages (bibliothèque,
 *  découverte, nom de machine) sont dans Système › Réseau (Network.tsx). */
export function NdiPage({ only, bare }: { only?: 'sources' | 'destinations'; bare?: boolean } = {}) {
  const hw = useHardware();
  const [tab0, setTab] = useRememberedTab<'sources' | 'destinations'>('ndi', 'sources', ['sources', 'destinations'] as const);
  const tab = only ?? tab0;
  const [opened, setOpened] = useState<string | null>(null);
  // Sans liste, l'état des destinations ne sert qu'à la fenêtre ouverte.
  const idle = !!bare && (tab !== 'destinations' || !opened);
  const view = usePoll<OutputsView>(idle ? null : '/api/hardware/ndi/outputs', tab === 'destinations' ? 1000 : 5000);
  const form = useRef<NdiOutput | null>(null);
  const [formValid, setFormValid] = useState(true);
  const [adding, setAdding] = useState(false);
  const [filter, setFilter] = useFlowFilter('ndi.out', true);
  useAsked('ndi', 'out', (a) => (a.add ? setAdding(true) : a.id && setOpened(a.id)));
  useDestsPoll(!idle);
  const dests = useDests();
  if (!hw) return null;
  const [snap, draft] = hw;
  const outs = draft.ndiOutputs ?? [];
  const ins = (draft.ndiInputs ?? []).map((x) => x.id);
  const addOut = (
    <button type="button" className="st-btn primary" onClick={() => setAdding(true)}>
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
  const pic = (o: NdiOutput, st: OutStatus | null | undefined) => <Preview src={`/api/hardware/ndi/outputs/${enc(o.id)}/preview.jpg`} on={st?.state === 'live'} empty={st?.state === 'black' ? t('Black and silence') : o.enabled ? t('No picture') : t('Cut')} />;
  const lane = (o: NdiOutput, st: OutStatus | null | undefined) => {
    const meta = [st?.format, st?.audio ? tn(st.channels, '{n} audio channel', '{n} audio channels') : st ? t('no sound') : null].filter(Boolean).join(' · ');
    return { meta, groups: o.groups ? t('Groups: {groups}', { groups: o.groups }) : t('Public group') };
  };
  const openOut = outs.find((o) => o.id === opened);
  const rows = withGone(snap.config.ndiOutputs ?? [], outs, (o) => o.id);
  const removeOut = async (id: string) => {
    if (await deleteFlow(`d:ndi:${id}`)) setOpened(null);
  };
  const restoreOut = (id: string) =>
    editHw((x) => {
      const back = snap.config.ndiOutputs?.find((y) => y.id === id);
      if (back && !x.ndiOutputs?.some((y) => y.id === id)) x.ndiOutputs = [...(x.ndiOutputs ?? []), back];
    });
  return (
    <>
      {bare ? null : only === 'sources' || only === 'destinations' ? (
        <FlowHead kind="ndi" tab={only} counts={{ sources: ins.length, destinations: outs.length }}>
          {only === 'destinations' && addOut}
        </FlowHead>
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

      {tab === 'sources' && <NdiSources taken={ins} />}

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
                        onDelete={() => void removeOut(o.id)}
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
                  onDelete={() => void removeOut(o.id)}
                  onSave={() => {
                    const v = form.current;
                    if (!v) return false;
                    editHw((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).map((y) => (y.id === o.id ? { ...y, name: v.name, groups: v.groups } : y))));
                  }}
                  valid={formValid}
                  below={
                    <>
                      {st?.connections != null && <FlowLine label={t('Receivers')}>{st.connections}</FlowLine>}
                      {st?.frames ? <FlowLine label={t('Sent / repeated / dropped')}>{`${st.frames} / ${st.repeats ?? 0} / ${(st.drops ?? 0) + (st.late ?? 0)}`}</FlowLine> : null}
                      <FluidityLine p={st?.fluidity} />
                      <EssenceTable heads={[t('NDI groups')]} rows={[{ key: 'n', name: 'NDI', what: l.meta || undefined, cells: [{ tone: b.tone, text: l.groups }] }]} />
                      {o.enabled && st?.error && <p className="core-warn core-fm-err">{friendly(st.error)}</p>}
                    </>
                  }
                >
                  <FeedBlock id={`ndi:${o.id}`} />
                  <OutFields key={o.id} value={o} onChange={(v, ok) => ((form.current = v), setFormValid(ok))} />
                </BandModal>
              );
            })()}
        </>
      )}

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

/** La fenêtre d'une entrée NDI choisie, et le choix de nouvelles (demandées par la liste d'Entrées). */
function NdiSources({ taken }: { taken: string[] }) {
  const [opened, setOpened] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  useAsked('ndi', 'in', (a) => (a.add ? setAdding(true) : a.id && setOpened(a.id)));
  const s = useSources()?.find((x) => x.key === `ndi-in/${opened}`);
  if (adding) return <NdiPicker taken={taken} onClose={() => setAdding(false)} />;
  if (!opened || !taken.includes(opened)) return null;
  const { name, machine } = split(opened);
  return (
    <SourceWindow
      key={opened}
      k={`ndi-in/${opened}`}
      name={opened}
      tag="NDI"
      state={t('Not saved')}
      media={
        s?.offline ? (
          <div className="core-input-pic">
            <span>{t('No picture')}</span>
          </div>
        ) : (
          <Preview src={`/api/hardware/ndi/${enc(opened)}/preview.jpg`} on empty={t('No picture')} />
        )
      }
      info={
        <>
          <FlowLine label={t('Name')}>{name}</FlowLine>
          {machine && <FlowLine label={t('Machine')}>{machine}</FlowLine>}
        </>
      }
      limits="ndi"
      onDelete={() => deleteFlow(`s:ndi-in/${opened}`)}
      onClose={() => setOpened(null)}
    />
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

/** Le nom et les groupes d'une sortie NDI, dans sa fenêtre ; sa source se relie dans le Routage. */
function OutFields({ value, onChange }: { value: NdiOutput; onChange: (v: NdiOutput, valid: boolean) => void }) {
  const [v, setV] = useState<NdiOutput>(value);
  const set = <K extends keyof NdiOutput>(k: K, x: NdiOutput[K]) => setV((cur) => ({ ...cur, [k]: x }));
  // Enregistrée : ses champs changés le montrent.
  const base = useHw((x) => x.snap?.config.ndiOutputs?.find((y) => y.id === value.id));
  const ch = windowMarks<NdiOutput>(v, base, set);
  useEffect(() => {
    const name = v.name.trim();
    onChange({ ...v, name }, !!name && !/[()]/.test(name));
  }, [v]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <>
      <Field label={t('NDI name')} changed={ch('name')} hint={t('Receivers see “MACHINE (name)”. No brackets.')}>
        <input value={v.name} placeholder={t('Programme, Clean feed…')} onChange={(e) => set('name', e.target.value)} />
      </Field>
      <Field label={t('NDI groups')} changed={ch('groups', (g) => g || 'public')} hint={t('Separated by commas. Empty: the public group.')}>
        <input value={v.groups} placeholder="public" onChange={(e) => set('groups', e.target.value)} />
      </Field>
    </>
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
    <NewFlowModal title={t('New output')} sub="NDI" icon={<Radio size={16} />} valid={!!n && !/[()]/.test(n)} onClose={onClose} onCreate={create}>
      <Row label={t('NDI name')}>
        <input value={name} placeholder={t('Programme, Clean feed…')} onChange={(e) => setName(e.target.value)} />
      </Row>
      <Row label={t('NDI groups')}>
        <input value={groups} placeholder="public" onChange={(e) => setGroups(e.target.value)} />
      </Row>
    </NewFlowModal>
  );
}
