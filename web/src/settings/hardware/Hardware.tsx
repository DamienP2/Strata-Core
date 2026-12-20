// Le matériel : Flux › SDI (In, Out, Réglages : les cartes), Flux › 2110 › Réglages (rôles des ports,
// ports média, NMOS), Système › Réseau, la Synchro. Les réglages sont partagés par toutes ces pages
// (store.ts) et enregistrés d'un coup.
import { Suspense, lazy, useEffect, useState } from 'react';
import { Activity, ArrowDownToLine, ArrowUpFromLine, Cable, Clock, EthernetPort, Gauge, ListChecks, MonitorPlay, MonitorUp, Network as NetIcon, Pencil, RefreshCw, Trash2, Waves } from 'lucide-react';
import { Dot, Dropdown, Empty, Field, FieldGrid, Modal, NumberField, Section, Segmented, Switch, Was, confirmDialog, t, tn, toast, type DropOption, Table, formatNumber } from '@strata/ui';
import { api, movedTo } from '../../api';
import { friendly } from '../../errors';
import { useHardware } from './common';
import { BigMeter, State } from './bits';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';
import { TagInput } from '../TagInput';
import { InputsCard, OutputsCard, Preview, sdiCounts, sdiName, type InputStatus, type OutputStatus } from './Inputs';
import { DestUse, useDestsPoll, type SourceChoice } from './Dest';
import { askFlow } from '../flowAsk';
import { Band, Bands, Lane, LaneAddr } from '../FlowBand';
import { Plugins } from '../FlowCard';
import { usePoll } from '../../poll';
import { useRememberedTab } from '../../remember';
import { FlowHead } from '../FlowHead';
import { CheckList, type Check } from './Clock';
import { featureOn, useFeatures } from '../Features';
// La carte en 3D (et three.js) n'est chargée que là où une carte SDI est dessinée.
const DeckLink3D = lazy(() => import('./Card3D').then((m) => ({ default: m.DeckLink3D })));
import { PTP_KVM, cardOf, editCard, useConnDirty, useHwMark, editHw, loadHw, switchHw, useSwitching, type DetectedCard, type Diagnosis, type Fn, type Capacity, type HwConfig, type Nic, type NmosStatus, type Snapshot, type Card } from './store';

function Rescan() {
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className="st-btn"
      disabled={busy}
      onClick={async () => {
        setBusy(true);
        await loadHw();
        setBusy(false);
      }}
    >
      <RefreshCw size={14} /> {t('Look again')}
    </button>
  );
}

// ---------- Cartes SDI ----------

/** Les modes des connecteurs (profils Desktop Video) : ce qu'ils veulent dire ici. */
function profileLabel(p: string, perPair: boolean): string {
  switch (p) {
    case '2dhd':
      return t('Independent');
    case '1dfd':
      return perPair ? t('In pairs') : t('1 pair');
    case '4dhd':
      return t('4 independent');
    case '2dfd':
      return t('2 pairs');
    case '1dhd':
      return t('1 connector');
    default:
      return p;
  }
}

/** Le mode des connecteurs d'une carte (profils Desktop Video) : chacun à part, ou par paires
 *  (une entrée et sa sortie). */
function DuplexChoice({ d }: { d: DetectedCard }) {
  const [busy, setBusy] = useState(false);
  if (d.profiles.length < 2 || !d.profile) return null;
  const perPair = !/8k/i.test(d.modelName);
  const order = ['4dhd', '2dhd', '1dhd', '2dfd', '1dfd'];
  const profiles = [...d.profiles].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  const several = (k: string) => profiles.filter((p) => p.endsWith(k)).length > 1;
  const label = (p: string) => {
    const pairs = p.endsWith('dfd');
    // Le nom court ; le détail seulement quand deux modes du même genre existent (8K Pro).
    return several(pairs ? 'dfd' : 'dhd') ? profileLabel(p, perPair) : pairs ? t('In pairs') : t('Independent');
  };
  return (
    <Segmented<string>
      className={profiles.length > 3 ? 'core-seg-full core-seg-grid' : 'core-seg-full'}
      value={d.profile}
      options={profiles.map((p) => ({ value: p, label: label(p), disabled: busy }))}
      onChange={async (p) => {
        if (p === d.profile || busy) return;
        const ok = await confirmDialog({
          title: t('Change the connector mode?'),
          message: t('The captures of this card stop for a few seconds. In pairs, each pair is one input and its output (loop-through, or fill and key): the second connector of a pair can no longer be an input.'),
          confirm: t('Change'),
        });
        if (!ok) return;
        setBusy(true);
        try {
          await api('POST', '/api/hardware/decklink/profile', { card: d.id, profile: p });
          await loadHw();
        } catch (e) {
          toast(friendly(e), 'error');
        }
        setBusy(false);
      }}
    />
  );
}

/** Le débit du lien SDI qu'un format demande. */
function linkOf(fmt?: string | null): string {
  const m = /^(\d{3,4})([pi])(\d+(?:\.\d+)?)/i.exec(fmt ?? '');
  if (!m) return fmt ? 'SD' : '—';
  const h = Number(m[1]);
  const fps = Number(m[3]);
  const prog = m[2].toLowerCase() === 'p';
  if (h >= 2160) return prog && fps > 30 ? '12G' : '6G';
  if (h >= 1080) return prog && fps > 30 ? '3G' : 'HD';
  return h >= 720 ? 'HD' : 'SD';
}

/** Un connecteur en bandeau : son image, son état, qui s'en sert, son rôle (donné par son signal)
 *  et son format. */
