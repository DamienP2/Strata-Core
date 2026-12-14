// Maquette : Réglages › Système › IA, faite avec les vrais composants et le vrai CSS du Core. Le Core
// gère les modèles ; les plugins les font tourner. Chaque plugin déclare ses besoins, on choisit un
// modèle par besoin (changé à chaud). Deux familles : les modèles locaux (temps réel, sur le GPU) et les
// services (LLM, connecteurs MCP). Données fausses, sans serveur.
// Construite par docs/maquettes/build-ia.mjs en un seul fichier : docs/maquettes/ia.html.
import { StrictMode, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, BellRing, BrainCircuit, Clapperboard, Clock, CloudDownload, Download, EthernetPort, FileCog, Gauge, Globe, Gpu as GpuIcon, HardDrive, Info, KeyRound, LayoutDashboard,
  LayoutGrid, MonitorPlay, Network, Newspaper, Play, Plug, Plus, ScrollText, ServerCog, Server as ServersIcon, ToggleRight, Trash2, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { Badge, DialogHost, Field, FieldGrid, Modal, NavItem, NavSection, Segmented, SidePage, Switch, Toasts, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t, toast } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Bento, Tile } from '../src/settings/Bento';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { Row, State } from '../src/settings/Rows';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
const GPU = { name: 'NVIDIA GeForce RTX 2080', mb: 8192 };

type Compat = 'ok' | 'warn' | 'bad';
type Avail = 'ready' | 'get' | 'dl';

interface Model {
  id: string;
  name: string;
  licence: string;
  /** Mo sur le disque. */
  size: number;
  files: [string, number][];
  /** Mo de mémoire GPU, estimés. */
  gpu: number;
  compat: Compat;
  avail: Avail;
  progress?: number;
  src: string;
  sha: string;
  /** Une clé de licence est demandée (vide : pas encore donnée). */
  key?: string;
  eval?: boolean;
}

interface Need {
  id: string;
  name: string;
  active: string;
  models: Model[];
}

interface Plugin {
  id: string;
  name: string;
  icon: string;
  /** Mo de mémoire GPU pour son rendu. */
  render: number;
  needs: Need[];
}

const sha = (s: string) => Array.from({ length: 64 }, (_, i) => '0123456789abcdef'[(s.charCodeAt(i % s.length) * (i + 7) + i * 13) % 16]).join('');

const START: Plugin[] = [
  {
    id: 'graphics',
    name: 'Graphics',
    icon: 'layers',
    render: 1450,
    needs: [
      {
        id: 'cut',
        name: 'Découpe des personnes',
        active: 'modnet',
        models: [
          { id: 'modnet', name: 'MODNet + détection', licence: 'Apache-2.0', size: 35, files: [['modnet.onnx', 26], ['detecteur.onnx', 9]], gpu: 520, compat: 'ok', avail: 'ready', src: 'https://github.com/ZHKKKe/MODNet', sha: sha('modnet') },
          { id: 'sam2', name: 'SAM 2', licence: 'Apache-2.0', size: 324, files: [['sam2_encoder.onnx', 308], ['sam2_decoder.onnx', 16]], gpu: 3400, compat: 'warn', avail: 'get', src: 'https://github.com/facebookresearch/sam2', sha: sha('sam2') },
          { id: 'maxine', name: 'NVIDIA Maxine', licence: 'NVIDIA AI Enterprise', size: 410, files: [['aigs.trt', 410]], gpu: 1300, compat: 'ok', avail: 'get', src: 'https://developer.nvidia.com/maxine', sha: sha('maxine'), key: '' },
        ],
      },
    ],
  },
  {
    id: 'livecut',
    name: 'LiveCut',
    icon: 'scissors',
    render: 640,
    needs: [
      {
        id: 'stt',
        name: 'Transcription',
        active: 'w-small',
        models: [
          { id: 'w-small', name: 'Whisper small', licence: 'MIT', size: 488, files: [['whisper-small.onnx', 488]], gpu: 1100, compat: 'ok', avail: 'ready', src: 'https://github.com/openai/whisper', sha: sha('small') },
          { id: 'w-turbo', name: 'Whisper large-v3-turbo', licence: 'MIT', size: 1620, files: [['whisper-turbo.onnx', 1620]], gpu: 2300, compat: 'ok', avail: 'get', src: 'https://github.com/openai/whisper', sha: sha('turbo') },
          { id: 'w-large', name: 'Whisper large-v3', licence: 'MIT', size: 3090, files: [['whisper-large-v3.onnx', 3090]], gpu: 10200, compat: 'bad', avail: 'get', src: 'https://github.com/openai/whisper', sha: sha('large') },
        ],
      },
    ],
  },
];

