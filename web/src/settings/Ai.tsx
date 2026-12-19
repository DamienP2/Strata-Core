// Réglages › Système › IA. Le Core gère les modèles, les plugins les font tourner : chaque plugin
// déclare ses besoins (`[[ai]]` de sa fiche), on choisit un modèle par besoin (dit au plugin, changé à
// chaud). Onglet « Modèles locaux » : par plugin et par besoin, chaque modèle du catalogue, sa place
// sur la carte des modèles (mémoire libre mesurée, encodages compris), son moteur, son état ; sa fiche
// (licence, source, fichiers, empreintes, essai, clé de licence). Onglet « Services » : fournisseurs de
// LLM, connecteurs MCP, et ce que chaque plugin peut utiliser. Validé avec docs/maquettes/ia.html.
import { createContext, useContext, useState } from 'react';
import { BrainCircuit, ChevronRight, Download, Gpu as GpuIcon, Info, KeyRound, LayoutGrid, Play, Plug, Plus, Trash2, X } from 'lucide-react';
import { Badge, Field, FieldGrid, Modal, Segmented, Switch, confirmDialog, formatBytes, locale, t, tc, toast, Table } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { appIcon, plainName } from '../icons';
import { useRememberedTab } from '../remember';
import { useResource } from '../resource';
import { navigate } from '../router';
import { Bento, Tile } from './Bento';
import { PageHero } from './PageHero';
import { Row, State } from './Rows';
import { fit, go, mo, shortGpu, type AiGpu, type AiModel, type Need, type Runtime } from './ai';

interface Plugin {
  id: string;
  name: string;
  icon: string;
  active: boolean;
  needs: Need[];
}

interface RuntimeState {
  installed: boolean;
  progress?: number | null;
}

interface AiData {
  gpu: AiGpu | null;
  runtimes: Record<Runtime, RuntimeState>;
  dir: string;
  plugins: Plugin[];
}

const lang = () => (locale().startsWith('fr') ? 'fr' : 'en');
const RT_NAME: Record<Runtime, string> = { onnxruntime: 'ONNX Runtime', tensorrt: 'TensorRT' };
const locked = (m: AiModel) => !!m.key && !m.licenceKey?.ok;
const tooBig = (m: AiModel, gpu: AiGpu | null) => !!gpu && !!m.gpuMb && m.gpuMb > gpu.memoryMb;

const Ctx = createContext<{ data: AiData | null; reload: () => Promise<unknown> }>({ data: null, reload: async () => {} });

/** Une action du serveur : l'erreur dite, la page relue. */
async function act(method: string, path: string, body: unknown, reload: () => Promise<unknown>): Promise<boolean> {
  try {
    await api(method, path, body);
    await reload();
    return true;
  } catch (e) {
    toast(friendly(e), 'error');
    return false;
  }
}

// ---------- La place sur la carte, le moteur ----------

function FitState({ m, need }: { m: AiModel; need: Need }) {
  const { data } = useContext(Ctx);
  const f = fit(m, need, data?.gpu);
  if (f.kind === 'unknown') return <span className="st-muted">—</span>;
  if (f.kind === 'bad') return <State tone="bad">{t('Incompatible')}</State>;
  if (f.kind === 'loaded') return <State tone="ok">{tc('model', 'Loaded')}</State>;
  if (f.kind === 'fits') return <State tone="ok">{t('Fits')}</State>;
  return <State tone="warn">{t('Missing {n} GB', { n: go(f.missing, lang()) })}</State>;
}

function Engine({ id }: { id: Runtime }) {
  const { data } = useContext(Ctx);
  const r = data?.runtimes[id];
  const busy = r?.progress != null;
  return (
    <button
      type="button"
      className="core-ai-link"
      data-tip={r?.installed ? tc('runtime', 'Installed') : busy ? t('Installation') : t('Not installed')}
      onClick={(e) => {
        e.stopPropagation();
        navigate('/reglages/gpu');
      }}
    >
      <State tone={r?.installed ? 'ok' : busy ? undefined : 'warn'}>{busy ? `${RT_NAME[id]} · ${Math.floor(r!.progress!)} %` : RT_NAME[id]}</State>
    </button>
  );
}

