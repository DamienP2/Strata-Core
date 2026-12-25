// Les fenêtres des entrées NDI choisies (NdiPicker.tsx) et des destinations (ce que le Core envoie en NDI) ;
// une destination est alimentée par un plugin (à qui elle est réservée) ou une source du serveur.
// Ses réglages (bibliothèque, réseau NDI) : Système › Réseau (Network.tsx).
import { useEffect, useRef, useState } from 'react';
import { Radio } from 'lucide-react';
import { Field, t, tn } from '@strata/ui';
import { friendly } from '../../errors';
import { useAsked } from '../flowAsk';
import { useHardware } from './common';
import { Preview } from './Inputs';
import { FlowLine } from '../FlowCard';
import { BandModal, EssenceTable } from '../FlowBand';
import { deleteFlow } from '../deleteFlow';
import { SourceWindow } from '../SourceWindow';
import { DestSwitch, FeedBlock, useDestsPoll } from './Dest';
import { usePoll } from '../../poll';
import { windowMarks } from '../../changes/Marks';
import { editHw, switchHw, useHw, useSwitching, type HwConfig, type NdiOutput, type Snapshot } from './store';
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
  outputs: (NdiOutput & { status?: OutStatus | null })[];
}

/** NDI : les fenêtres des sources ou des destinations. Ses réglages (bibliothèque, découverte, nom
 *  de machine) sont dans Système › Réseau (Network.tsx). */
export function NdiPage({ only }: { only: 'sources' | 'destinations' }) {
  const hw = useHardware();
  if (!hw) return null;
  return only === 'sources' ? <NdiSources taken={(hw[1].ndiInputs ?? []).map((x) => x.id)} /> : <NdiOutputs snap={hw[0]} draft={hw[1]} />;
}

/** La fenêtre d'une destination NDI, et la création d'une nouvelle (demandées par la liste). */
function NdiOutputs({ snap, draft }: { snap: Snapshot; draft: HwConfig }) {
  const [opened, setOpened] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  // Aucune fenêtre ouverte : rien à lire.
  const view = usePoll<OutputsView>(opened ? '/api/hardware/ndi/outputs' : null, 1000);
  const form = useRef<NdiOutput | null>(null);
  const [formValid, setFormValid] = useState(true);
  useAsked('ndi', 'out', (a) => (a.add ? setAdding(true) : a.id && setOpened(a.id)));
  useDestsPoll(!!opened);
  const outs = draft.ndiOutputs ?? [];
  const o = outs.find((x) => x.id === opened);
  const fenetre = (o: NdiOutput) => {
    const live = view?.outputs.find((x) => x.id === o.id);
    // Le statut n'est juste que pour ce qui est enregistré (pas un brouillon renommé).
    const st = live && live.name === o.name ? live.status : null;
    const b = badge(o, st);
    const saved = !!snap.config.ndiOutputs?.some((y) => y.id === o.id);
    const what = [st?.format, st?.audio ? tn(st.channels, '{n} audio channel', '{n} audio channels') : st ? t('no sound') : null].filter(Boolean).join(' · ');
    return (
      <BandModal
        name={o.name}
        dest={`ndi:${o.id}`}
        tone={b.tone}
        state={b.text}
        sw={<OutSwitch o={o} saved={saved} onDraft={(on) => editHw((x) => void (x.ndiOutputs ?? []).forEach((y) => y.id === o.id && (y.enabled = on)))} />}
        media={<Preview src={`/api/hardware/ndi/outputs/${enc(o.id)}/preview.jpg`} on={st?.state === 'live'} empty={st?.state === 'black' ? t('Black and silence') : o.enabled ? t('No picture') : t('Cut')} />}
        onClose={() => setOpened(null)}
        onDelete={async () => {
          if (await deleteFlow(`d:ndi:${o.id}`)) setOpened(null);
        }}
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
            <EssenceTable heads={[t('NDI groups')]} rows={[{ key: 'n', name: 'NDI', what: what || undefined, cells: [{ tone: b.tone, text: o.groups ? t('Groups: {groups}', { groups: o.groups }) : t('Public group') }] }]} />
            {o.enabled && st?.error && <p className="core-warn core-fm-err">{friendly(st.error)}</p>}
          </>
        }
      >
        <FeedBlock id={`ndi:${o.id}`} />
        <OutFields key={o.id} value={o} onChange={(v, ok) => ((form.current = v), setFormValid(ok))} />
      </BandModal>
    );
  };
  return (
    <>
      {o && fenetre(o)}
      {adding && <NewNdiOutput taken={outs.map((x) => x.id)} onClose={() => setAdding(false)} />}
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
