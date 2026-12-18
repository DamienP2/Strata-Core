// Maquette : Flux › SDI avec un onglet « Réglages » après In et Out. In et Out sont la vraie page
// (SdiPage) ; Réglages réunit, tels qu'ils sont aujourd'hui, les blocs du SDI pris ailleurs : les cartes
// de Matériel › Cartes SDI (la carte en 3D, sa référence, le calage des sorties, le mode des
// connecteurs, le rôle de chaque connecteur, une carte qui n'est plus vue) et le bilan des REF de la
// Synchro ; s'y ajoutent, pour la surveillance, les images répétées ou sautées des sorties.
// Les vraies pages, sur un faux serveur (core-mock.ts) : la liste discrète en haut change la situation.
// Construite par docs/maquettes/build-sdi.mjs en un seul fichier : docs/maquettes/sdi.html.
import { APPS, clone, noteAt, picture, serve, useMockPath } from './core-mock';
import { Fragment, StrictMode, useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Activity, CheckCircle2, Info, MonitorUp, TriangleAlert, XCircle } from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { t } from '@strata/ui';
import { usePendingStore } from '../src/changes/store';
import { usePoll } from '../src/poll';
import { recall, remember } from '../src/remember';
import { Bento, Tile } from '../src/settings/Bento';
import { FLOW_KINDS, FlowHead } from '../src/settings/FlowHead';
import { SdiPage } from '../src/settings/hardware/Hardware';
import { sdiCounts, type OutputStatus } from '../src/settings/hardware/Inputs';
import { State } from '../src/settings/hardware/bits';
import { useHardware } from '../src/settings/hardware/common';
import { cardOf, loadHw, type Card, type DetectedCard, type HwConfig, type Model } from '../src/settings/hardware/store';
import { Shell } from './core-shell';

// L'onglet de plus, après In et Out.
FLOW_KINDS.sdi.tabs.push({ id: 'reglages', label: () => t('Settings') });

// ---------- Le faux serveur ----------
const MODELS: Model[] = [
  { name: 'DeckLink 8K Pro', legacy: '', jack: 'din', connectors: 4, order: [1, 2, 3, 4], reference: true, ports: ['both', 'both', 'both', 'both'] },
  { name: 'DeckLink Duo 2', legacy: '', jack: 'din', connectors: 4, order: [1, 2, 3, 4], reference: true, ports: ['both', 'both', 'both', 'both'] },
];
const D8K: DetectedCard = {
  id: 'dl0', modelName: 'DeckLink 8K Pro', legacyModel: '', connectors: 4, devices: [0, 1, 2, 3], ports: ['both', 'both', 'both', 'both'], hasReference: true, referenceLocked: true, referenceKind: 'blackBurst', referenceFormat: '625i50',
  profile: '4dhd', profiles: ['4dhd', '2dfd'], internalKeyer: true, externalKeyer: true, paired: [false, false, false, false], fullDuplex: false, signals: [true, true, null, null], signalFormats: ['1080i50', '1080i50', null, null],
};
const DUO: DetectedCard = {
  id: 'dl1', modelName: 'DeckLink Duo 2', legacyModel: '', connectors: 4, devices: [4, 5, 6, 7], ports: ['both', 'both', 'both', 'both'], hasReference: true, referenceLocked: true, referenceKind: 'blackBurst', referenceFormat: '625i50',
  profile: '2dfd', profiles: ['4dhd', '2dfd'], internalKeyer: true, externalKeyer: false, paired: [false, true, false, true], fullDuplex: true, signals: [true, null, null, null], signalFormats: ['1080i50', null, null, null],
};
const CARDS: Card[] = [
  { id: 'dl0', name: '', modelName: 'DeckLink 8K Pro', genlock: true, genlockOffset: 0, connectors: [{ name: 'CAM 4', function: 'input' }, { name: 'CAM 5', function: 'input' }, { name: 'PGM', function: 'output', plugin: 'livecut' }, { name: 'MV', function: 'output', plugin: 'multiview' }] },
  { id: 'dl1', name: '', modelName: 'DeckLink Duo 2', genlock: true, genlockOffset: 0, connectors: [{ name: 'SERVEUR', function: 'input' }, { name: '', function: 'output' }, { name: 'CLEAN', function: 'output', plugin: 'livecut' }, { name: '', function: 'output' }] },
];
const CONFIG: HwConfig = {
  cards: CARDS,
  network: { management: 'eno1', ndi: 'eno1', media1: '', media2: '', ptp: '', mediaMode: 'redundant', mediaIo: 'off' },
  ndi: { discovery: '', machine: '' },
  flows: [],
  ptp: { domain: 127, taiOffset: 37, transport: 'udpv4', delay: 'e2e', logAnnounce: -2, logSync: -3, logDelayReq: -3, announceTimeout: 3, timestamping: 'auto', minorVersion: 0 },
  clock: { source: 'ptp', ntpServers: [], house: { rate: '25', offset: 'local', fixedMinutes: 0, dropFrame: false, dailyJam: '00:00' } },
};