function Progress({ value, onCancel }: { value: number; onCancel?: () => void }) {
  return (
    <span className="core-ai-dl">
      <span className="core-progress">
        <span style={{ width: `${value}%` }} />
      </span>
      <small>{Math.floor(value)} %</small>
      {onCancel && (
        <button type="button" className="st-icon-btn ghost" data-tip={t('Cancel')} aria-label={t('Cancel')} onClick={onCancel}>
          <X size={14} />
        </button>
      )}
    </span>
  );
}

// ---------- La fiche d'un modèle ----------

function ModelWindow({ plugin, need, m, onClose, onDownload, onDelete }: {
  plugin: Plugin;
  need: Need;
  m: AiModel;
  onClose: () => void;
  onDownload: () => void;
  onDelete: () => void;
}) {
  const { data, reload } = useContext(Ctx);
  const [key, setKey] = useState('');
  const [test, setTest] = useState<null | 'run' | { text: string; ok: boolean }>(null);
  const active = need.active === m.id;
  const gpu = data?.gpu ?? null;
  const run = async () => {
    setTest('run');
    try {
      const r = await api<{ ms?: number | null; speed?: number | null; error?: string | null }>('POST', '/api/ai/test', { app: plugin.id, need: need.id, model: m.id });
      const n = (v: number) => v.toLocaleString(locale(), { maximumFractionDigits: 1 });
      setTest(
        r.error ? { text: friendly(r.error), ok: false }
        : r.ms != null ? { text: t('{ms} ms / image', { ms: n(r.ms) }), ok: true }
        : r.speed != null ? { text: t('×{n} real time', { n: n(r.speed) }), ok: true }
        : { text: '—', ok: true },
      );
    } catch (e) {
      setTest({ text: friendly(e), ok: false });
    }
  };
  const licence = async (body: { key?: string; evaluation?: boolean }) => {
    if (await act('PUT', `/api/ai/models/${encodeURIComponent(m.id)}/licence`, body, reload)) {
      setKey('');
      toast(body.evaluation ? t('Evaluation · {n} days', { n: 90 }) : t('Key saved'));
    }
  };
  const ready = m.state === 'ready';
  return (
    <Modal
      title={m.name}
      onClose={onClose}
      footer={
        <>
          {ready && !active && (
            <button type="button" className="st-btn danger" onClick={onDelete}>
              <Trash2 size={14} /> {t('Delete')}
            </button>
          )}
          <span className="core-grow" />
          {ready && need.test && (
            <button type="button" className="st-btn" disabled={test === 'run'} onClick={() => void run()}>
              <Play size={14} /> {t('Test')}
            </button>
          )}
          {m.state === 'get' && !tooBig(m, gpu) && !locked(m) && (
            <button type="button" className="st-btn" onClick={onDownload}>
              <Download size={14} /> {t('Download')}
            </button>
          )}
          <button type="button" className="st-btn primary" onClick={onClose}>
            {t('Close')}
          </button>
        </>
      }
    >
      <div className="core-sys-rows core-ai-rows">
        <Row label={t('Need')}>
          {plainName(plugin.name)} › {need.name}
        </Row>
        <Row label={t('Licence')}>
          {m.licence}
          {m.licenceKey?.evaluation != null && !m.licenceKey.key && <Badge tone="warn">{t('Evaluation · {n} d', { n: m.licenceKey.evaluation })}</Badge>}
        </Row>
        {m.source && (
          <Row label={t('Source')}>
            <a className="st-mono" href={m.source} target="_blank" rel="noreferrer">
              {m.source.replace(/^https?:\/\//, '')}
            </a>
          </Row>
        )}
        {m.provided && m.dir && (
          <Row label={t('Folder')}>
            <span className="st-mono">{m.dir}</span>
          </Row>
        )}
        {m.files.map((f) => (
          <Row key={f.name} label={<span className="st-mono">{f.name}</span>}>
            {formatBytes(f.bytes)}
            {f.sha256 && (
              <span className="st-mono core-ai-sha" data-tip={f.sha256}>
                {f.sha256.slice(0, 12)}…
              </span>
            )}
          </Row>
        ))}
        {!!m.gpuMb && <Row label={t('GPU memory')}>{mo(m.gpuMb, lang())}</Row>}
        {gpu && (
          <Row label={shortGpu(gpu.name)}>
            <FitState m={m} need={need} />
          </Row>
        )}
        {m.arch && <Row label={t('GPU generation')}>{m.arch}</Row>}
        <Row label={t('Engine')}>
          <Engine id={m.runtime} />
        </Row>
        {test && (
          <Row label={t('Test')}>
            {test === 'run' ? (
              <span className="core-progress busy core-ai-test">
                <span />
              </span>
            ) : (
              <State tone={test.ok ? 'ok' : 'bad'}>{test.text}</State>
            )}
          </Row>
        )}
      </div>
      {m.key && (
        <div className="core-ai-keyf">
          <Field group label={t('Licence key')}>
            <div className="core-ai-key">
              <input className="st-mono" type="password" autoComplete="off" value={key} placeholder={m.licenceKey?.hint ?? 'nvapi-…'} onChange={(e) => setKey(e.target.value)} />
              <button type="button" className="st-btn" disabled={key.trim().length < 8} onClick={() => void licence({ key: key.trim() })}>
                <KeyRound size={14} /> {t('Save')}
              </button>
              {!m.licenceKey?.key && m.licenceKey?.evaluation == null && (
                <button type="button" className="st-btn ghost" onClick={() => void licence({ evaluation: true })}>
                  {t('Evaluation')}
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

function NeedTable({ plugin, need, onOpen }: { plugin: Plugin; need: Need; onOpen: (m: AiModel) => void }) {
  const { data, reload } = useContext(Ctx);
  const gpu = data?.gpu ?? null;
  const get = (m: AiModel) => void act('POST', `/api/ai/models/${encodeURIComponent(m.id)}/download`, undefined, reload);
  const cancel = (m: AiModel) => void act('POST', `/api/ai/models/${encodeURIComponent(m.id)}/cancel`, undefined, reload);
  const remove = (m: AiModel) =>
    void confirmDialog({ title: t('Delete {name}?', { name: m.name }), confirm: t('Delete'), danger: true }).then((ok) => ok && act('DELETE', `/api/ai/models/${encodeURIComponent(m.id)}`, undefined, reload));
  const use = (m: AiModel) => {
    const go_ = () => void act('PUT', '/api/ai/choice', { app: plugin.id, need: need.id, model: m.id }, reload).then((ok) => ok && toast(`${need.name} : ${m.name}`));
    const f = fit(m, need, gpu);
    if (f.kind !== 'short') return go_();
    void confirmDialog({
      title: t('Not enough GPU memory'),
      message: `${m.name} : ${mo(m.gpuMb ?? 0, lang())} · ${t('{n} GB free', { n: go(f.room, lang()) })}`,
      confirm: t('Use anyway'),
    }).then((ok) => ok && go_());
  };
  return (
    <div className="core-ai-need">
      <h3 className="core-ai-need-h">{need.name}</h3>
      <div className="core-sys-scroll">
        <Table className="core-sys-table core-ai-models">
          <thead>
            <tr>
              <th style={{ width: '30%' }}>{t('Model')}</th>
              <th className="r">{t('Size')}</th>
              <th className="r">{t('GPU memory')}</th>
              <th>{gpu ? shortGpu(gpu.name) : 'GPU'}</th>
              <th>{t('Engine')}</th>
              <th>{t('State')}</th>
              <th className="fit" />
            </tr>
          </thead>
          <tbody>
            {need.models.map((m) => {
              const active = need.active === m.id;
              const lock = locked(m);
              const big = tooBig(m, gpu);
              const engine = !!data?.runtimes[m.runtime]?.installed;
              return (
                <tr key={m.id} className={lock || big || m.state === 'unavailable' ? 'core-ai-dim' : undefined} onClick={() => !m.missing && onOpen(m)}>
                  <td>
                    <span className="core-sto-name">
                      <span>
                        <b>{m.name}</b>
                        <small>{m.licence}</small>
                      </span>
                    </span>
                  </td>
                  <td className="r">{m.bytes ? formatBytes(m.bytes) : '—'}</td>
                  <td className="r">{m.gpuMb ? mo(m.gpuMb, lang()) : '—'}</td>
                  <td>
                    <FitState m={m} need={need} />
                  </td>
                  <td>{!m.missing && <Engine id={m.runtime} />}</td>
                  <td onClick={(e) => e.stopPropagation()}>
                    {m.state === 'ready' ? (
                      <State tone="ok">{m.provided ? t('Provided') : t('Downloaded')}</State>
                    ) : m.state === 'dl' ? (
                      <Progress value={m.progress ?? 0} onCancel={() => cancel(m)} />
                    ) : lock ? (
                      <button type="button" className="st-btn small" onClick={() => onOpen(m)}>
                        <KeyRound size={13} /> {t('Key')}
                      </button>
                    ) : m.state === 'provide' ? (
                      <button type="button" className="core-ai-link" onClick={() => onOpen(m)}>
                        <State>{t('To provide')}</State>
                      </button>
                    ) : m.state === 'unavailable' ? (
                      <State>{t('Unavailable')}</State>
                    ) : big ? (
                      <span className="st-muted">—</span>
                    ) : (
                      <span className="core-ai-dl">
                        {m.error && (
                          <State tone="bad" title={friendly(m.error)}>
                            {t('Failed')}
                          </State>
                        )}
                        <button type="button" className="st-btn small" onClick={() => get(m)}>
                          <Download size={13} /> {t('Download')}
                        </button>
                      </span>
                    )}
                  </td>
                  <td className="r" onClick={(e) => e.stopPropagation()}>
                    <span className="core-ai-acts">
                      {active ? (
                        <Badge tone="accent">{tc('model', 'Active')}</Badge>
                      ) : m.state === 'ready' && !big && engine && !lock ? (
                        <button type="button" className="st-btn small" onClick={() => use(m)}>
                          {tc('model', 'Use')}
                        </button>
                      ) : (
                        <span className="core-ai-slot" />
                      )}
                      <button type="button" className="st-icon-btn ghost" data-tip={t('Details')} aria-label={t('Details')} disabled={m.missing} onClick={() => onOpen(m)}>
                        <Info size={14} />
                      </button>
                      {m.state === 'ready' && !active ? (
                        <button type="button" className="st-icon-btn ghost" data-tip={t('Delete')} aria-label={t('Delete')} onClick={() => remove(m)}>
                          <Trash2 size={14} />
                        </button>
                      ) : (
                        <span className="core-ai-slot icon" />
                      )}
                    </span>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      </div>
    </div>
  );
}

function LocalModels() {
  const { data, reload } = useContext(Ctx);
  const [open, setOpen] = useState<{ p: string; n: string; m: string } | null>(null);
  const plugins = data?.plugins ?? [];
  const cur = open && plugins.find((p) => p.id === open.p);
  const curNeed = cur && cur.needs.find((n) => n.id === open!.n);
  const curModel = curNeed && curNeed.models.find((m) => m.id === open!.m);
  if (data && plugins.length === 0) return <div className="core-gpu-empty">{t('Empty')}</div>;
  return (
    <Bento>
      {plugins.map((p) => {
        const Icon = appIcon(p.icon);
        return (
          <Tile key={p.id} icon={<Icon size={15} />} title={plainName(p.name)} span={4} flush className="core-ai-plugin">
            {p.needs.map((n) => (
              <NeedTable key={n.id} plugin={p} need={n} onOpen={(m) => setOpen({ p: p.id, n: n.id, m: m.id })} />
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
          onDownload={() => {
            void act('POST', `/api/ai/models/${encodeURIComponent(curModel.id)}/download`, undefined, reload);
            setOpen(null);
          }}
          onDelete={() =>
            void confirmDialog({ title: t('Delete {name}?', { name: curModel.name }), confirm: t('Delete'), danger: true }).then(
              (ok) => ok && act('DELETE', `/api/ai/models/${encodeURIComponent(curModel.id)}`, undefined, reload).then((done) => done && setOpen(null)),
            )
          }
        />
      )}
    </Bento>
  );
}

// ---------- Les services ----------

interface Health {
  state: 'checking' | 'ok' | 'refused' | 'unreachable' | 'error';
  tools?: number | null;
  error?: string | null;
}

interface Provider {
  id: string;
  name: string;
  kind: 'anthropic' | 'openai';
  url: string;
  key: boolean;
  hint?: string | null;
  on: boolean;
  health: Health;
}

interface Connector {
  id: string;
  name: string;
  url: string;
  token: boolean;
  health: Health;
}

interface ServicesData {
  providers: Provider[];
  connectors: Connector[];
  apps: { id: string; name: string; icon: string }[];
  access: Record<string, string[]>;
}

function HealthState({ h, connector }: { h: Health; connector?: boolean }) {
  const title = h.error ? friendly(h.error) : undefined;
  if (h.state === 'checking') return <State>{t('Connecting…')}</State>;
  if (h.state === 'ok') return <State tone="ok">{connector && h.tools != null ? t('{n} tools', { n: h.tools }) : t('Connected')}</State>;
  if (h.state === 'refused')
    return (
      <State tone="bad" title={title}>
        {connector ? t('Token refused') : t('Key refused')}
      </State>
    );
  if (h.state === 'unreachable')
    return (
      <State tone="bad" title={title}>
        {t('Unreachable')}
      </State>
    );
  return (
    <State tone="bad" title={title}>
      {t('Error')}
    </State>
  );
}

function AddProvider({ onClose, reload }: { onClose: () => void; reload: () => Promise<unknown> }) {
  const [kind, setKind] = useState<'anthropic' | 'openai'>('anthropic');
  const [name, setName] = useState('');
  const [addr, setAddr] = useState('');
  const [busy, setBusy] = useState(false);
  const ok = kind === 'anthropic' ? addr.trim().length >= 12 : /^https?:\/\/\S+/.test(addr.trim());
  const submit = async () => {
    if (!ok || busy) return;
    setBusy(true);
    const body = kind === 'anthropic' ? { kind, name: name.trim(), key: addr.trim() } : { kind, name: name.trim(), url: addr.trim() };
    if (await act('POST', '/api/ai/providers', body, reload)) onClose();
    setBusy(false);
  };
  return (
    <Modal
      title={t('Provider')}
      onClose={onClose}
      onSubmit={() => void submit()}
      footer={
        <>
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!ok || busy}>
            {t('Create')}
          </button>
        </>
      }
    >
      <FieldGrid two>
        <Field group label={t('Type')}>
          <Segmented
            value={kind}
            options={[
              { value: 'anthropic', label: 'Claude' },
              { value: 'openai', label: t('Local') },
            ]}
            onChange={(k) => {
              setKind(k);
              setAddr('');
            }}
          />
        </Field>
        <Field label={t('Name')}>
          <input value={name} placeholder={kind === 'anthropic' ? 'Claude' : 'LLM'} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label={kind === 'anthropic' ? t('Key') : 'URL'} className="core-ai-full">
          <input
            className="st-mono"
            type={kind === 'anthropic' ? 'password' : 'text'}
            autoComplete="off"
            value={addr}
            placeholder={kind === 'anthropic' ? 'sk-ant-…' : 'http://'}
            onChange={(e) => setAddr(e.target.value)}
          />
        </Field>
      </FieldGrid>
    </Modal>
  );
}

function AddConnector({ onClose, reload }: { onClose: () => void; reload: () => Promise<unknown> }) {
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  const ok = !!name.trim() && /^https?:\/\/\S+/.test(url.trim());
  const submit = async () => {
    if (!ok || busy) return;
    setBusy(true);
    if (await act('POST', '/api/ai/connectors', { name: name.trim(), url: url.trim(), token: token.trim() }, reload)) onClose();
    setBusy(false);
  };
  return (
    <Modal
      title={t('MCP connector')}
      onClose={onClose}
      onSubmit={() => void submit()}
      footer={
        <>
          <span className="core-grow" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!ok || busy}>
            {t('Create')}
          </button>
        </>
      }
    >
      <FieldGrid two>
        <Field label={t('Name')}>
          <input value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label={t('Token')}>
          <input className="st-mono" type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />
        </Field>
        <Field label="URL" className="core-ai-full">
          <input className="st-mono" value={url} placeholder="https://" onChange={(e) => setUrl(e.target.value)} />
        </Field>
      </FieldGrid>
    </Modal>
  );
}

function Services() {
  const res = useResource<ServicesData>('/api/ai/services', 'ai', { ms: 10000 });
  const [add, setAdd] = useState<'' | 'provider' | 'connector'>('');
  // Un interrupteur en cours d'envoi : montré aussitôt, remis si le serveur refuse.
  const [sent, setSent] = useState<Record<string, boolean>>({});
  const data = res.data;
  if (!data) return null;
  const services = [...data.providers.map((p) => ({ id: p.id, name: p.name })), ...data.connectors.map((c) => ({ id: c.id, name: c.name }))];
  const reload = res.reload;
  const send = async (k: string, on: boolean, method: string, path: string, body: unknown) => {
    setSent((s) => ({ ...s, [k]: on }));
    await act(method, path, body, reload);
    setSent((s) => {
      const n = { ...s };
      delete n[k];
      return n;
    });
  };
  const remove = (kind: 'providers' | 'connectors', id: string, name: string) =>
    void confirmDialog({ title: t('Remove {name}?', { name }), confirm: t('Remove'), danger: true }).then((ok) => ok && act('DELETE', `/api/ai/${kind}/${encodeURIComponent(id)}`, undefined, reload));
  const addBtn = (k: 'provider' | 'connector') => (
    <button type="button" className="st-btn small" onClick={() => setAdd(k)}>
      <Plus size={14} /> {t('Create')}
    </button>
  );
  return (
    <Bento>
      <Tile icon={<BrainCircuit size={15} />} title={t('Providers')} span={2} right={addBtn('provider')}>
        <div className="core-sys-rows">
          {data.providers.length === 0 && <div className="core-gpu-empty">{t('Empty')}</div>}
          {data.providers.map((p) => {
            const on = sent[`p:${p.id}`] ?? p.on;
            return (
              <Row
                key={p.id}
                className={on ? undefined : 'core-ai-off'}
                label={
                  <span className="core-sto-name">
                    <span>
                      <b>{p.name}</b>
                      <small>{p.kind === 'anthropic' ? t('Anthropic API') : t('OpenAI compatible')}</small>
                    </span>
                  </span>
                }
              >
                <span className="st-mono">{p.kind === 'anthropic' ? `sk-ant-${p.hint ?? '…'}` : p.url}</span>
                {on ? <HealthState h={p.health} /> : <State>{tc('provider', 'Off')}</State>}
                <Switch checked={on} onChange={(v) => void send(`p:${p.id}`, v, 'PATCH', `/api/ai/providers/${encodeURIComponent(p.id)}`, { on: v })} />
                <button type="button" className="st-icon-btn ghost" data-tip={t('Remove')} aria-label={t('Remove')} onClick={() => remove('providers', p.id, p.name)}>
                  <Trash2 size={14} />
                </button>
              </Row>
            );
          })}
        </div>
      </Tile>
      <Tile icon={<Plug size={15} />} title={t('MCP connectors')} span={2} right={addBtn('connector')}>
        <div className="core-sys-rows">
          {data.connectors.length === 0 && <div className="core-gpu-empty">{t('Empty')}</div>}
          {data.connectors.map((c) => (
            <Row key={c.id} label={<b>{c.name}</b>}>
              <span className="st-mono">{c.url}</span>
              <HealthState h={c.health} connector />
              <button type="button" className="st-icon-btn ghost" data-tip={t('Remove')} aria-label={t('Remove')} onClick={() => remove('connectors', c.id, c.name)}>
                <Trash2 size={14} />
              </button>
            </Row>
          ))}
        </div>
      </Tile>
      {services.length > 0 && data.apps.length > 0 && (
        <Tile icon={<LayoutGrid size={15} />} title={t('Plugins')} span={4} flush>
          <div className="core-sys-scroll core-ai-need">
            <Table className="core-sys-table core-ai-access">
              <thead>
                <tr>
                  <th />
                  {services.map((s) => (
                    <th key={s.id}>{s.name}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {data.apps.map((a) => {
                  const Icon = appIcon(a.icon);
                  return (
                    <tr key={a.id}>
                      <td>
                        <span className="core-gpu-who">
                          <span className="ic">
                            <Icon size={14} />
                          </span>
                          <b>{plainName(a.name)}</b>
                        </span>
                      </td>
                      {services.map((s) => {
                        const k = `a:${a.id}/${s.id}`;
                        const on = sent[k] ?? (data.access[a.id] ?? []).includes(s.id);
                        return (
                          <td key={s.id}>
                            <Switch checked={on} onChange={(v) => void send(k, v, 'PUT', '/api/ai/access', { app: a.id, service: s.id, on: v })} />
                          </td>
                        );
                      })}
                    </tr>
                  );
                })}
              </tbody>
            </Table>
          </div>
        </Tile>
      )}
      {add === 'provider' && <AddProvider onClose={() => setAdd('')} reload={reload} />}
      {add === 'connector' && <AddConnector onClose={() => setAdd('')} reload={reload} />}
    </Bento>
  );
}

// ---------- La page ----------

export function AiPage() {
  const [fast, setFast] = useState(false);
  const res = useResource<AiData>('/api/ai', 'ai', { ms: fast ? 1000 : 4000 });
  const data = res.data;
  const busy = !!data && (data.plugins.some((p) => p.needs.some((n) => n.models.some((m) => m.state === 'dl'))) || Object.values(data.runtimes).some((r) => r.progress != null));
  if (busy !== fast) setFast(busy);
  const [tab, setTab] = useRememberedTab<'local' | 'services'>('ia', 'local', ['local', 'services']);
  const models = data?.plugins.reduce((s, p) => s + p.needs.reduce((s2, n) => s2 + n.models.length, 0), 0);
  const gpu = data?.gpu;
  return (
    <Ctx.Provider value={{ data, reload: res.reload }}>
      <PageHero
        icon={<BrainCircuit size={26} />}
        title={t('AI')}
        actions={
          gpu && (
            <button type="button" className="st-btn core-ai-free" onClick={() => navigate('/reglages/gpu')}>
              <GpuIcon size={14} /> {shortGpu(gpu.name)}
              {gpu.freeMb != null && ` · ${t('{n} GB free', { n: go(gpu.freeMb, lang()) })}`} <ChevronRight size={14} />
            </button>
          )
        }
        tabs={[
          { id: 'local', label: t('Local models'), count: models },
          { id: 'services', label: t('Services') },
        ]}
        value={tab}
        onTab={(v) => setTab(v as 'local' | 'services')}
      />
      {tab === 'local' ? <LocalModels /> : <Services />}
    </Ctx.Provider>
  );
}