function PortBand({ d, i, k, ins, outs, sources, onSel }: { d: DetectedCard; i: number; k: { function: Fn; off?: boolean }; ins?: InputStatus[]; outs?: OutputStatus[]; sources: SourceChoice[]; onSel: () => void }) {
  const enc = encodeURIComponent;
  const n = i + 1;
  const input = k.function === 'input';
  const st = input ? ins?.find((x) => x.card === d.id && x.connector === n) : undefined;
  const o = input ? undefined : outs?.find((x) => x.card === d.id && x.connector === n);
  const cut = !input && !!k.off;
  const live = !!st && st.state === 'capturing' && st.signal !== false && st.frames > 0;
  const dirty = useConnDirty(d.id, n);
  const fmt = input ? (st?.format ?? d.signalFormats?.[i] ?? null) : (o?.format ?? null);
  let tone: 'ok' | 'warn' | 'bad' | undefined;
  let state: string;
  if (input) {
    if (st?.state === 'error') [tone, state] = ['bad', t('Error')];
    else if (st?.state === 'off') state = t('Cut');
    else if (st?.signal === false) [tone, state] = ['warn', t('No signal')];
    else if (live || d.signals?.[i]) [tone, state] = ['ok', t('Signal')];
    else state = t('Waiting for a signal');
  } else if (cut) state = t('Cut');
  else if (o?.playout?.state === 'error') [tone, state] = ['bad', t('Error')];
  else if (o?.sending) [tone, state] = ['ok', t('Sending')];
  else state = d.paired?.[i] ? t('Output of its pair') : t('Nothing sent');
  const pic = input ? (
    <Preview src={`/api/hardware/inputs/${enc(d.id)}/${n}/preview.jpg`} on={live} empty="" />
  ) : (
    <Preview src={`/api/hardware/outputs/${enc(d.id)}/${n}/preview.jpg`} on={!!o?.sending} empty="" />
  );
  const readers = (st?.readers ?? []).map((r) => ({ id: r.app, name: r.name || r.app || t('a program') }));
  return (
    <Band
      dirty={dirty}
      src={input ? `sdi/${d.id}/${n}` : undefined}
      dest={input ? undefined : `sdi:${d.id}/${n}`}
      pic={pic}
      name={`SDI ${n}`}
      from={d.modelName}
      tone={tone}
      state={state}
      use={input ? <Plugins list={readers} none="—" /> : <DestUse id={`sdi:${d.id}/${n}`} sources={sources} />}
      on={!cut && st?.state !== 'off'}
      lanes={
        <Lane
          title={
            <>
              {input ? <ArrowDownToLine size={12} /> : <ArrowUpFromLine size={12} />}
              {input ? t('Input') : t('Output')}
            </>
          }
          what={fmt ?? '—'}
        >
          <LaneAddr tone={tone === 'ok' ? 'ok' : undefined}>{fmt ? `${linkOf(fmt)}-SDI` : '—'}</LaneAddr>
        </Lane>
      }
      onOpen={onSel}
      onEdit={() => {
        onSel();
        askFlow(input ? { filter: 'sdi', side: 'in', id: `${d.id}/${n}` } : { filter: 'sdi', side: 'out', id: `sdi:${d.id}/${n}` });
      }}
    />
  );
}

interface RefState {
  hasReference: boolean;
  locked?: boolean | null;
  kind?: 'blackBurst' | 'triLevel' | null;
  format?: string | null;
  since?: number | null;
  losses: number;
  genlock: boolean;
}

function since(ms?: number | null): string {
  if (!ms) return '—';
  const d = new Date(ms);
  const mins = Math.max(0, Math.floor((Date.now() - ms) / 60000));
  const hm = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  return mins < 60 ? `${hm} (${mins} min)` : `${hm} (${Math.floor(mins / 60)} h ${String(mins % 60).padStart(2, '0')})`;
}

/** La référence de la carte, en texte : son signal, son état, depuis quand, ses pertes ; la synchro
 *  des sorties et leur décalage ; le mode des connecteurs, quand la carte en a plusieurs. */
function RefText({ d, c, reference }: { d: DetectedCard; c: Card; reference: boolean }) {
  const r = usePoll<RefState>(reference ? `/api/hardware/sdi/${encodeURIComponent(d.id)}/reference` : null, 1000);
  const present = r?.locked === true;
  const kind = r?.kind === 'triLevel' ? 'Tri-level' : r?.kind === 'blackBurst' ? 'Black burst' : '';
  const mk = useHwMark();
  const lockWas = mk(['cards', { id: d.id }, 'genlock'], (v) => (v ? t('Locked to REF') : t('Internal clock')));
  const offWas = mk(['cards', { id: d.id }, 'genlockOffset']);
  return (
    <div className="sd-ref">
      <div className="sd-ref-h">
        <Clock size={15} />
        <b>{t('Reference')}</b>
      </div>
      <div className="sd-kv">
        {reference && (
          <>
            <span>{t('REF signal')}</span>
            <span>
              <Dot tone={r ? (present ? 'ok' : 'warn') : undefined} />
              {r ? (present ? [kind, r.format].filter(Boolean).join(' · ') || t('Present') : t('absent')) : '—'}
            </span>
            <span>{t('State')}</span>
            <span>{r ? (present ? t('Locked') : t('Absent')) : '—'}</span>
            <span>{t('Since')}</span>
            <span className="st-num">{since(r?.since)}</span>
            <span>{t('Losses of lock')}</span>
            <span className="st-num">{r ? t('{n} in 24 h', { n: r.losses }) : '—'}</span>
          </>
        )}
        <span>{t('Outputs')}</span>
        <span>
          <Segmented<'internal' | 'genlock'>
            value={c.genlock ? 'genlock' : 'internal'}
            options={[
              { value: 'genlock', label: t('Locked to REF'), disabled: !reference },
              { value: 'internal', label: t('Internal clock') },
            ]}
            onChange={(v) => editCard(d, (x) => void (x.genlock = v === 'genlock'))}
          />
          {lockWas && <Was {...lockWas} />}
        </span>
        {c.genlock && (
          <>
            <span>{t('Offset')}</span>
            <span className="core-sdi-offset">
              <NumberField value={c.genlockOffset} min={-1485000} max={1485000} onChange={(v) => editCard(d, (x) => void (x.genlockOffset = Math.round(v)))} />
              <small className="st-muted">{t('pixels')}</small>
              {offWas && <Was {...offWas} />}
            </span>
          </>
        )}
        {d.profiles.length > 1 && d.profile && (
          <>
            <span>{t('Connectors')}</span>
            <span>
              <DuplexChoice d={d} />
            </span>
          </>
        )}
      </div>
    </div>
  );
}

/** Une carte : sa 3D et sa référence, puis un bandeau par connecteur. */
function SdiCard({ d, snap, draft }: { d: DetectedCard; snap: Snapshot; draft: HwConfig }) {
  const [sel, setSel] = useState<number | null>(null);
  const ins = usePoll<{ inputs: InputStatus[] }>('/api/hardware/inputs', 2000);
  const outs = usePoll<{ outputs: OutputStatus[]; sources?: SourceChoice[] }>('/api/hardware/outputs', 2000);
  useDestsPoll();
  const c = cardOf(draft, d);
  const m = snap.models.find((x) => x.name.toLowerCase() === d.modelName.toLowerCase());
  const order = m && m.order.length === d.connectors ? m.order : Array.from({ length: d.connectors }, (_, i) => i + 1);
  const jack = m?.jack ?? (d.connectors > 4 ? 'din' : 'bnc');
  const reference = m?.reference ?? d.hasReference;
  return (
    <>
      <section className="st-card">
        <div className="st-card-body">
          <div className="sd-top">
            <div className="core-sdi-3d">
              <Suspense fallback={<div className="core-hw-card3d" style={{ aspectRatio: '1.6' }} />}>
                <DeckLink3D model={d.modelName} jack={jack} order={order} reference={reference} sel={sel} onPick={setSel} />
              </Suspense>
            </div>
            <RefText d={d} c={c} reference={reference} />
          </div>
        </div>
      </section>
      <Bands>
        {c.connectors.map((k, i) => (
          <PortBand key={i} d={d} i={i} k={k} ins={ins?.inputs} outs={outs?.outputs} sources={outs?.sources ?? []} onSel={() => setSel(i)} />
        ))}
      </Bands>
      <InputsCard cfg={draft} bare />
      <OutputsCard cfg={draft} bare />
    </>
  );
}