type Ref = 'ok' | 'lost' | 'rate';
interface World {
  id: string;
  label: string;
  refs: [Ref, Ref];
  /** La seconde carte n'est plus vue. */
  gone?: boolean;
}
const WORLDS: World[] = [
  { id: 'ok', label: 'Référence OK', refs: ['ok', 'ok'] },
  { id: 'lost', label: 'Référence perdue', refs: ['ok', 'lost'] },
  { id: 'rate', label: 'Mauvaise cadence', refs: ['rate', 'rate'] },
  { id: 'absent', label: 'Carte absente', refs: ['ok', 'ok'], gone: true },
];

const srv = { w: WORLDS[0], config: clone(CONFIG), cards: [clone(D8K), clone(DUO)], rev: 1, slips: {} as Record<string, { repeats: number; drops: number }>, start: Date.now() };

function startWorld(w: World) {
  srv.w = w;
  srv.config = clone(CONFIG);
  srv.cards = [clone(D8K), clone(DUO)].filter((_, i) => !(w.gone && i === 1));
  srv.cards.forEach((d, i) => {
    const r = w.refs[i];
    d.referenceLocked = r !== 'lost';
    if (r === 'lost') Object.assign(d, { referenceKind: null, referenceFormat: null });
    if (r === 'rate') Object.assign(d, { referenceKind: 'triLevel', referenceFormat: '1080i59.94' });
  });
  srv.rev++;
  srv.slips = {};
  srv.start = Date.now();
}
const refOf = (id: string): Ref => srv.w.refs[id === 'dl0' ? 0 : 1];

function snapshot() {
  return { config: clone(srv.config), revision: String(srv.rev), decklink: { built: true, driver: true, version: '14.2.1', fake: false, cards: clone(srv.cards) }, models: MODELS, nics: [], ndi: {} };
}

const conns = (fn: 'input' | 'output') =>
  srv.cards.flatMap((d) => {
    const c = srv.config.cards.find((x) => x.id === d.id);
    return (c?.connectors ?? []).map((k, i) => ({ d, k, n: i + 1, fn: d.paired[i] ? 'output' : k.function })).filter((x) => x.fn === fn);
  });

function inputs() {
  const s = (Date.now() - srv.start) / 1000;
  return {
    inputs: conns('input').map(({ d, n }) => {
      const sig = d.signalFormats?.[n - 1] ?? null;
      const r = refOf(d.id);
      return {
        card: d.id, connector: n, simulated: false, state: 'capturing', signal: !!sig, format: sig, fps: 25, frames: Math.round(s * 25), share: '',
        readers: sig ? [{ app: 'livecut', pid: 4012, name: 'LiveCut' }] : [],
        timing: r === 'ok' ? { synchronous: true, against: 'ref', phaseLines: 0, phaseUs: 0.4, driftPpm: 0.01, jitterUs: 38, skipped: 0 } : { synchronous: false, against: r === 'lost' ? 'card' : 'ref', driftPpm: r === 'lost' ? 3.8 : 1.2, jitterUs: 410, skipped: 0 },
      };
    }),
  };
}

function outputs(): { outputs: OutputStatus[]; sources: [] } {
  return {
    outputs: conns('output').map(({ d, k, n }) => {
      const id = `${d.id}/${n}`;
      const bad = refOf(d.id) !== 'ok' && !d.paired[n - 1];
      const sl = (srv.slips[id] ??= { repeats: bad ? 130 + n * 7 : 0, drops: bad && refOf(d.id) === 'rate' ? 110 + n * 5 : 0 });
      if (bad && Math.random() < 0.4) sl.repeats++;
      if (bad && refOf(d.id) === 'rate' && Math.random() < 0.3) sl.drops++;
      const sending = !!k.plugin;
      return {
        card: d.id, connector: n, sending, share: '', app: k.plugin ?? null, appName: APPS.find((x) => x.id === k.plugin)?.name ?? null, format: sending ? '1080i50' : null,
        playout: sending ? { state: 'playing', format: '1080i50', simulated: false, audio: true, repeats: sl.repeats, drops: sl.drops } : null,
      };
    }),
    sources: [],
  };
}