/** La mémoire du Core (encodage, décodage), hors plugins. */
const CORE_MB = 520;
const TONES = ['var(--accent)', 'var(--t-green)', 'var(--t-orange)', 'var(--t-pink)', 'var(--t-violet)', 'var(--t-blue)'];
const COMPAT: Record<Compat, string> = { ok: 'Compatible', warn: 'Carte juste', bad: 'Incompatible' };

const mo = (n: number) => (n >= 1000 ? `${(n / 1024).toLocaleString('fr', { maximumFractionDigits: 1 })} Go` : `${n} Mo`);
const go = (n: number) => (n / 1024).toLocaleString('fr', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
const locked = (m: Model) => m.key !== undefined && !m.key && !m.eval;

// ---------- La mémoire du GPU ----------
function GpuMemory({ plugins }: { plugins: Plugin[] }) {
  const parts: { label: string; mb: number; color?: string }[] = [{ label: 'Core', mb: CORE_MB }];
  let c = 0;
  for (const p of plugins) {
    parts.push({ label: `${p.name} · rendu`, mb: p.render, color: TONES[c++ % TONES.length] });
    for (const n of p.needs) {
      const m = n.models.find((x) => x.id === n.active);
      if (m) parts.push({ label: m.name, mb: m.gpu, color: TONES[c++ % TONES.length] });
    }
  }
  const used = parts.reduce((s, x) => s + x.mb, 0);
  const tone = used > GPU.mb ? 'bad' : used > GPU.mb * 0.85 ? 'warn' : 'ok';
  return (
    <Tile
      icon={<GpuIcon size={15} />}
      title={GPU.name}
      span={4}
      right={
        <State tone={tone}>
          {go(used)} / {go(GPU.mb)} Go
        </State>
      }
    >
      <div className={`core-sto-bar ${tone === 'ok' ? '' : tone}`}>
        {parts.map((x) => (
          <i key={x.label} className={x.color ? undefined : 'others'} style={{ width: `${(x.mb / Math.max(used, GPU.mb)) * 100}%`, background: x.color }} data-tip={`${x.label} · ${mo(x.mb)}`} />
        ))}
      </div>
      <div className="core-sto-leg">
        {parts.map((x) => (
          <span key={x.label}>
            <i className={x.color ? undefined : 'others'} style={{ background: x.color }} />
            {x.label} <b>{mo(x.mb)}</b>
          </span>
        ))}
        <span>
          <i className="free" />
          Libre <b>{used > GPU.mb ? '—' : mo(GPU.mb - used)}</b>
        </span>
      </div>
    </Tile>
  );
}

// ---------- La fiche d'un modèle ----------
function ModelWindow({ plugin, need, m, onClose, onKey, onDelete, onGet }: {
  plugin: Plugin;
  need: Need;
  m: Model;
  onClose: () => void;
  onKey: (key: string, ev?: boolean) => void;
  onDelete: () => void;
  onGet: () => void;
}) {
  const [key, setKey] = useState(m.key ?? '');
  const [test, setTest] = useState<'' | 'run' | string>('');
  const active = need.active === m.id;
  const run = () => {
    setTest('run');
    setTimeout(() => setTest(m.id === 'modnet' ? '4,2 ms / image' : m.id === 'sam2' ? '31 ms / image' : m.id === 'maxine' ? '3,1 ms / image' : '×18 temps réel'), 1400);
  };
  return (
    <Modal
      title={m.name}
      onClose={onClose}
      footer={
        <>
          {m.avail === 'ready' && !active && (
            <button
              type="button"
              className="st-btn"
              onClick={() => void confirmDialog({ title: `Supprimer ${m.name} ?`, confirm: 'Supprimer', danger: true }).then((ok) => ok && onDelete())}
            >
              <Trash2 size={14} /> Supprimer
            </button>
          )}
          <span className="core-grow" />
          {m.avail === 'ready' && (
            <button type="button" className="st-btn" disabled={test === 'run'} onClick={run}>
              <Play size={14} /> Tester
            </button>
          )}
          {m.avail === 'get' && m.compat !== 'bad' && !locked(m) && (
            <button type="button" className="st-btn" onClick={onGet}>
              <Download size={14} /> Télécharger
            </button>
          )}
          <button type="button" className="st-btn primary" onClick={onClose}>
            Fermer
          </button>
        </>
      }
    >
      <div className="core-sys-rows mq-rows">
        <Row label="Besoin">
          {plugin.name} › {need.name}
        </Row>
        <Row label="Licence">
          {m.licence}
          {m.eval && <Badge tone="warn">Évaluation · 90 j</Badge>}
        </Row>
        <Row label="Source">
          <a className="st-mono" href={m.src} target="_blank" rel="noreferrer">
            {m.src.replace('https://', '')}
          </a>
        </Row>
        {m.files.map(([f, s]) => (
          <Row key={f} label={<span className="st-mono">{f}</span>}>
            {mo(s)}
          </Row>
        ))}
        <Row label="Mémoire GPU">{mo(m.gpu)}</Row>
        <Row label={GPU.name}>
          <State tone={m.compat}>{COMPAT[m.compat]}</State>
        </Row>
        <Row label="SHA-256">
          <span className="st-mono" data-tip={m.sha}>
            {m.sha.slice(0, 16)}…
          </span>
        </Row>
        {test && (
          <Row label="Test">
            {test === 'run' ? <span className="core-progress busy mq-test"><span /></span> : <State tone="ok">{test}</State>}
          </Row>
        )}
      </div>
      {m.key !== undefined && (
        <div className="mq-keyf">
          <Field group label="Clé de licence">
            <div className="mq-key">
              <input className="st-mono" value={key} placeholder="nvapi-…" onChange={(e) => setKey(e.target.value)} />
              <button type="button" className="st-btn" disabled={key.trim().length < 8 || key === m.key} onClick={() => onKey(key.trim())}>
                <KeyRound size={14} /> Enregistrer
              </button>
              {!m.key && !m.eval && (
                <button type="button" className="st-btn ghost" onClick={() => onKey('', true)}>
                  Évaluation
                </button>
              )}
            </div>
          </Field>
        </div>
      )}
    </Modal>
  );
}

// ---------- Un besoin et ses modèles ----------
function NeedTable({ need, onUse, onGet, onCancel, onOpen, onDelete }: {
  need: Need;
  onUse: (m: Model) => void;
  onGet: (m: Model) => void;
  onCancel: (m: Model) => void;
  onOpen: (m: Model) => void;
  onDelete: (m: Model) => void;
}) {
  return (
    <div className="mq-need">
      <h3 className="mq-need-h">{need.name}</h3>
      <div className="core-sys-scroll">
        <table className="core-sys-table mq-models">
          <thead>
            <tr>
              <th style={{ width: '30%' }}>Modèle</th>
              <th className="r">Taille</th>
              <th className="r">Mémoire GPU</th>
              <th>RTX 2080</th>
              <th>État</th>
              <th className="fit" />
            </tr>
          </thead>
          <tbody>
            {need.models.map((m) => {
              const active = need.active === m.id;
              const lock = locked(m);
              return (
                <tr key={m.id} className={lock || m.compat === 'bad' ? 'mq-dim' : undefined} onClick={() => onOpen(m)}>
                  <td>
                    <span className="core-sto-name">
                      <span>
                        <b>{m.name}</b>
                        <small>{m.licence}</small>
                      </span>
                    </span>
                  </td>
                  <td className="r">{mo(m.size)}</td>
                  <td className="r">{mo(m.gpu)}</td>
                  <td>
                    <State tone={m.compat}>{COMPAT[m.compat]}</State>
                  </td>
                  <td onClick={(e) => e.stopPropagation()}>
                    {m.avail === 'ready' ? (
                      <State tone="ok">Téléchargé</State>
                    ) : m.avail === 'dl' ? (
                      <span className="mq-dl">
                        <span className="core-progress">
                          <span style={{ width: `${m.progress ?? 0}%` }} />
                        </span>
                        <small>{Math.floor(m.progress ?? 0)} %</small>
                        <button type="button" className="st-icon-btn ghost" data-tip="Annuler" aria-label="Annuler" onClick={() => onCancel(m)}>
                          <X size={14} />
                        </button>
                      </span>
                    ) : lock ? (
                      <button type="button" className="st-btn small" onClick={() => onOpen(m)}>
                        <KeyRound size={13} /> Clé
                      </button>
                    ) : m.compat === 'bad' ? (
                      <span className="st-muted">—</span>
                    ) : (
                      <button type="button" className="st-btn small" onClick={() => onGet(m)}>
                        <Download size={13} /> Télécharger
                      </button>
                    )}
                  </td>
                  <td className="r" onClick={(e) => e.stopPropagation()}>
                    <span className="mq-acts">
                      {active ? (
                        <Badge tone="accent">Actif</Badge>
                      ) : m.avail === 'ready' && m.compat !== 'bad' ? (
                        <button type="button" className="st-btn small" onClick={() => onUse(m)}>
                          Utiliser
                        </button>
                      ) : (
                        <span className="mq-slot" />
                      )}
                      <button type="button" className="st-icon-btn ghost" data-tip="Détails" aria-label="Détails" onClick={() => onOpen(m)}>
                        <Info size={14} />
                      </button>
                      {m.avail === 'ready' && !active ? (
                        <button
                          type="button"
                          className="st-icon-btn ghost"
                          data-tip="Supprimer"
                          aria-label="Supprimer"
                          onClick={() => void confirmDialog({ title: `Supprimer ${m.name} ?`, confirm: 'Supprimer', danger: true }).then((ok) => ok && onDelete(m))}
                        >
                          <Trash2 size={14} />
                        </button>
                      ) : (
                        <span className="mq-slot icon" />
                      )}
                    </span>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function LocalModels({ plugins, setPlugins }: { plugins: Plugin[]; setPlugins: (f: (p: Plugin[]) => Plugin[]) => void }) {
  const [open, setOpen] = useState<{ p: string; n: string; m: string } | null>(null);
  const timers = useRef<Record<string, ReturnType<typeof setInterval>>>({});
  useEffect(() => () => Object.values(timers.current).forEach(clearInterval), []);
  const edit = (pid: string, nid: string, f: (n: Need) => Need) => setPlugins((ps) => ps.map((p) => (p.id !== pid ? p : { ...p, needs: p.needs.map((n) => (n.id === nid ? f(n) : n)) })));
  const editModel = (pid: string, nid: string, mid: string, f: (m: Model) => Model) => edit(pid, nid, (n) => ({ ...n, models: n.models.map((m) => (m.id === mid ? f(m) : m)) }));
  const get = (pid: string, nid: string, m: Model) => {
    editModel(pid, nid, m.id, (x) => ({ ...x, avail: 'dl', progress: 0 }));
    const step = Math.max(1.2, 3600 / m.size);
    let p = 0;
    clearInterval(timers.current[m.id]);
    timers.current[m.id] = setInterval(() => {
      p = Math.min(100, p + step * (0.6 + Math.random() * 0.8));
      if (p < 100) return editModel(pid, nid, m.id, (x) => ({ ...x, progress: p }));
      clearInterval(timers.current[m.id]);
      editModel(pid, nid, m.id, (x) => ({ ...x, avail: 'ready', progress: undefined }));
      toast(`${m.name} téléchargé`);
    }, 120);
  };
  const cancel = (pid: string, nid: string, m: Model) => {
    clearInterval(timers.current[m.id]);
    editModel(pid, nid, m.id, (x) => ({ ...x, avail: 'get', progress: undefined }));
  };
  const cur = open && plugins.find((p) => p.id === open.p);
  const curNeed = cur && cur.needs.find((n) => n.id === open!.n);
  const curModel = curNeed && curNeed.models.find((m) => m.id === open!.m);
  return (
    <Bento>
      <GpuMemory plugins={plugins} />
      {plugins.map((p) => {
        const Icon = appIcon(p.icon);
        return (
          <Tile key={p.id} icon={<Icon size={15} />} title={p.name} span={4} flush className="mq-plugin">
            {p.needs.map((n) => (
              <NeedTable
                key={n.id}
                need={n}
                onUse={(m) => {
                  edit(p.id, n.id, (x) => ({ ...x, active: m.id }));
                  toast(`${n.name} : ${m.name}`);
                }}
                onGet={(m) => get(p.id, n.id, m)}
                onCancel={(m) => cancel(p.id, n.id, m)}
                onOpen={(m) => setOpen({ p: p.id, n: n.id, m: m.id })}
                onDelete={(m) => editModel(p.id, n.id, m.id, (x) => ({ ...x, avail: 'get' }))}
              />
            ))}
          </Tile>
        );
      })}
      {cur && curNeed && curModel && (
        <ModelWindow
          key={curModel.id}
          plugin={cur}
          need={curNeed}
          m={curModel}
          onClose={() => setOpen(null)}
          onKey={(key, ev) => {
            editModel(cur.id, curNeed.id, curModel.id, (x) => ({ ...x, key: key || x.key, eval: ev ? true : key ? false : x.eval }));
            toast(ev ? 'Évaluation · 90 jours' : 'Clé enregistrée');
          }}
          onDelete={() => {
            editModel(cur.id, curNeed.id, curModel.id, (x) => ({ ...x, avail: 'get' }));
            setOpen(null);
          }}
          onGet={() => {
            get(cur.id, curNeed.id, curModel);
            setOpen(null);
          }}
        />
      )}
    </Bento>
  );
}

// ---------- Les services ----------
type Tone = 'ok' | 'warn' | 'bad';
interface Provider {
  id: string;
  name: string;
  kind: string;
  addr: string;
  on: boolean;
  tone?: Tone;
  state: string;
}
interface Connector {
  id: string;
  name: string;
  url: string;
  tone?: Tone;
  state: string;
}

const PROVIDERS: Provider[] = [
  { id: 'claude', name: 'Claude', kind: 'API Anthropic', addr: 'sk-ant-…7f2a', on: true, tone: 'ok', state: 'Connecté' },
  { id: 'local', name: 'LLM local', kind: 'Ollama', addr: 'http://10.0.3.40:11434', on: true, tone: 'ok', state: 'Connecté' },
];
const CONNECTORS: Connector[] = [
  { id: 'redac', name: 'Rédaction', url: 'https://mcp.redaction.local/sse', tone: 'ok', state: '14 outils' },
  { id: 'archives', name: 'Archives', url: 'https://archives.example.net/mcp', tone: 'ok', state: '6 outils' },
  { id: 'meteo', name: 'Météo', url: 'https://meteo.example.com/mcp', tone: 'bad', state: 'Injoignable' },
];
const USERS = [
  { id: 'newsroom', name: 'Newsroom', icon: 'newspaper' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
];
const ACCESS: Record<string, string[]> = { newsroom: ['claude', 'redac', 'archives', 'meteo'], livecut: ['local'], graphics: ['claude', 'meteo'] };

function AddProvider({ onClose, onAdd }: { onClose: () => void; onAdd: (p: Provider) => void }) {
  const [kind, setKind] = useState<'claude' | 'local'>('claude');
  const [name, setName] = useState('');
  const [addr, setAddr] = useState('');
  const ok = addr.trim().length > 4;
  return (
    <Modal
      title="Fournisseur"
      onClose={onClose}
      onSubmit={() =>
        ok &&
        onAdd({
          id: `p${Date.now()}`,
          name: name.trim() || (kind === 'claude' ? 'Claude' : 'LLM local'),
          kind: kind === 'claude' ? 'API Anthropic' : 'Compatible OpenAI',
          addr: kind === 'claude' ? `sk-ant-…${addr.trim().slice(-4)}` : addr.trim(),
          on: true,
          state: 'Connexion…',
        })
      }
      footer={
        <>
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary" disabled={!ok}>
            Ajouter
          </button>
        </>
      }
    >
      <FieldGrid two>
        <Field group label="Type">
          <Segmented
            value={kind}
            options={[
              { value: 'claude', label: 'Claude' },
              { value: 'local', label: 'Local' },
            ]}
            onChange={(k) => {
              setKind(k);
              setAddr('');
            }}
          />
        </Field>
        <Field label="Nom">
          <input value={name} placeholder={kind === 'claude' ? 'Claude' : 'LLM local'} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label={kind === 'claude' ? 'Clé' : 'URL'} className="mq-full">
          <input className="st-mono" type={kind === 'claude' ? 'password' : 'text'} value={addr} placeholder={kind === 'claude' ? 'sk-ant-…' : 'http://'} onChange={(e) => setAddr(e.target.value)} />
        </Field>
      </FieldGrid>
    </Modal>
  );
}

function AddConnector({ onClose, onAdd }: { onClose: () => void; onAdd: (c: Connector) => void }) {
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [token, setToken] = useState('');
  const ok = name.trim() && /^https?:\/\/\S+/.test(url.trim());
  return (
    <Modal
      title="Connecteur MCP"
      onClose={onClose}
      onSubmit={() => ok && onAdd({ id: `c${Date.now()}`, name: name.trim(), url: url.trim(), state: 'Connexion…' })}
      footer={
        <>
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="st-btn primary" disabled={!ok}>
            Ajouter
          </button>
        </>
      }
    >
      <FieldGrid two>
        <Field label="Nom">
          <input value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label="Jeton">
          <input className="st-mono" type="password" value={token} onChange={(e) => setToken(e.target.value)} />
        </Field>
        <Field label="URL" className="mq-full">
          <input className="st-mono" value={url} placeholder="https://" onChange={(e) => setUrl(e.target.value)} />
        </Field>
      </FieldGrid>
    </Modal>
  );
}

function Services() {
  const [providers, setProviders] = useState(PROVIDERS);
  const [connectors, setConnectors] = useState(CONNECTORS);
  const [access, setAccess] = useState(ACCESS);
  const [add, setAdd] = useState<'' | 'provider' | 'connector'>('');
  const services = [...providers.map((p) => ({ id: p.id, name: p.name })), ...connectors.map((c) => ({ id: c.id, name: c.name }))];
  const remove = (id: string, name: string, then: () => void) =>
    void confirmDialog({ title: `Retirer ${name} ?`, confirm: 'Retirer', danger: true }).then((ok) => {
      if (!ok) return;
      then();
      setAccess((a) => Object.fromEntries(Object.entries(a).map(([k, v]) => [k, v.filter((x) => x !== id)])));
    });
  const addBtn = (k: 'provider' | 'connector') => (
    <button type="button" className="st-btn small" onClick={() => setAdd(k)}>
      <Plus size={14} /> Ajouter
    </button>
  );
  return (
    <Bento>
      <Tile icon={<BrainCircuit size={15} />} title="Fournisseurs" span={2} right={addBtn('provider')}>
        <div className="core-sys-rows">
          {providers.map((p) => (
            <Row
              key={p.id}
              className={p.on ? undefined : 'mq-off'}
              label={
                <span className="core-sto-name">
                  <span>
                    <b>{p.name}</b>
                    <small>{p.kind}</small>
                  </span>
                </span>
              }
            >
              <span className="st-mono">{p.addr}</span>
              <State tone={p.on ? p.tone : undefined}>{p.on ? p.state : 'Coupé'}</State>
              <Switch checked={p.on} onChange={(on) => setProviders((l) => l.map((x) => (x.id === p.id ? { ...x, on } : x)))} />
              <button type="button" className="st-icon-btn ghost" data-tip="Retirer" aria-label="Retirer" onClick={() => remove(p.id, p.name, () => setProviders((l) => l.filter((x) => x.id !== p.id)))}>
                <Trash2 size={14} />
              </button>
            </Row>
          ))}
        </div>
      </Tile>
      <Tile icon={<Plug size={15} />} title="Connecteurs MCP" span={2} right={addBtn('connector')}>
        <div className="core-sys-rows">
          {connectors.map((c) => (
            <Row key={c.id} label={<b>{c.name}</b>}>
              <span className="st-mono">{c.url}</span>
              <State tone={c.tone}>{c.state}</State>
              <button type="button" className="st-icon-btn ghost" data-tip="Retirer" aria-label="Retirer" onClick={() => remove(c.id, c.name, () => setConnectors((l) => l.filter((x) => x.id !== c.id)))}>
                <Trash2 size={14} />
              </button>
            </Row>
          ))}
        </div>
      </Tile>
      <Tile icon={<LayoutGrid size={15} />} title="Plugins" span={4} flush>
        <div className="core-sys-scroll mq-need">
          <table className="core-sys-table mq-access">
            <thead>
              <tr>
                <th />
                {services.map((s) => (
                  <th key={s.id}>{s.name}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {USERS.map((u) => {
                const Icon = appIcon(u.icon);
                return (
                  <tr key={u.id}>
                    <td>
                      <span className="core-gpu-who">
                        <span className="ic">
                          <Icon size={14} />
                        </span>
                        <b>{u.name}</b>
                      </span>
                    </td>
                    {services.map((s) => (
                      <td key={s.id}>
                        <Switch
                          checked={(access[u.id] ?? []).includes(s.id)}
                          onChange={(on) => setAccess((a) => ({ ...a, [u.id]: on ? [...(a[u.id] ?? []), s.id] : (a[u.id] ?? []).filter((x) => x !== s.id) }))}
                        />
                      </td>
                    ))}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </Tile>
      {add === 'provider' && (
        <AddProvider
          onClose={() => setAdd('')}
          onAdd={(p) => {
            setProviders((l) => [...l, p]);
            setAdd('');
            setTimeout(() => setProviders((l) => l.map((x) => (x.id === p.id ? { ...x, tone: 'ok', state: 'Connecté' } : x))), 1500);
          }}
        />
      )}
      {add === 'connector' && (
        <AddConnector
          onClose={() => setAdd('')}
          onAdd={(c) => {
            setConnectors((l) => [...l, c]);
            setAdd('');
            const n = 3 + Math.floor(Math.random() * 10);
            setTimeout(() => setConnectors((l) => l.map((x) => (x.id === c.id ? { ...x, tone: 'ok', state: `${n} outils` } : x))), 1500);
          }}
        />
      )}
    </Bento>
  );
}

// ---------- La page ----------
const APPS = [
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'newsroom', name: 'Newsroom', icon: 'newspaper' },
  { id: 'multiview', name: 'Multiview', icon: 'layout-grid' },
];

function Nav() {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} onClick={go} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" on onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

function App() {
  const [tab, setTab] = useState<'local' | 'services'>('local');
  const [plugins, setPlugins] = useState(START);
  const models = plugins.reduce((s, p) => s + p.needs.reduce((s2, n) => s2 + n.models.length, 0), 0);
  return (
    <div className="st-app">
      <TopBar module="Core" />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav />}>
          <PageHero
            icon={<BrainCircuit size={26} />}
            title="IA"
            tabs={[
              { id: 'local', label: 'Modèles locaux', count: models },
              { id: 'services', label: 'Services' },
            ]}
            value={tab}
            onTab={(v) => setTab(v as 'local' | 'services')}
          />
          {tab === 'local' ? <LocalModels plugins={plugins} setPlugins={setPlugins} /> : <Services />}
        </SidePage>
      </div>
      <DialogHost />
      <Toasts />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
