// Le matériel : les cartes vidéo (SDI : entrées, sorties, réglages des cartes) ; Système › Réseau
// (Network.tsx) et la Synchro (Clock.tsx) passent par ici. Les réglages sont partagés par toutes ces
// pages (store.ts) et enregistrés d'un coup.
import { Suspense, lazy, useState } from 'react';
import { Activity, ArrowDownToLine, ArrowUpFromLine, Clock, MonitorPlay, MonitorUp, RefreshCw, Trash2 } from 'lucide-react';
import { Dot, Empty, NumberField, Segmented, Was, confirmDialog, t, tn, toast, Table } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { useHardware } from './common';
import { State } from './bits';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';
import { InputsCard, OutputsCard, Preview, sdiCounts, sdiName, type InputStatus, type OutputStatus } from './Inputs';
import { DestUse, useDestsPoll, type SourceChoice } from './Dest';
import { askFlow } from '../flowAsk';
import { Band, Bands, Lane, LaneAddr } from '../FlowBand';
import { Plugins } from '../FlowCard';
import { usePoll } from '../../poll';
import { useRememberedTab } from '../../remember';
import { FlowHead } from '../FlowHead';
import { CheckList, type Check } from './Clock';
// La carte en 3D (et three.js) n'est chargée que là où une carte SDI est dessinée.
const DeckLink3D = lazy(() => import('./Card3D').then((m) => ({ default: m.DeckLink3D })));
import { cardOf, editCard, useConnDirty, useHwMark, editHw, loadHw, type DetectedCard, type Diagnosis, type Fn, type HwConfig, type Snapshot, type Card } from './store';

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

// Les autres pages du matériel.
export { NdiPage } from './Ndi';
export { NetworkPage } from './Network';
export { ClockPage } from './Clock';