function reference(id: string) {
  const d = srv.cards.find((x) => x.id === id);
  const r = refOf(id);
  return {
    hasReference: true,
    locked: r !== 'lost',
    kind: d?.referenceKind ?? null,
    format: d?.referenceFormat ?? null,
    since: r === 'lost' ? Date.now() - 4 * 60000 : Date.now() - (3 * 3600 + 12 * 60) * 1000,
    losses: r === 'lost' ? 2 : 0,
    genlock: true,
  };
}

function checks() {
  return srv.cards.map((d) => {
    const card = d.modelName;
    const r = refOf(d.id);
    if (r === 'lost') return { code: 'refMissing', level: 'bad', params: { card } };
    if (r === 'rate') return { code: 'refMismatch', level: 'bad', params: { card, format: d.referenceFormat, output: 3, outputFormat: '1080i50' } };
    return { code: 'refLocked', level: 'ok', params: { card, format: `Black burst ${d.referenceFormat}` } };
  });
}

serve((method, url, body) => {
  const path = url.split('?')[0];
  if (path === '/api/hardware' && method === 'GET') return snapshot();
  if (path === '/api/hardware' && method === 'PUT') {
    srv.config = clone(body as HwConfig);
    srv.rev++;
    return {};
  }
  if (path === '/api/hardware/switch') return {};
  if (path === '/api/hardware/decklink/profile') {
    const b = body as { card: string; profile: string };
    const d = srv.cards.find((x) => x.id === b.card);
    if (d) {
      d.profile = b.profile;
      d.paired = d.connectors === 4 && b.profile === '2dfd' ? [false, true, false, true] : [false, false, false, false];
      d.fullDuplex = b.profile.endsWith('dfd');
    }
    return {};
  }
  if (path === '/api/hardware/inputs') return inputs();
  if (path === '/api/hardware/outputs') return outputs();
  const m = /^\/api\/hardware\/sdi\/([^/]+)\/reference$/.exec(path);
  if (m) return reference(decodeURIComponent(m[1]));
  if (path === '/api/hardware/clock') return { checks: checks() };
  if (path === '/api/sources')
    return { sources: conns('input').map(({ d, k, n }) => ({ key: `sdi/${d.id}/${n}`, label: '', name: k.name || `SDI ${n}`, kind: 'sdi', way: 'in', enabled: true, usedBy: ['livecut'] })) };
  if (path === '/api/destinations')
    return {
      destinations: conns('output').map(({ d, k, n }) => ({
        id: `sdi:${d.id}/${n}`, kind: 'sdi', name: k.name || `SDI ${n}`, plugin: k.plugin ?? '', channel: k.plugin ? (k.name || '').toLowerCase() : '', channelName: k.plugin ? k.name : '', source: '', enabled: true, audioOnly: false, used: !!k.plugin, fit: ['livecut', 'multiview'], preview: '', detail: '1080i50', tag: '', sending: !!k.plugin,
      })),
      plugins: APPS.map((x) => ({ ...x, feeds: true })),
      channels: [],
      sources: [],
    };
  return undefined;
});