/** Flux › SDI › Réglages : la carte choisie (un onglet du bas par carte, gardé par utilisateur),
 *  les cartes qui ne sont plus vues, le bilan des REF, et les images répétées ou sautées des
 *  sorties (s'il y en a). */
function SdiSettings({ snap, draft, absent, diag }: { snap: Snapshot; draft: HwConfig; absent: Card[]; diag: ReturnType<typeof diagnosisOf> }) {
  const cards = snap.decklink.cards;
  const ids = cards.map((c) => c.id);
  const [cur, setCur] = useRememberedTab<string>('sdi.card', ids[0] ?? '', ids);
  const clock = usePoll<{ checks: Check[] }>('/api/hardware/clock', 2000);
  const outs = usePoll<{ outputs: OutputStatus[] }>('/api/hardware/outputs', 2000);
  const d = cards.find((c) => c.id === cur) ?? cards[0];
  const refChecks = (clock?.checks ?? []).filter((x) => x.code.startsWith('ref'));
  const worst = refChecks.some((c) => c.level === 'bad') ? 'bad' : refChecks.some((c) => c.level === 'warn') ? 'warn' : 'ok';
  const slipped = (outs?.outputs ?? []).filter((o) => o.playout?.repeats || o.playout?.drops);
  const nameOf = (o: OutputStatus) => {
    const c = draft.cards.find((x) => x.id === o.card);
    return c?.connectors[o.connector - 1]?.name || sdiName(c?.name || c?.modelName, o.connector);
  };
  const dl = snap.decklink;
  return (
    <>
      <PageHero
        icon={<MonitorPlay size={26} />}
        title={t('Video cards')}
        actions={cards.length === 0 ? <Rescan /> : undefined}
        tabs={
          cards.length > 1 && d
            ? cards.map((c) => {
                const k = cardOf(draft, c);
                // Une carte calée sur une REF qu'elle ne voit pas : sa pastille le dit.
                const warn = k.genlock && c.hasReference && c.referenceLocked === false;
                return { id: c.id, label: <>{warn && <span className="st-dot warn" />}{k.name || c.modelName}</>, count: c.connectors };
              })
            : undefined
        }
        value={d?.id}
        onTab={(v) => setCur(v)}
        tabsLabel={t('SDI cards')}
      />
      {diag && <SdiDiagnosis diag={diag} />}
      {cards.length === 0
        ? !diag && (
            <div className="core-empty">
              <Empty icon={MonitorPlay} text={!dl.built ? t('DeckLink support is not built into this Core') : dl.driver ? t('No DeckLink card') : t('No DeckLink card: Blackmagic Desktop Video is not installed (the installer can set it up).')} />
            </div>
          )
        : d && <SdiCard key={d.id} d={d} snap={snap} draft={draft} />}
      {absent.map((c) => (
        <Tile
          key={c.id}
          icon={<MonitorPlay size={15} />}
          title={c.name || c.modelName}
          right={
            <button type="button" className="st-btn small danger" onClick={() => editHw((x) => void (x.cards = x.cards.filter((y) => y.id !== c.id)))}>
              <Trash2 size={13} /> {t('Forget')}
            </button>
          }
        >
          <State tone="warn">{t('Not seen any more')}</State>
        </Tile>
      ))}
      <Bento>
        <Tile
          icon={<Activity size={15} />}
          title={t('Reference (REF) of the SDI cards')}
          span={slipped.length ? 2 : 4}
          right={refChecks.length ? <State tone={worst}>{worst === 'ok' ? t('All good') : worst === 'warn' ? t('To look at') : t('To fix')}</State> : undefined}
        >
          {refChecks.length ? <CheckList checks={refChecks} /> : <p className="st-muted core-note">{t('No SDI card with a REF input.')}</p>}
        </Tile>
        {slipped.length > 0 && (
          <Tile icon={<MonitorUp size={15} />} title={t('Outputs')} span={2}>
            <Table className="core-ctbl dense">
              <thead>
                <tr>
                  <th>{t('Output')}</th>
                  <th className="r">{t('Repeated / dropped')}</th>
                </tr>
              </thead>
              <tbody>
                {slipped.map((o) => (
                  <tr key={`${o.card}/${o.connector}`}>
                    <td>{nameOf(o)}</td>
                    <td className="r st-num">{`${o.playout?.repeats ?? 0} / ${o.playout?.drops ?? 0}`}</td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </Tile>
        )}
      </Bento>
    </>
  );
}

/** SDI : `only` montre une partie seule (les entrées, les sorties, ou les réglages : les cartes et
 *  leurs connecteurs, la référence). */
export function SdiPage({ only, bare }: { only?: 'settings' | 'inputs' | 'outputs'; bare?: boolean } = {}) {
  const hw = useHardware();
  if (!hw) return null;
  const [snap, draft] = hw;
  const dl = snap.decklink;
  const absent = draft.cards.filter((c) => !dl.cards.some((d) => d.id === c.id));
  const diag = dl.built && !dl.fake && dl.diagnosis ? diagnosisOf(dl.diagnosis, dl.driver, dl.cards.length) : null;
  if (only === 'settings') return <SdiSettings snap={snap} draft={draft} absent={absent} diag={diag} />;
  if (bare) return only === 'outputs' ? <OutputsCard cfg={draft} bare /> : <InputsCard cfg={draft} bare />;
  return (
    <>
      {only === 'inputs' || only === 'outputs' ? (
        <FlowHead kind="sdi" tab={only === 'inputs' ? 'in' : 'out'} counts={sdiCounts(snap.config, dl.cards.map((c) => c.id))} />
      ) : (
        <PageHero icon={<MonitorPlay size={26} />} title="SDI" />
      )}
      {(!only || only === 'inputs') && <InputsCard cfg={draft} />}
      {(!only || only === 'outputs') && <OutputsCard cfg={draft} />}
    </>
  );
}

const FAQ = 'https://github.com/DamienP2/Strata-Core/blob/HEAD/docs/FAQ.md';

/** Ce qui empêche des cartes Blackmagic de se montrer, et les commandes pour y remédier. */
function diagnosisOf(d: Diagnosis, driver: boolean, cards: number): { title: string; text: string; cmds: string[]; faq: string } | null {
  const outdated = d.firmware.filter((f) => f.status !== 'OK');
  if (outdated.length > 0) {
    const models = [...new Set(outdated.map((f) => f.model || f.device))].join(', ');
    const first = outdated[0];
    return {
      title: t('Firmware to update: {models}', { models }),
      text: t('A DeckLink whose firmware is older than the driver stays hidden. Update it, then power the server off completely and back on: a restart is not enough, and in a VM it is the physical host that must be powered off.'),
      cmds: [
        `sudo BlackmagicFirmwareUpdater update ${first.index}`,
        ...(outdated.length > 1 ? [`sudo BlackmagicFirmwareUpdater status   # ${t('then update each index still in PLEASE_UPDATE')}`] : []),
      ],
      faq: '#firmware-à-mettre-à-jour-please_update',
    };
  }
  if (driver && !d.loaded && d.nodes > 0)
    return {
      title: t('Desktop Video was installed after the Core started'),
      text: t('The Core loads the Blackmagic library once, when it starts. Restart it to see the cards.'),
      cmds: ['sudo systemctl restart strata-core'],
      faq: '#le-pilote-est-installé-mais-le-core-ne-voit-rien',
    };
  if (d.pci > 0 && d.nodes === 0)
    return {
      title: tn(d.pci, '{n} Blackmagic card on the PCI bus, driver not loaded', '{n} Blackmagic cards on the PCI bus, driver not loaded'),
      text: driver
        ? t('The blackmagic_io module did not load. With Secure Boot on, enrol the MOK key at boot; after a kernel update, reinstall Desktop Video so its module is rebuilt.')
        : t('Install Blackmagic Desktop Video (the installer can set it up), then restart the Core.'),
      cmds: driver
        ? ['sudo modprobe blackmagic_io', 'sudo dmesg | grep -i blackmagic', 'mokutil --sb-state']
        : ['curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh | sudo bash'],
      faq: '#le-module-blackmagic_io-ne-se-charge-pas',
    };
  if (d.pci === 0 && d.nodes === 0 && cards === 0 && driver)
    return {
      title: t('No Blackmagic card on the PCI bus'),
      text: t('The server does not see the card. In a virtual machine, pass it through (PCI passthrough, all functions of the device); otherwise check its seating and power.'),
      cmds: ['lspci -d bdbd:'],
      faq: '#dans-une-vm-proxmox',
    };
  return null;
}

function SdiDiagnosis({ diag }: { diag: NonNullable<ReturnType<typeof diagnosisOf>> }) {
  return (
    <Tile
      icon={<MonitorPlay size={15} />}
      title={diag.title}
      right={
        <a className="st-btn small" href={FAQ + diag.faq} target="_blank" rel="noreferrer">
          {t('More in the FAQ')}
        </a>
      }
    >
      <p className="core-warn">{diag.text}</p>
      <pre className="core-pre">{diag.cmds.join('\n')}</pre>
    </Tile>
  );
}

// ---------- Réseau ----------

/** Les rôles d'une interface, par leur nom. */
function rolesOf(cfg: HwConfig, name: string): string[] {
  const n = cfg.network;
  const redundant = n.mediaMode !== 'separate';
  const out: string[] = [];
  if (n.media1 === name) out.push(redundant ? t('ST 2110 red') : t('ST 2110 A'));
  if (n.media2 === name) out.push(redundant ? t('ST 2110 blue') : t('ST 2110 B'));
  if (n.ptp === name) out.push('PTP');
  if (n.ndi === name) out.push('NDI');
  if (n.management === name) out.push(t('Management'));
  return out;
}

function speed(mb?: number | null) {
  if (!mb) return '—';
  return mb >= 1000 ? `${formatNumber(mb / 1000)} Gb/s` : `${mb} Mb/s`;
}

export function nicOptions(nics: Nic[]): DropOption<string>[] {
  return [{ value: '', label: t('None') }, ...nics.map((n) => ({ value: n.name, label: n.name, note: n.ipv4[0] ?? '' }))];
}

export type RoleKey = 'management' | 'ndi' | 'ptp' | 'media1' | 'media2';

/** Le nom d'un rôle. */
function roleLabel(cfg: HwConfig, k: RoleKey): string {
  const redundant = cfg.network.mediaMode !== 'separate';
  return { management: t('Management'), ptp: 'PTP', media1: redundant ? t('ST 2110 red') : t('ST 2110 A'), media2: redundant ? t('ST 2110 blue') : t('ST 2110 B'), ndi: 'NDI' }[k];
}

/** Le lien d'un port ; en DPDK, le noyau ne le voit plus : « DPDK », neutre (jamais « Pas de lien »). */
export function LinkState({ n }: { n: Nic }) {
  if (n.dpdk) return <State>DPDK</State>;
  return <State tone={n.up ? 'ok' : n.up === false ? 'bad' : undefined}>{n.up === false ? t('No link') : speed(n.speed)}</State>;
}

/** L'état d'un port : son lien et sa vitesse, son adresse dessous ; ce qui manque à MTL, s'il manque. */
function NicState({ n, error }: { n: Nic; error?: string | null }) {
  return (
    <span className="core-nic-state">
      {error ? <State tone="bad">{friendly(error)}</State> : <LinkState n={n} />}
      <span className="st-muted st-mono">{n.ipv4[0] ?? t('no address')}</span>
    </span>
  );
}

/** Les rôles des ports `keys` : une colonne par rôle, le port choisi dans une liste, son état
 *  dessous. Le PTP en DPDK sur un port média : tenu par MTL (`ptpLocked` : calé), sauf sur une VF ;
 *  dans une VM, il peut venir de l'hôte (`kvm` : son horloge, ptp_kvm). */
export function RolesCard({
  nics,
  cfg,
  keys,
  ptpLocked,
  media: mediaPorts,
  kvm,
}: {
  nics: Nic[];
  cfg: HwConfig;
  keys: RoleKey[];
  ptpLocked?: boolean;
  media?: Snapshot['media'];
  kvm?: string | null;
}) {
  const n = cfg.network as Record<RoleKey, string>;
  const dpdk = cfg.network.mediaIo === 'dpdk';
  const media = [cfg.network.media1, cfg.network.media2].filter(Boolean);
  const usable = nics.filter((x) => x.kind !== 'virtual' || x.ipv4.length > 0);
  const options = (k: RoleKey, current: string): DropOption<string>[] => {
    const real = current === PTP_KVM ? '' : current;
    let list = usable.some((x) => x.name === real) || !real ? usable : [...usable, { name: real, ipv4: [], onboard: false } as Nic];
    // Une VF en DPDK ne tient pas le PTP.
    if (k === 'ptp') list = list.filter((x) => x.name === real || !(x.vf && dpdk && media.includes(x.name)));
    const host = k === 'ptp' && (kvm || current === PTP_KVM) ? [{ value: PTP_KVM, label: t('Host (ptp_kvm)'), note: kvm ?? '' }] : [];
    return [
      { value: '', label: t('None') },
      ...host,
      ...list.map((x) => ({
        value: x.name,
        label: x.name,
        note:
          k === 'ptp'
            ? dpdk && media.includes(x.name)
              ? 'MTL (DPDK)'
              : [x.model ?? '', x.phc ? `/dev/${x.phc}` : t('no hardware clock: less precise')].filter(Boolean).join(' · ')
            : [x.model ?? (x.onboard ? t('motherboard') : x.kind === 'virtual' ? t('virtual') : ''), x.ipv4[0], x.speed ? speed(x.speed) : ''].filter(Boolean).join(' · '),
      })),
    ];
  };
  const set = (k: RoleKey, v: string) =>
    editHw((x) => {
      const m = x.network as Record<RoleKey, string>;
      m[k] = v;
      // Les deux ports média sont deux interfaces différentes.
      if (v && k === 'media1' && m.media2 === v) m.media2 = '';
      if (v && k === 'media2' && m.media1 === v) m.media1 = '';
    });
  const mk = useHwMark();
  return (
    <Tile icon={<NetIcon size={15} />} title={t('Roles of the ports')} span={4}>
      <div className="core-roles">
        {keys.map((k) => {
          const name = n[k] ?? '';
          const nic = nics.find((x) => x.name === name);
          const host = k === 'ptp' && name === PTP_KVM;
          const mtl = k === 'ptp' && dpdk && media.includes(name) && !nic?.vf;
          const port = dpdk && media.includes(name) ? mediaPorts?.ports.find((p) => p.iface === name) : undefined;
          return (
            <div key={k} className="core-role">
              <Field label={roleLabel(cfg, k)} changed={mk(['network', k])}>
                <Dropdown value={name} options={options(k, name)} onChange={(v) => set(k, v)} />
              </Field>
              {!name ? (
                <State tone={k === 'management' ? 'warn' : undefined}>{t('Not given')}</State>
              ) : host ? (
                <span className="core-nic-state">
                  {kvm ? <State tone={ptpLocked ? 'ok' : 'warn'}>{t('Host (ptp_kvm)')}</State> : <State tone="bad">{t('ptp_kvm missing')}</State>}
                  <span className="st-muted st-mono">{kvm ?? '—'}</span>
                </span>
              ) : mtl ? (
                <span className="core-nic-state">
                  {port?.error ? <State tone="bad">{friendly(port.error)}</State> : <State tone={ptpLocked ? 'ok' : 'warn'}>MTL (DPDK)</State>}
                  <span className="st-muted st-mono">{port?.address ?? nic?.ipv4[0] ?? t('no address')}</span>
                </span>
              ) : nic ? (
                <NicState n={nic} error={port?.error} />
              ) : port ? (
                <span className="core-nic-state">
                  {port.error ? <State tone="bad">{friendly(port.error)}</State> : <State>DPDK</State>}
                  <span className="st-muted st-mono">{port.address ?? t('no address')}</span>
                </span>
              ) : (
                <State tone="bad">{t('Not on this server')}</State>
              )}
              {k === 'ptp' && !mtl && nic && !nic.phc && <span className="st-muted core-role-note">{t('no hardware clock: less precise')}</span>}
            </div>
          );
        })}
      </div>
    </Tile>
  );
}

/** Toutes les interfaces, rangées par carte : cartes ajoutées, carte mère, Wi-Fi, virtuelles (celles
 *  sans adresse ni rôle sont seulement comptées). */
/** Les adresses réglées par Strata, et un changement à confirmer. */
interface IfaceIp {
  name: string;
  mode: 'static' | 'dhcp';
  addresses: string[];
  gateway?: string | null;
  dns: string[];
  mtu?: number | null;
}
interface IpState {
  interfaces: IfaceIp[];
  pendingUntil: number | null;
  reverted: boolean;
  error: string | null;
  defaultRoute: string | null;
}

/** Un changement d'adresse à garder ou défaire, avant le retour arrière automatique. */
function PendingIp({ ip }: { ip: IpState }) {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(id);
  }, []);
  if (!ip.pendingUntil) return null;
  const left = Math.max(0, Math.round(ip.pendingUntil - now));
  const act = async (what: 'confirm' | 'revert') => {
    try {
      await api('POST', `/api/hardware/ip/${what}`);
      toast(what === 'confirm' ? t('Network settings kept') : t('Previous network settings restored'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <div className="core-pending">
      <span>
        <strong>{t('New network settings to confirm')}</strong> {t('Without confirmation, the previous ones come back in {time}.', { time: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}` })}
      </span>
      <span className="st-spacer" />
      <button type="button" className="st-btn small" onClick={() => void act('revert')}>
        {t('Go back now')}
      </button>
      <button type="button" className="st-btn small primary" onClick={() => void act('confirm')}>
        {t('Keep')}
      </button>
    </div>
  );
}

/** Les adresses d'une interface : celles du système (Ubuntu), DHCP, ou fixes. */
function IpModal({ nic, current, onClose }: { nic: Nic; current?: IfaceIp; onClose: () => void }) {
  const [mode, setMode] = useState<'system' | 'dhcp' | 'static'>(current?.mode ?? 'system');
  const [addresses, setAddresses] = useState((current?.addresses ?? (nic.ipv4.length ? nic.ipv4 : [])).join(', '));
  const [gateway, setGateway] = useState(current?.gateway ?? '');
  const [dns, setDns] = useState((current?.dns ?? []).join(', '));
  const [mtu, setMtu] = useState(current?.mtu ? String(current.mtu) : '');
  const [busy, setBusy] = useState(false);
  const list = (s: string) => s.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean);
  const save = async () => {
    setBusy(true);
    try {
      const r = await api<{ guard: boolean; movedTo?: string | null }>('PUT', `/api/hardware/ip/${encodeURIComponent(nic.name)}`, {
        mode,
        addresses: list(addresses),
        gateway: gateway.trim() || null,
        dns: list(dns),
        mtu: mtu.trim() ? Number(mtu) : null,
      });
      onClose();
      if (r.movedTo) {
        movedTo(`${location.protocol}//${r.movedTo}${location.port ? `:${location.port}` : ''}/reglages/reseau`);
      } else {
        if (r.guard) toast(t('Applied: confirm it within 2 minutes, or the previous settings come back'));
      }
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('Addresses of {name}', { name: nic.name })}
      icon={<NetIcon size={16} />}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy}>
            {t('Apply')}
          </button>
        </>
      }
    >
      <Field label={t('Addresses')} group>
        <Segmented<'system' | 'dhcp' | 'static'>
          value={mode}
          onChange={setMode}
          options={[
            { value: 'system', label: t('As set by Ubuntu') },
            { value: 'dhcp', label: 'DHCP' },
            { value: 'static', label: t('Fixed') },
          ]}
        />
      </Field>
      {mode === 'static' && (
        <FieldGrid two>
          <Field label={t('Address and prefix')}>
            <input className="st-mono" value={addresses} placeholder="10.0.0.2/24" onChange={(e) => setAddresses(e.target.value)} />
          </Field>
          <Field label={t('Gateway')}>
            <input className="st-mono" value={gateway} placeholder={t('none')} onChange={(e) => setGateway(e.target.value)} />
          </Field>
        </FieldGrid>
      )}
      {mode !== 'system' && (
        <FieldGrid two>
          <Field label={t('DNS servers')}>
            <input className="st-mono" value={dns} placeholder="10.0.0.53" onChange={(e) => setDns(e.target.value)} />
          </Field>
          <Field label="MTU">
            <input className="st-mono" value={mtu} placeholder="1500 / 9000" onChange={(e) => setMtu(e.target.value.replace(/[^0-9]/g, ''))} />
          </Field>
        </FieldGrid>
      )}
      <p className="st-muted core-note">
        {mode === 'system'
          ? t('The interface goes back to the settings of Ubuntu (netplan).')
          : t('If this is the interface you reach the server through, the change must be confirmed within 2 minutes; otherwise the previous settings come back by themselves.')}
      </p>
    </Modal>
  );
}

function InterfacesCard({ nics, cfg, ip }: { nics: Nic[]; cfg: HwConfig; ip: IpState | null }) {
  const [editing, setEditing] = useState<Nic | null>(null);
  const groups: { title: string; note?: string; list: Nic[] }[] = [];
  const cards = new Map<string, Nic[]>();
  const board: Nic[] = [];
  const wifi: Nic[] = [];
  const virt: Nic[] = [];
  for (const x of nics) {
    if (x.kind === 'virtual') virt.push(x);
    else if (x.kind === 'wifi') wifi.push(x);
    else if (x.pci && !x.onboard) cards.set(x.pci, [...(cards.get(x.pci) ?? []), x]);
    else board.push(x);
  }
  for (const [pci, ports] of cards) groups.push({ title: ports[0].model ?? t('Network card'), note: pci, list: ports.sort((a, b) => (a.port ?? 0) - (b.port ?? 0)) });
  if (board.length) groups.push({ title: t('Motherboard'), list: board });
  if (wifi.length) groups.push({ title: 'Wi-Fi', list: wifi });
  const shown = virt.filter((x) => x.ipv4.length > 0 || rolesOf(cfg, x.name).length > 0);
  if (shown.length) groups.push({ title: t('Virtual'), list: shown });
  const count = groups.reduce((k, g) => k + g.list.length, 0);
  return (
    <Tile icon={<EthernetPort size={15} />} title={t('Interfaces')} span={4} right={<span className="st-badge">{count}</span>}>
      <Table className="core-ctbl">
        <thead>
          <tr>
            <th>{t('Interface')}</th>
            <th>{t('Address')}</th>
            <th>{t('Link')}</th>
            <th>MTU</th>
            <th>{t('Roles')}</th>
            <th className="r" />
          </tr>
        </thead>
        <tbody>
          {groups.map((g) => [
            <tr key={`g-${g.title}-${g.note ?? ''}`} className="grp">
              <td colSpan={6}>
                {g.title} {g.note && <span className="st-mono">{g.note}</span>}
              </td>
            </tr>,
            ...g.list.map((x) => (
              <tr key={x.name}>
                <td>
                  <strong className="st-mono">{x.name}</strong>
                  {x.connector === 'sfp' && <span className="st-muted"> · SFP</span>}
                </td>
                <td>
                  <span className="st-mono">{x.ipv4.join(', ') || <span className="st-muted">—</span>}</span>{' '}
                  {(() => {
                    const set = ip?.interfaces.find((i) => i.name === x.name);
                    return set ? <span className="st-badge">{set.mode === 'dhcp' ? 'DHCP' : t('fixed')}</span> : null;
                  })()}
                </td>
                <td>
                  <LinkState n={x} />
                </td>
                <td className="st-mono st-muted">{x.mtu ?? '—'}</td>
                <td>
                  <span className="core-chips">
                    {rolesOf(cfg, x.name).map((r) => (
                      <span key={r} className="st-badge core-crole">
                        {r}
                      </span>
                    ))}
                  </span>
                </td>
                <td className="r">
                  {x.kind !== 'virtual' && (
                    <button type="button" className="st-icon-btn ghost" data-tip={t('Addresses')} aria-label={t('Addresses')} onClick={() => setEditing(x)}>
                      <Pencil size={14} />
                    </button>
                  )}
                </td>
              </tr>
            )),
          ])}
        </tbody>
      </Table>
      {ip?.error && <p className="core-warn">{friendly(ip.error)}</p>}
      {editing && <IpModal nic={editing} current={ip?.interfaces.find((i) => i.name === editing.name)} onClose={() => setEditing(null)} />}
    </Tile>
  );
}

/** Un débit en Mb/s, lisible. */
function rate(mbps: number): string {
  return mbps >= 1000 ? `${formatNumber(mbps / 1000, undefined, 1)} Gb/s` : `${Math.round(mbps)} Mb/s`;
}

/** La charge d'un port média : reçu et envoyé (part du lien), la place restante au format maison. */
function PortLoadTile({ p, cap, span = 1 }: { p: Capacity['ports'][number]; cap: Capacity; span?: number }) {
  const q = p.queues;
  const margin = Math.round(cap.headroom * 100);
  const house = cap.formats.find((f) => f.name === cap.house) ?? cap.formats[0];
  const gauge = (dir: 'rx' | 'tx') => {
    // En DPDK, rien tant que MTL n'est pas ouvert (le noyau n'a plus le port).
    const used = p.shown === undefined ? p.used[dir] : (p.shown?.[dir] ?? null);
    const pct = used != null && p.speed ? (used / p.speed) * 100 : null;
    return (
      <BigMeter
        label={dir === 'rx' ? t('Received') : t('Sent')}
        value={used != null ? rate(used) : '—'}
        right={pct != null ? `${Math.round(pct)} %` : undefined}
        pct={pct}
        tone={pct == null ? undefined : pct >= margin ? 'bad' : pct >= margin - 10 ? 'warn' : undefined}
        title={p.measured ? t('Measured {m} · planned {p}', { m: rate(p.measured[dir]), p: rate(p.planned[dir]) }) : t('Planned {p}', { p: rate(p.planned[dir]) })}
      />
    );
  };
  return (
    <Tile
      icon={<Gauge size={15} />}
      title={t('Port {n}', { n: p.n === 2 ? 'B' : 'A' })}
      span={span}
      right={p.up === false ? <State tone="bad">{t('Down')}</State> : <span className="st-mono st-muted">{p.iface}</span>}
    >
      {gauge('rx')}
      {gauge('tx')}
      {p.dropped ? <State tone="warn">{tn(Math.round(p.dropped), '{n} packet dropped/s', '{n} packets dropped/s')}</State> : null}
      {house && house.rx != null && house.tx != null && (
        <div className="core-port-foot">
          <span className="st-muted">{house.name}</span>
          <span className="st-num">{t('{rx} received · {tx} sent', { rx: String(house.rx), tx: String(house.tx) })}</span>
        </div>
      )}
      {q?.open && (
        <div className="core-port-foot" title={q.card ? t('The card gives at most {rx} receive and {tx} send queues', { rx: String(q.card.rx), tx: String(q.card.tx) }) : undefined}>
          <span className="st-muted">{t('Card queues')}</span>
          <span className="core-port-queues st-num">
            <span>{t('{used}/{open} received · {left} more receivers', { used: String(q.needed.rx), open: String(q.open.rx), left: String(q.receiversLeft ?? 0) })}</span>
            <span>{t('{used}/{open} sent · {left} more senders', { used: String(q.needed.tx), open: String(q.open.tx), left: String(q.sendersLeft ?? 0) })}</span>
          </span>
        </div>
      )}
      {q?.restart && <State tone="warn">{t('Restart Strata Core to open more card queues')}</State>}
    </Tile>
  );
}

/** La place par format : combien de flux tiennent encore, reçus et envoyés. */
function RoomTile({ cap, span = 2 }: { cap: Capacity; span?: number }) {
  return (
    <Tile icon={<ListChecks size={15} />} title={t('Room by format')} span={span}>
      <Table className="core-ctbl dense">
        <thead>
          <tr>
            <th>{t('Format')}</th>
            <th>{t('Rate')}</th>
            <th className="r">{t('Still room to receive')}</th>
            <th className="r">{t('Still room to send')}</th>
          </tr>
        </thead>
        <tbody>
          {cap.formats.map((f) => (
            <tr key={f.name}>
              <td>{f.name}</td>
              <td className="st-num st-muted">{rate(f.mbps)}</td>
              <td className="r st-num">{f.rx ?? '—'}</td>
              <td className="r st-num">{f.tx ?? '—'}</td>
            </tr>
          ))}
        </tbody>
      </Table>
    </Tile>
  );
}

/** Les ports média du ST 2110 : lesquels, leur usage (2022-7 ou séparés), qui les tient (MTL). */
function MediaPortsTile({ draft, nics, media, span = 2 }: { draft: HwConfig; nics: Nic[]; media?: Snapshot['media']; span?: number }) {
  const r = draft.network;
  const redundant = r.mediaMode !== 'separate';
  const set = (k: keyof HwConfig['network'], v: string) => editHw((x) => void ((x.network as Record<string, string>)[k] = v));
  const io = r.mediaIo ?? 'off';
  const mk = useHwMark();
  // En DPDK, l'adresse est celle de l'interface (Interfaces) : montrée ici, pas réglée une seconde fois.
  const port = (name: string) => {
    const nic = nics.find((x) => x.name === name);
    const mp = io === 'dpdk' ? media?.ports.find((p) => p.iface === name) : undefined;
    return (
      <span className="core-port-name">
        <strong className="st-mono">{name || '—'}</strong>
        {mp?.error ? <State tone="bad">{friendly(mp.error)}</State> : nic && <LinkState n={nic} />}
        {mp?.address && <span className="st-muted st-mono">{mp.address}</span>}
      </span>
    );
  };
  return (
    <Tile icon={<Waves size={15} />} title={t('Media ports')} span={span}>
      <div className="core-fields">
        <Field label={t('Port {n}', { n: 'A' })}>{port(r.media1)}</Field>
        <Field label={t('Port {n}', { n: 'B' })}>{port(r.media2)}</Field>
      </div>
      <Field label={t('Use of the two ports')} group changed={mk(['network', 'mediaMode'], (v) => (v === 'separate' ? t('Two separate ports') : t('SMPTE 2022-7 (red + blue)')))}>
        <Segmented<'redundant' | 'separate'>
          className="core-seg-full"
          value={redundant ? 'redundant' : 'separate'}
          onChange={(v) => set('mediaMode', v)}
          options={[
            { value: 'redundant', label: t('SMPTE 2022-7 (red + blue)') },
            { value: 'separate', label: t('Two separate ports') },
          ]}
        />
      </Field>
      <Field label={t('Flows received and sent by the Core (MTL)')} group changed={mk(['network', 'mediaIo'], (v) => ({ kernel: t('Kernel'), afXdp: 'AF_XDP', dpdk: 'DPDK' })[String(v)] ?? t('No'))}>
        <Segmented<'off' | 'kernel' | 'afXdp' | 'dpdk'>
          className="core-seg-full"
          value={io}
          onChange={(v) => editHw((x) => void (x.network.mediaIo = v))}
          options={[
            { value: 'off', label: t('No') },
            { value: 'kernel', label: t('Kernel') },
            { value: 'afXdp', label: 'AF_XDP' },
            { value: 'dpdk', label: 'DPDK' },
          ]}
        />
      </Field>
      {io === 'dpdk' && (media?.safe || media?.safeOpen) && <SafeMode noted={!!media.safe} />}
      {media?.problem && !media.active && io !== 'off' && <p className="core-warn">{friendly(media.problem)}</p>}
    </Tile>
  );
}

/** Le mode sûr de MTL (DPDK) : noté, on peut le quitter ; retiré, il reste jusqu'au redémarrage. */
function SafeMode({ noted }: { noted: boolean }) {
  const [busy, setBusy] = useState(false);
  const leave = async () => {
    if (!(await confirmDialog({ title: t('Leave safe mode?'), confirm: t('Retry without') }))) return;
    setBusy(true);
    try {
      await api('DELETE', '/api/hardware/mtl/safe');
      await loadHw();
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  return (
    <div className="core-line">
      <span>
        {t('Safe mode')}
        <span className="st-muted">{noted ? t('CPU pacing · {n} send queues', { n: '8' }) : t('Restart the Core')}</span>
      </span>
      {noted && (
        <button type="button" className="st-btn" disabled={busy} onClick={() => void leave()}>
          {t('Retry without')}
        </button>
      )}
    </div>
  );
}

/** NMOS : le Core annoncé en mDNS (sans registre) et branché par un contrôleur (Buttons…). */
function NmosTile({ draft, opts, status, span = 2 }: { draft: HwConfig; opts: DropOption<string>[]; status: NmosStatus | null; span?: number }) {
  const n = draft.nmos ?? { enabled: false, port: 3212, interface: '' };
  const set = (fn: (x: NonNullable<HwConfig['nmos']>) => void) =>
    editHw((x) => {
      x.nmos = { ...(x.nmos ?? { enabled: false, port: 3212, interface: '' }) };
      fn(x.nmos);
    });
  const busy = useSwitching('nmos');
  const mk = useHwMark();
  const state = !n.enabled ? undefined : status?.error ? <State tone="bad">{t('Error')}</State> : status?.running ? <State tone="ok">{t('Announced')}</State> : undefined;
  return (
    <Tile icon={<Cable size={15} />} title="NMOS (IS-04 · IS-05)" span={span} className="core-tile-top" right={state}>
      <Switch checked={n.enabled} disabled={busy} onChange={(v) => void switchHw('nmos', '', v, (x) => void (x.nmos = { ...(x.nmos ?? { port: 3212, interface: '' }), enabled: v }))} label={t('Announce the ST 2110 flows to an NMOS controller')} />
      {n.enabled && (
        <>
          {status?.error ? <p className="core-warn">{friendly(status.error)}</p> : status?.running && status.url ? <span className="st-mono st-muted">{status.url}</span> : null}
          <div className="core-nmos-row">
            <Field label={t('Interface')} group changed={mk(['nmos', 'interface'], (v) => String(v || t('Management interface')))}>
              <Dropdown value={n.interface} options={[{ value: '', label: t('Management interface') }, ...opts.filter((o) => o.value !== '')]} onChange={(v) => set((x) => void (x.interface = v))} />
            </Field>
            <Field label={t('Port')} changed={mk(['nmos', 'port'])}>
              <NumberField value={n.port} min={1} max={65535} onChange={(v) => set((x) => void (x.port = v))} />
            </Field>
          </div>
          <Field label={t('Allowed controllers')} changed={mk(['nmos', 'allowed'])}>
            <TagInput value={n.allowed ?? []} onChange={(v) => set((x) => void (x.allowed = v))} placeholder="10.10.0.0/24" />
          </Field>
          <Field label={t('Web pages allowed to connect')} changed={mk(['nmos', 'origins'])}>
            <TagInput value={n.origins ?? []} onChange={(v) => set((x) => void (x.origins = v))} placeholder="http://10.10.0.5:8080" />
          </Field>
        </>
      )}
    </Tile>
  );
}

/** Réseau › ST 2110 : les ports média et leur charge, NMOS, la place par format. */
export function St2110Settings({ snap, draft, cap, nmos }: { snap: Snapshot; draft: HwConfig; cap: Capacity | null; nmos: NmosStatus | null }) {
  const ports = cap?.ports ?? [];
  return (
    <Bento>
      <MediaPortsTile span={2} draft={draft} nics={snap.nics} media={snap.media} />
      {ports.map((p) => (
        <PortLoadTile key={p.iface} span={1} p={p} cap={cap!} />
      ))}
      <NmosTile span={2} draft={draft} opts={nicOptions(snap.nics)} status={nmos} />
      {cap && cap.formats.length > 0 && <RoomTile span={2} cap={cap} />}
    </Bento>
  );
}

/** Système › Réseau : le rôle de chaque carte réseau (gestion, 2110 A et B, PTP, NDI : le seul endroit
 *  où il se règle), les interfaces rangées par carte, puis le ST 2110 (usage des ports, MTL, charge,
 *  NMOS, place par format) et le NDI (découverte, nom de machine) si leurs fonctions sont là. */
export function NetworkPage() {
  const ip = usePoll<IpState>('/api/hardware/ip');
  const hw = useHardware();
  const features = useFeatures((x) => x.list);
  const st2110 = featureOn(features, 'st2110');
  const ndi = featureOn(features, 'ndi');
  const cap = usePoll<Capacity>(st2110 ? '/api/hardware/ports' : null, 5000);
  const nmos = usePoll<NmosStatus>(st2110 ? '/api/hardware/nmos' : null, 5000);
  const clock = usePoll<{ ptp: { locked: boolean } }>('/api/hardware/clock', 5000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const keys: RoleKey[] = ['management', ...(st2110 ? (['media1', 'media2'] as const) : []), 'ptp', ...(ndi ? (['ndi'] as const) : [])];
  return (
    <>
      <PageHero icon={<EthernetPort size={26} />} title={t('Network')} actions={<Rescan />} />
      {ip && <PendingIp ip={ip} />}
      <div className="core-bento" id="roles">
        <RolesCard nics={snap.nics} cfg={draft} keys={keys} ptpLocked={!!clock?.ptp.locked} media={snap.media} kvm={snap.ptpKvm} />
        <InterfacesCard nics={snap.nics} cfg={draft} ip={ip} />
      </div>
      {st2110 && (
        <Section title="ST 2110">
          <St2110Settings snap={snap} draft={draft} cap={cap} nmos={nmos} />
        </Section>
      )}
      {ndi && (
        <Section title="NDI">
          <NdiNetwork />
        </Section>
      )}
    </>
  );
}

// ---------- NDI ----------

/** Les sources NDI du réseau, cherchées à l'ouverture puis toutes les 10 s, chacune avec son
 *  aperçu (reçu en basse qualité pendant qu'on regarde). */
export { NdiPage } from './Ndi';
import { NdiNetwork } from './Ndi';
export { ClockPage } from './Clock';