const LOOK: Record<string, [number, string]> = { 'inputs/dl0/1': [205, 'CAM 4'], 'inputs/dl0/2': [280, 'CAM 5'], 'inputs/dl1/1': [140, 'SERVEUR'], 'outputs/dl0/3': [20, 'PGM'], 'outputs/dl0/4': [240, 'MV'], 'outputs/dl1/3': [190, 'CLEAN'] };
picture((p) => {
  const k = p.replace(/^\/api\/hardware\//, '').replace(/\/preview\.jpg$/, '');
  const h = LOOK[k];
  return h ? { hue: h[0], label: h[1] } : null;
});

// ---------- Le bilan des REF (Synchro, onglet Référence : CheckList) ----------
interface Check {
  code: string;
  level: 'ok' | 'info' | 'warn' | 'bad';
  params: Record<string, string | number | boolean | null>;
}
const CHECK_TEXT: Record<string, string> = {
  refMismatch: '{card}: the REF ({format}) cannot lock SDI {output} in {outputFormat} (another frame rate family)',
  refLocked: '{card}: REF locked ({format}), outputs genlocked',
  refMissing: '{card}: no REF, the outputs are not genlocked',
};
const checkText = (c: Check) => t(CHECK_TEXT[c.code] ?? c.code, Object.fromEntries(Object.entries(c.params).map(([k, v]) => [k, v == null ? '—' : String(v)])));
const LEVEL_ICON = { ok: CheckCircle2, info: Info, warn: TriangleAlert, bad: XCircle };

function CheckList({ checks }: { checks: Check[] }) {
  return (
    <div className="core-checks">
      {checks.map((c, i) => {
        const Icon = LEVEL_ICON[c.level];
        return (
          <div key={i} className={`core-check ${c.level}`}>
            <Icon size={15} />
            <span>{checkText(c)}</span>
          </div>
        );
      })}
    </div>
  );
}

// ---------- L'onglet Réglages ----------
function Reglages() {
  const hw = useHardware();
  // La carte montrée : celle que les cartes de Matériel › Cartes SDI retrouvent (`sdi.card`).
  const [cur, setCur] = useState(() => recall('sdi.card', ''));
  const clock = usePoll<{ checks: Check[] }>('/api/hardware/clock', 2000);
  const outs = usePoll<{ outputs: OutputStatus[] }>('/api/hardware/outputs', 2000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const counts = sdiCounts(snap.config, snap.decklink.cards.map((c) => c.id));
  const cards = snap.decklink.cards;
  const shown = cards.some((c) => c.id === cur) ? cur : cards[0]?.id;
  const refChecks = (clock?.checks ?? []).filter((x) => x.code.startsWith('ref'));
  const worst = refChecks.some((c) => c.level === 'bad') ? 'bad' : refChecks.some((c) => c.level === 'warn') ? 'warn' : 'ok';
  const slipped = (outs?.outputs ?? []).filter((o) => o.playout?.repeats || o.playout?.drops);
  const nameOf = (o: OutputStatus) => {
    const c = draft.cards.find((x) => x.id === o.card);
    return [c?.connectors[o.connector - 1]?.name || `SDI ${o.connector}`, c?.name || c?.modelName].filter(Boolean).join(' · ');
  };
  return (
    <>
      <FlowHead kind="sdi" tab="reglages" counts={counts} />
      <div className="mq-cards" key={shown}>
        <SdiPage only="cards" />
      </div>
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
            <table className="core-ctbl dense">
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
                    <td className="r st-mono">{`${o.playout?.repeats ?? 0} / ${o.playout?.drops ?? 0}`}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Tile>
        )}
      </Bento>
      {cards.length > 0 && (
        <nav className="core-bottom-tabs" aria-label={t('SDI cards')}>
          {cards.map((c) => {
            const k = cardOf(draft, c);
            const warn = k.genlock && c.hasReference && c.referenceLocked === false;
            return (
              <button
                key={c.id}
                type="button"
                className={shown === c.id ? 'on' : undefined}
                aria-pressed={shown === c.id}
                onClick={() => {
                  remember('sdi.card', c.id);
                  setCur(c.id);
                }}
              >
                {warn && <span className="st-dot warn" />}
                {k.name || c.modelName}
                <small>{c.connectors}</small>
              </button>
            );
          })}
        </nav>
      )}
    </>
  );
}

// ---------- L'appli ----------
startWorld(WORLDS[0]);
useMockPath.setState({ path: '/reglages/flux/sdi/reglages' });

function App() {
  const path = useMockPath((s) => s.path);
  const [w, setW] = useState(WORLDS[0].id);
  const [tab, setTab] = useState('reglages');
  useEffect(() => {
    const m = /^\/reglages\/flux\/sdi\/(in|out|reglages)$/.exec(path);
    if (m) setTab(m[1]);
  }, [path]);
  noteAt(`/reglages/flux/sdi/${tab}`, tab === 'reglages' ? '/reglages/flux/sdi' : `/reglages/flux/sdi/${tab}`);
  const pick = (id: string) => {
    startWorld(WORLDS.find((x) => x.id === id)!);
    usePendingStore.setState({ list: [] });
    void loadHw();
    setW(id);
  };
  return (
    <Shell flow="sdi" worlds={WORLDS} world={w} onWorld={pick}>
      <Fragment key={`${w}/${tab}`}>
        {tab === 'in' && <SdiPage only="inputs" />}
        {tab === 'out' && <SdiPage only="outputs" />}
        {tab === 'reglages' && <Reglages />}
      </Fragment>
    </Shell>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
