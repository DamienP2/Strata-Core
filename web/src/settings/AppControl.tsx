// L'onglet Contrôle d'un plugin (ses ports, puis son API et ses commandes) : le même pour tous, d'après ce qu'il déclare dans sa
// fiche (`[control]`, `[api]`, `[[api.commands]]`, `[[api.vars]]`). Le Core garde les réglages
// (protocoles, ports, adresses permises, retours, périphériques et leurs touches, la clé) et les lui
// donne ; l'état vivant (clients, périphériques ouverts, valeurs) vient du plugin.
// Le contrat : docs/APPLIS.md (« Le contrôle et l'API »).
import { useState, type ReactNode } from 'react';
import { Activity, Cable, Code, Copy, Download, Globe, KeyRound, Keyboard, Lightbulb, Piano, RefreshCw, RotateCw, Settings as Cog, SlidersHorizontal, Usb, Wifi } from 'lucide-react';
import { Dropdown, Modal, Segmented, Switch, confirmDialog, t, tc, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { useResource } from '../resource';
import type { AppInfo } from './Library';

// ---------- Ce que le plugin déclare, ce que le Core garde, ce que le plugin dit ----------

interface ParamDecl {
  id: string;
  name: string;
  type?: string;
  description?: string;
  optional?: boolean;
  choices?: string;
  example?: string;
}
interface CommandDecl {
  id: string;
  group: string;
  name: string;
  description: string;
  http?: string;
  osc?: string;
  tcp?: string;
  body?: string;
  params?: ParamDecl[];
  response?: string;
}
interface VarDecl {
  id: string;
  name: string;
  description: string;
  osc?: string;
}
export interface ApiDecl {
  http?: string;
  events?: string;
  state?: string;
  commands?: CommandDecl[];
  vars?: VarDecl[];
}
export interface ControlDecl {
  osc?: number;
  tcp?: number;
  tsl?: number;
  devices?: string[];
}
interface Proto {
  enabled: boolean;
  port: number;
  allow: string[];
  feedback: string;
  key: boolean;
}
interface KeyAction {
  command: string;
  params: Record<string, string>;
}
interface DeviceConf {
  id: string;
  kind: string;
  name: string;
  enabled: boolean;
  keys: Record<string, KeyAction>;
}
interface Detected {
  id: string;
  kind: string;
  name: string;
  conn: string;
  keys: number;
  path: string;
  heldBy?: string | null;
}
interface Live {
  clients?: Record<string, number>;
  /** Un protocole qui n'écoute pas (port pris…). */
  errors?: Record<string, string>;
  devices?: { id: string; state: 'ok' | 'waiting' | 'error'; keys?: number; error?: string }[];
  vars?: { id: string; decl?: string; scope?: string; value: string; osc?: string }[];
  choices?: Record<string, { value: string; label: string }[]>;
}
interface ControlView {
  api: ApiDecl | null;
  control: ControlDecl | null;
  enabled: boolean;
  protocols: Record<string, Proto>;
  devices: DeviceConf[];
  detected: Detected[];
  key: string;
  live: Live | null;
}
type Conf = Pick<ControlView, 'enabled' | 'protocols' | 'devices'>;
type Apply = (fn: (c: Conf) => Conf) => Promise<boolean>;

/** Ce que le Core garde pour le plugin, et son état vivant (relu quand il dit qu'il a changé). */
export function useControl(id: string, on: boolean) {
  const path = on ? `/api/control/${id}` : null;
  const res = useResource<ControlView>(path, ['control', 'apps'], { quiet: true, ms: 15000 });
  const apply: Apply = async (fn) => {
    const v = res.data;
    if (!v || !path) return false;
    const next = fn(structuredClone({ enabled: v.enabled, protocols: v.protocols, devices: v.devices }));
    res.set({ ...v, ...next });
    try {
      res.set(await api<ControlView>('PUT', path, next));
      return true;
    } catch (e) {
      toast(friendly(e), 'error');
      res.set(v);
      return false;
    }
  };
  return { view: res.data, reload: res.reload, apply };
}

/** Les onglets que le plugin a : Contrôle (des ports ou des périphériques), API. */
export const hasControl = (c?: ControlDecl | null) => !!c && (c.osc !== undefined || c.tcp !== undefined || c.tsl !== undefined || (c.devices?.length ?? 0) > 0);
export const hasApi = (a?: ApiDecl | null) => !!a && (!!a.http || !!a.events || (a.commands?.length ?? 0) > 0 || (a.vars?.length ?? 0) > 0);

// ---------- Petits morceaux ----------

/** Copie, même sans HTTPS (le presse-papiers du navigateur n'y est pas). */
async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    document.execCommand('copy');
    ta.remove();
  }
  toast(t('Copied'));
}

function CopyBtn({ text }: { text: string | (() => Promise<string>) }) {
  return (
    <button
      type="button"
      className="ctl-copy"
      title={t('Copy')}
      aria-label={t('Copy')}
      onClick={(e) => {
        e.stopPropagation();
        void (typeof text === 'string' ? copyText(text) : text().then(copyText, (err) => toast(friendly(err), 'error')));
      }}
    >
      <Copy size={13} />
    </button>
  );
}

const fullKey = (id: string) => api<{ key: string }>('GET', `/api/control/${id}/key`).then((r) => r.key);

function BottomTabs({ items, value, onChange, label }: { items: { id: string; label: string; n?: number }[]; value: string; onChange: (v: string) => void; label: string }) {
  return (
    <nav className="core-bottom-tabs" aria-label={label}>
      {items.map((x) => (
        <button key={x.id} type="button" className={value === x.id ? 'on' : undefined} aria-pressed={value === x.id} onClick={() => onChange(x.id)}>
          {x.label}
          {x.n !== undefined && <small>{x.n}</small>}
        </button>
      ))}
    </nav>
  );
}

function State({ dot, text }: { dot: '' | 'ok' | 'bad'; text: string }) {
  return (
    <span className="ctl-state">
      <span className={`st-dot ${dot}`} />
      {text}
    </span>
  );
}

const PROTO_ICON: Record<string, ReactNode> = { http: <Globe size={15} />, ws: <Activity size={15} />, osc: <Wifi size={15} />, tcp: <Cable size={15} />, tsl: <Lightbulb size={15} /> };
const protoName = (p: string) => ({ http: 'HTTP', ws: 'WebSocket', osc: 'OSC', tcp: tc('ctl', 'TCP text'), tsl: 'TSL' })[p] ?? p.toUpperCase();
/** Les ports qu'il écoute lui-même : réglés ici. */
const LISTENS = ['osc', 'tcp', 'tsl'] as const;
const listens = (p: string) => (LISTENS as readonly string[]).includes(p);
/** Le port d'un protocole qu'il écoute : `UDP 9000`. */
const portLabel = (p: string, port: number) => `${p === 'tcp' ? 'TCP' : 'UDP'} ${port}`;
const KINDS: { kind: string; label: () => string; icon: ReactNode }[] = [
  { kind: 'usb', label: () => 'USB', icon: <Keyboard size={15} /> },
  { kind: 'midi', label: () => 'MIDI', icon: <Piano size={15} /> },
  { kind: 'gpi', label: () => 'GPI', icon: <Cable size={15} /> },
  { kind: 'net', label: () => t('Network'), icon: <Wifi size={15} /> },
];

/** Le port des requêtes HTTP : celui de l'adresse du plugin (le Core les relaie). */
function webPort(url: string) {
  try {
    const u = new URL(url);
    return u.port || (u.protocol === 'https:' ? '443' : '80');
  } catch {
    return '';
  }
}
const joinUrl = (base: string, path: string) => base.replace(/\/+$/, '') + path;
const wsUrl = (u: string) => u.replace(/^http/, 'ws');

/** L'état d'un protocole : coupé, en erreur, ses clients. */
function protoState(view: ControlView, p: string): { dot: '' | 'ok' | 'bad'; text: string } {
  const pr = view.protocols[p];
  if (!view.enabled || !pr?.enabled) return { dot: '', text: tc('ctl', 'Off') };
  const err = view.live?.errors?.[p];
  if (err) return { dot: 'bad', text: err };
  const n = view.live?.clients?.[p];
  if (n === undefined) return { dot: '', text: t('Waiting') };
  if (n === 0 && listens(p)) return { dot: '', text: t('Waiting') };
  return { dot: n > 0 ? 'ok' : '', text: n === 1 ? t('1 connected') : t('{n} connected', { n }) };
}

// ---------- La fenêtre d'un protocole ----------

function ProtoModal({ app, view, p, apply, onClose }: { app: AppInfo; view: ControlView; p: string; apply: Apply; onClose: () => void }) {
  const pr = view.protocols[p];
  const [port, setPort] = useState(String(pr.port || ''));
  const [allow, setAllow] = useState(pr.allow.join(', '));
  const [feedback, setFeedback] = useState(pr.feedback);
  const [key, setKey] = useState(pr.key);
  const own = listens(p);
  const save = async () => {
    const ok = await apply((c) => {
      const cur = c.protocols[p] ?? pr;
      c.protocols = {
        ...c.protocols,
        [p]: {
          ...cur,
          port: own ? Number(port) || 0 : 0,
          allow: allow
            .split(/[\s,;]+/)
            .map((x) => x.trim())
            .filter(Boolean),
          feedback: p === 'osc' ? feedback.trim() : '',
          key,
        },
      };
      return c;
    });
    if (ok) onClose();
  };
  return (
    <Modal
      title={protoName(p)}
      icon={PROTO_ICON[p]}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary">
            {t('Save')}
          </button>
        </>
      }
    >
      <div className="ctl-form">
        <label>
          {t('Port')}
          <input className="st-input" inputMode="numeric" value={own ? port : webPort(app.url)} disabled={!own} onChange={(e) => setPort(e.target.value.replace(/\D/g, ''))} />
        </label>
        {p === 'osc' && (
          <label>
            {t('Feedback to')}
            <input className="st-input" value={feedback} placeholder={t('address:port')} onChange={(e) => setFeedback(e.target.value)} />
          </label>
        )}
        <label>
          {t('Allowed addresses')}
          <input className="st-input" value={allow} placeholder={tc('fem', 'All')} onChange={(e) => setAllow(e.target.value)} />
        </label>
        {!own && (
          <label className="ctl-inline">
            <Switch checked={key} onChange={setKey} /> {t('Key required')}
          </label>
        )}
      </div>
    </Modal>
  );
}

// ---------- Contrôle ----------

interface CtlRow {
  key: string;
  kind: string;
  name: string;
  conn: string;
  dot: '' | 'ok' | 'bad';
  state: string;
  on: boolean;
  /** Ne peut pas être allumé ici (une autre appli le tient). */
  locked?: boolean;
  proto?: string;
  keys?: number;
}

function deviceRows(view: ControlView): CtlRow[] {
  const kinds = view.control?.devices ?? [];
  const out: CtlRow[] = [];
  for (const k of kinds) {
    const ids = [...new Set([...view.detected.filter((d) => d.kind === k).map((d) => d.id), ...view.devices.filter((d) => d.kind === k).map((d) => d.id)])];
    for (const id of ids) {
      const det = view.detected.find((d) => d.id === id);
      const conf = view.devices.find((d) => d.id === id);
      const on = !!conf?.enabled;
      const live = view.live?.devices?.find((d) => d.id === id);
      const held = !on && det?.heldBy ? det.heldBy : null;
      let dot: CtlRow['dot'] = 'ok';
      let state = t('Connected');
      if (!det) [dot, state] = ['bad', t('Absent')];
      else if (held) [dot, state] = ['', held];
      else if (on && live?.state === 'error') [dot, state] = ['bad', live.error ?? t('Error')];
      else if (on && live?.state !== 'ok') [dot, state] = ['', t('Waiting')];
      out.push({ key: id, kind: k, name: det?.name ?? conf?.name ?? id, conn: det?.conn ?? k.toUpperCase(), dot, state, on, locked: !!held, keys: live?.keys ?? det?.keys ?? 0 });
    }
  }
  return out;
}

export function ControlTab({ app, view, apply, reload, embedded }: { app: AppInfo; view: ControlView; apply: Apply; reload: () => Promise<unknown>; embedded?: boolean }) {
  const [kind, setKind] = useState('all');
  const [proto, setProto] = useState<string | null>(null);
  const [assign, setAssign] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const rows: CtlRow[] = [
    ...deviceRows(view),
    ...LISTENS.filter((p) => view.protocols[p]).map((p) => {
      const s = protoState(view, p);
      return { key: p, kind: 'net', name: p === 'tcp' ? 'TCP' : protoName(p), conn: portLabel(p, view.protocols[p].port), dot: s.dot, state: s.text, on: view.enabled && view.protocols[p].enabled, proto: p };
    }),
  ];
  const kinds = KINDS.filter((k) => (k.kind === 'net' ? rows.some((r) => r.kind === 'net') : (view.control?.devices ?? []).includes(k.kind)));
  const shown = rows.filter((r) => kind === 'all' || r.kind === kind);
  const setDevice = (r: CtlRow, on: boolean) =>
    apply((c) => {
      const d = c.devices.find((x) => x.id === r.key);
      if (d) d.enabled = on;
      else c.devices.push({ id: r.key, kind: r.kind, name: r.name, enabled: on, keys: {} });
      return c;
    });
  const setProtoOn = (p: string, on: boolean) =>
    apply((c) => {
      c.protocols = { ...c.protocols, [p]: { ...view.protocols[p], enabled: on } };
      if (on) c.enabled = true;
      return c;
    });
  const scan = async () => {
    setScanning(true);
    try {
      await reload();
    } finally {
      setScanning(false);
    }
  };
  const dev = assign ? rows.find((r) => r.key === assign) : undefined;
  return (
    <>
      {(view.control?.devices?.length ?? 0) > 0 && (
        <div className="ctl-bar">
          <span className="st-spacer" />
          <button type="button" className="st-btn small" disabled={scanning} onClick={() => void scan()}>
            <RefreshCw size={13} /> {t('Detect')}
          </button>
        </div>
      )}
      <div className="acc-wrap ctl-fill">
        <table className="acc-tbl ctl-tbl">
          <thead>
            <tr>
              <th>{t('Interface')}</th>
              <th className="l">{t('Connection')}</th>
              <th className="l">{t('State')}</th>
              <th />
              <th>{tc('ctl', 'Active')}</th>
            </tr>
          </thead>
          <tbody>
            {kinds
              .filter((k) => shown.some((r) => r.kind === k.kind))
              .map((k) => [
                <tr key={`g-${k.kind}`} className="grp">
                  <td colSpan={5}>{k.label()}</td>
                </tr>,
                ...shown
                  .filter((r) => r.kind === k.kind)
                  .map((r) => (
                    <tr key={r.key} className={r.on ? undefined : 'off'}>
                      <td>
                        <span className="acc-srcname">
                          <span className="acc-ico">{r.kind === 'usb' ? <Usb size={15} /> : k.icon}</span>
                          <b>{r.name}</b>
                        </span>
                      </td>
                      <td className="l ctl-code">{r.conn}</td>
                      <td className="l">
                        <State dot={r.dot} text={r.state} />
                      </td>
                      <td className="ctl-act">
                        {r.proto ? (
                          <button type="button" className="st-btn small" onClick={() => setProto(r.proto!)}>
                            <Cog size={13} /> {t('Settings')}
                          </button>
                        ) : (
                          <button type="button" className="st-btn small" disabled={!r.keys || !(view.api?.commands?.length ?? 0)} onClick={() => setAssign(r.key)}>
                            <SlidersHorizontal size={13} /> {t('Assign')}
                          </button>
                        )}
                      </td>
                      <td>
                        <Switch checked={r.on} disabled={r.locked} onChange={(on) => void (r.proto ? setProtoOn(r.proto, on) : setDevice(r, on))} />
                      </td>
                    </tr>
                  )),
              ])}
          </tbody>
        </table>
      </div>
      {!embedded && <BottomTabs
        label={t('Control')}
        value={kind}
        onChange={setKind}
        items={[{ id: 'all', label: tc('ctl', 'All'), n: rows.length }, ...kinds.map((k) => ({ id: k.kind, label: k.label(), n: rows.filter((r) => r.kind === k.kind).length }))]}
      />}
      {proto && <ProtoModal app={app} view={view} p={proto} apply={apply} onClose={() => setProto(null)} />}
      {dev && <AssignModal view={view} row={dev} apply={apply} onClose={() => setAssign(null)} />}
    </>
  );
}

/** L'onglet Contrôle d'un plugin : ses ports (`[control]`) en haut, son API et ses commandes
 * (`[api]`) dessous. */
export function ControlPage({ app, view, apply, reload, control, api: apiOn }: { app: AppInfo; view: ControlView; apply: Apply; reload: () => Promise<unknown>; control: boolean; api: boolean }) {
  return (
    <>
      {control && (
        <>
          <h3 className="ctl-h">{t('Ports')}</h3>
          <ControlTab app={app} view={view} apply={apply} reload={reload} embedded />
        </>
      )}
      {apiOn && <ApiTab app={app} view={view} apply={apply} reload={reload} stacked skip={control ? ['osc', 'tcp'] : []} />}
    </>
  );
}

/** Les touches d'un périphérique : chacune lance une commande du plugin, avec ses paramètres. */
function AssignModal({ view, row, apply, onClose }: { view: ControlView; row: CtlRow; apply: Apply; onClose: () => void }) {
  const [sel, setSel] = useState(0);
  const commands = view.api?.commands ?? [];
  const conf = view.devices.find((d) => d.id === row.key);
  const keys = conf?.keys ?? {};
  const cur = keys[String(sel)];
  const cmd = commands.find((c) => c.id === cur?.command);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const setKey = (k: number, a: KeyAction | null) =>
    apply((c) => {
      let d = c.devices.find((x) => x.id === row.key);
      if (!d) {
        d = { id: row.key, kind: row.kind, name: row.name, enabled: false, keys: {} };
        c.devices.push(d);
      }
      const next = { ...d.keys };
      if (a) next[String(k)] = a;
      else delete next[String(k)];
      d.keys = next;
      return c;
    });
  const choose = (k: number) => {
    setSel(k);
    setDraft({});
  };
  const param = (p: ParamDecl) => {
    const v = draft[p.id] ?? cur?.params[p.id] ?? '';
    const list = p.choices ? view.live?.choices?.[p.choices] : undefined;
    const put = (x: string) => cur && void setKey(sel, { ...cur, params: { ...cur.params, [p.id]: x } });
    return (
      <label key={p.id}>
        {p.name}
        {list ? (
          <Dropdown value={v} options={[{ value: '', label: '—' }, ...list]} onChange={put} />
        ) : (
          <input
            className="st-input"
            value={v}
            placeholder={p.example}
            onChange={(e) => setDraft((d) => ({ ...d, [p.id]: e.target.value }))}
            onBlur={() => draft[p.id] !== undefined && put(draft[p.id])}
          />
        )}
      </label>
    );
  };
  return (
    <Modal
      wide
      title={row.name}
      icon={row.kind === 'usb' ? <Usb size={16} /> : row.kind === 'midi' ? <Piano size={16} /> : <Cable size={16} />}
      onClose={onClose}
      footer={
        <button type="button" className="st-btn" onClick={onClose}>
          {t('Close')}
        </button>
      }
    >
      <div className="ctl-assign">
        <div className="ctl-keys">
          {Array.from({ length: row.keys ?? 0 }, (_, i) => {
            const a = keys[String(i)];
            const c = a && commands.find((x) => x.id === a.command);
            return (
              <button key={i} type="button" className={`ctl-key${c ? ' set' : ''}${sel === i ? ' on' : ''}`} onClick={() => choose(i)}>
                {c ? c.name : i + 1}
              </button>
            );
          })}
        </div>
        <div className="ctl-side">
          <b>{t('Key {n}', { n: sel + 1 })}</b>
          <label>
            {t('Action')}
            <Dropdown
              value={cur?.command ?? ''}
              options={[{ value: '', label: '—' }, ...commands.map((c) => ({ value: c.id, label: c.name, group: c.group }))]}
              onChange={(v) => void setKey(sel, v ? { command: v, params: v === cur?.command ? cur.params : {} } : null)}
            />
          </label>
          {cmd?.params?.map(param)}
        </div>
      </div>
    </Modal>
  );
}

// ---------- API ----------

/** Un exemple : chaque `{paramètre}` remplacé par sa valeur d'exemple. */
function fill(s: string, params: ParamDecl[] = []) {
  return s.replace(/\{([a-z0-9_]+)\}/g, (all, n) => params.find((p) => p.id === n)?.example ?? all);
}

export function ApiTab({ app, view, apply, reload, stacked, skip = [] }: {
  app: AppInfo;
  view: ControlView;
  apply: Apply;
  reload: () => Promise<unknown>;
  /** Tout l'un sous l'autre (connexion, commandes, retours), sans onglets du bas. */
  stacked?: boolean;
  /** Les protocoles déjà montrés au-dessus (les ports). */
  skip?: string[];
}) {
  const [tab, setTab] = useState<'conn' | 'cmd' | 'vars'>('conn');
  const [proto, setProto] = useState<string | null>(null);
  const [cmd, setCmd] = useState<CommandDecl | null>(null);
  const a = view.api ?? {};
  const commands = a.commands ?? [];
  const base = a.http ? joinUrl(app.url, a.http) : '';
  const vars = view.live?.vars ?? (a.vars ?? []).map((v) => ({ id: v.id, decl: v.id, scope: '', value: '—', osc: v.osc }));
  const renew = async () => {
    if (!(await confirmDialog({ title: t('Make a new key?'), message: t('The current key stops working.'), confirm: t('New key'), danger: true }))) return;
    try {
      await api('POST', `/api/control/${app.id}/key`);
      await reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  let conn: ReactNode = null;
  {
    const list = ['http', 'ws', 'osc', 'tcp'].filter((p) => view.protocols[p] && !skip.includes(p));
    const port = (p: string) =>
      p === 'http' ? `TCP ${webPort(app.url)}` : p === 'ws' ? `TCP ${webPort(app.url)} · ${a.events ?? ''}` : `${p === 'osc' ? 'UDP' : 'TCP'} ${view.protocols[p].port}`;
    conn = (
      <>
        <div className="ctl-apibar">
          <div>
            <Switch checked={view.enabled} onChange={(on) => void apply((c) => ({ ...c, enabled: on }))} />
            <b>API</b>
          </div>
          <div>
            {base && (
              <>
                <small>{t('Address')}</small>
                <span className="ctl-code ctl-ellip">{base}</span>
                <CopyBtn text={base} />
              </>
            )}
          </div>
          <div>
            <KeyRound size={14} />
            <span className="ctl-code">{view.key}</span>
            <CopyBtn text={() => fullKey(app.id)} />
            <button type="button" className="st-btn small" onClick={() => void renew()}>
              <RotateCw size={13} /> {t('New key')}
            </button>
          </div>
        </div>
        {list.length > 0 && (
          <div className="acc-wrap">
            <table className="acc-tbl ctl-tbl">
              <thead>
                <tr>
                  <th>{t('Protocol')}</th>
                  <th className="l">{t('Port')}</th>
                  <th className="l">{t('Feedback to')}</th>
                  <th className="l">{t('Allowed addresses')}</th>
                  <th className="l">{t('State')}</th>
                  <th />
                  <th>{tc('ctl', 'Active')}</th>
                </tr>
              </thead>
              <tbody>
                {list.map((p) => {
                  const pr = view.protocols[p];
                  const s = protoState(view, p);
                  return (
                    <tr key={p} className={view.enabled && pr.enabled ? undefined : 'off'}>
                      <td>
                        <span className="acc-srcname">
                          <span className="acc-ico">{PROTO_ICON[p]}</span>
                          <b>{protoName(p)}</b>
                        </span>
                      </td>
                      <td className="l ctl-code">{port(p)}</td>
                      <td className="l ctl-code">{pr.feedback}</td>
                      <td className="l ctl-code">{pr.allow.length ? pr.allow.join(', ') : tc('fem', 'All')}</td>
                      <td className="l">
                        <State dot={s.dot} text={s.text} />
                      </td>
                      <td className="ctl-act">
                        <button type="button" className="st-btn small" onClick={() => setProto(p)}>
                          <Cog size={13} /> {t('Settings')}
                        </button>
                      </td>
                      <td>
                        <Switch
                          checked={pr.enabled}
                          onChange={(on) =>
                            void apply((c) => {
                              c.protocols = { ...c.protocols, [p]: { ...pr, enabled: on } };
                              return c;
                            })
                          }
                        />
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
        <ButtonsCard app={app} view={view} base={base} />
      </>
    );
  }
  let cmds: ReactNode = null;
  if (!stacked || commands.length) {
    const groups = [...new Set(commands.map((c) => c.group))];
    const cols = (['http', 'osc', 'tcp'] as const).filter((k) => commands.some((c) => c[k]));
    const head = (k: (typeof cols)[number]) =>
      k === 'http' ? `HTTP · ${webPort(app.url)}` : k === 'osc' ? `OSC · UDP ${view.protocols.osc?.port ?? ''}` : `TCP · ${view.protocols.tcp?.port ?? ''}`;
    cmds = (
      <div className="acc-wrap ctl-fill">
        <table className="acc-tbl ctl-tbl">
          <thead>
            <tr>
              <th>{t('Command')}</th>
              {cols.map((k) => (
                <th key={k} className="l">
                  {head(k)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {groups.map((g) => [
              <tr key={`g-${g}`} className="grp">
                <td colSpan={cols.length + 1}>{g}</td>
              </tr>,
              ...commands
                .filter((c) => c.group === g)
                .map((c) => {
                  const [verb, path] = (c.http ?? '').split(' ');
                  return (
                    <tr key={c.id} className={`ctl-click${view.enabled ? '' : ' off'}`} onClick={() => setCmd(c)}>
                      <td>{c.name}</td>
                      {cols.map((k) => (
                        <td key={k} className="l">
                          {k === 'http' && c.http ? (
                            <>
                              <span className="ctl-verb">{verb}</span>
                              <span className="ctl-code">{path}</span>
                            </>
                          ) : (
                            <span className="ctl-code">{c[k]}</span>
                          )}
                        </td>
                      ))}
                    </tr>
                  );
                }),
            ])}
          </tbody>
        </table>
      </div>
    );
  }
  let varsT: ReactNode = null;
  if (!stacked || vars.length) {
    varsT = (
      <div className="acc-wrap ctl-fill">
        <table className="acc-tbl ctl-tbl">
          <thead>
            <tr>
              <th>{t('Variable')}</th>
              <th className="l">{t('Description')}</th>
              <th className="l">{t('Channel')}</th>
              <th className="l">{tc('ctl', 'Now')}</th>
              <th className="l">{t('OSC sent')}</th>
            </tr>
          </thead>
          <tbody>
            {vars.map((v) => {
              const d = (a.vars ?? []).find((x) => x.id === (v.decl ?? v.id));
              const name = `$(${app.id}:${v.id})`;
              return (
                <tr key={v.id}>
                  <td>
                    <span className="ctl-code">{name}</span> <CopyBtn text={name} />
                  </td>
                  <td className="l" title={d?.description}>
                    {d?.name ?? ''}
                  </td>
                  <td className="l st-muted">{v.scope}</td>
                  <td className="l ctl-val">{v.value}</td>
                  <td className="l ctl-code">{v.osc ?? d?.osc ?? ''}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    );
  }
  if (stacked) {
    return (
      <>
        <h3 className="ctl-h">API</h3>
        {conn}
        {cmds && <h3 className="ctl-h">{t('Commands')}</h3>}
        {cmds}
        {varsT && <h3 className="ctl-h">{t('State feedback')}</h3>}
        {varsT}
        {proto && <ProtoModal app={app} view={view} p={proto} apply={apply} onClose={() => setProto(null)} />}
        {cmd && <CommandModal view={view} c={cmd} base={base} onClose={() => setCmd(null)} />}
      </>
    );
  }
  const body = tab === 'conn' ? conn : tab === 'cmd' ? cmds : varsT;
  return (
    <>
      {body}
      <BottomTabs
        label="API"
        value={tab}
        onChange={(v) => setTab(v as typeof tab)}
        items={[
          { id: 'conn', label: t('Connection') },
          { id: 'cmd', label: t('Commands'), n: commands.length },
          { id: 'vars', label: t('State feedback'), n: vars.length },
        ]}
      />
      {proto && <ProtoModal app={app} view={view} p={proto} apply={apply} onClose={() => setProto(null)} />}
      {cmd && <CommandModal view={view} c={cmd} base={base} onClose={() => setCmd(null)} />}
    </>
  );
}

/** Ce qu'il faut régler dans Bitfocus Buttons, en OSC ou en HTTP, et un profil à télécharger. */
function ButtonsCard({ app, view, base }: { app: AppInfo; view: ControlView; base: string }) {
  const modes = (['OSC', 'HTTP'] as const).filter((m) => (m === 'OSC' ? !!view.protocols.osc : !!base));
  const [mode, setMode] = useState<'OSC' | 'HTTP'>(modes[0] ?? 'OSC');
  if (!modes.length) return null;
  const a = view.api ?? {};
  const host = location.hostname;
  const osc = view.protocols.osc;
  const back = osc?.feedback.split(':').pop() ?? '';
  const events = a.events ? wsUrl(joinUrl(app.url, a.events)) : '';
  const tail = view.key.slice(-4);
  const rows: [string, string, string | (() => Promise<string>)][] =
    mode === 'OSC'
      ? [
          [t('Module'), 'Generic: OSC', 'Generic: OSC'],
          [t('Host'), host, host],
          [t('Send port'), String(osc?.port ?? ''), String(osc?.port ?? '')],
          [t('Listen port (feedback)'), back || '—', back],
        ]
      : [
          [t('Module'), 'Generic: HTTP', 'Generic: HTTP'],
          [t('Base URL'), base, base],
          [t('Header'), `Authorization: Bearer sk_…${tail}`, () => fullKey(app.id).then((k) => `Authorization: Bearer ${k}`)],
          ...(events ? [[t('Feedback'), events, events] as [string, string, string]] : []),
        ];
  const profile = async () => {
    try {
      const key = await fullKey(app.id);
      const doc = {
        format: 'strata-control-profile',
        version: 1,
        plugin: { id: app.id, name: app.name },
        osc: osc ? { host, port: osc.port, feedback: osc.feedback || null } : null,
        http: base ? { baseUrl: base, headers: { Authorization: `Bearer ${key}` }, events: events || null } : null,
        commands: (a.commands ?? []).map((c) => ({ id: c.id, group: c.group, name: c.name, http: c.http ?? null, osc: c.osc ?? null, tcp: c.tcp ?? null, params: c.params ?? [] })),
        variables: (a.vars ?? []).map((v) => ({ id: `$(${app.id}:${v.id})`, name: v.name, osc: v.osc ?? null })),
      };
      const url = URL.createObjectURL(new Blob([JSON.stringify(doc, null, 2)], { type: 'application/json' }));
      const link = document.createElement('a');
      link.href = url;
      link.download = `${app.id}-buttons.json`;
      link.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <section className="ctl-card">
      <header>
        <Keyboard size={15} />
        <span>Bitfocus Buttons</span>
        <span className="st-spacer" />
        {modes.length > 1 && <Segmented value={mode} options={modes.map((m) => ({ value: m, label: m }))} onChange={setMode} />}
        <button type="button" className="st-btn small" onClick={() => void profile()}>
          <Download size={13} /> {t('Profile')}
        </button>
      </header>
      <div className="ctl-rows">
        {rows.map(([l, v, c]) => (
          <div key={l} className="ctl-row">
            <span>{l}</span>
            <span className="ctl-code">{v}</span>
            {c ? <CopyBtn text={c} /> : <span className="ctl-copy-gap" />}
          </div>
        ))}
      </div>
    </section>
  );
}

/** La fiche d'une commande : ses paramètres et un exemple par protocole, à copier. */
function CommandModal({ view, c, base, onClose }: { view: ControlView; c: CommandDecl; base: string; onClose: () => void }) {
  const params = c.params ?? [];
  const tail = view.key.slice(-4);
  const examples: [string, string][] = [];
  if (c.http && base) {
    const [verb, path] = c.http.split(' ');
    const url = joinUrl(base, fill(path, params));
    if (verb === 'WS') examples.push(['WebSocket', `${wsUrl(url)}\nAuthorization: Bearer sk_…${tail}`]);
    else {
      let line = `curl -X ${verb} '${url}' \\\n  -H 'Authorization: Bearer sk_…${tail}'`;
      if (c.body) line += ` \\\n  -H 'Content-Type: application/json' \\\n  -d '${fill(c.body, params)}'`;
      examples.push(['HTTP', line]);
    }
  }
  if (c.osc) examples.push([`OSC · ${location.hostname}:${view.protocols.osc?.port ?? ''}`, fill(c.osc, params)]);
  if (c.tcp) examples.push([`TCP · ${location.hostname}:${view.protocols.tcp?.port ?? ''}`, fill(c.tcp, params)]);
  const kind = (p: ParamDecl) => ({ number: t('number'), bool: t('yes / no') })[p.type ?? ''] ?? t('text');
  return (
    <Modal
      wide
      title={c.name}
      icon={<Code size={16} />}
      onClose={onClose}
      footer={
        <button type="button" className="st-btn" onClick={onClose}>
          {t('Close')}
        </button>
      }
    >
      <div className="ctl-form">
        {c.description && <p className="st-muted ctl-desc">{c.description}</p>}
        {params.length > 0 && (
          <div className="acc-wrap">
            <table className="acc-tbl ctl-tbl ctl-ptbl">
              <thead>
                <tr>
                  <th>{t('Parameter')}</th>
                  <th className="l">{t('Type')}</th>
                  <th className="l">{t('Values')}</th>
                </tr>
              </thead>
              <tbody>
                {params.map((p) => (
                  <tr key={p.id}>
                    <td className="ctl-code">{p.optional ? `${p.id}?` : p.id}</td>
                    <td className="l">{kind(p)}</td>
                    <td className="l st-muted ctl-wrap">{p.description || p.name}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {examples.map(([label, text]) => (
          <div key={label} className="ctl-ex">
            <div className="ctl-ex-h">
              <b>{label}</b>
              <CopyBtn text={text} />
            </div>
            <pre>{text}</pre>
          </div>
        ))}
        {c.response && (
          <div className="ctl-ex">
            <div className="ctl-ex-h">
              <b>{t('Response')}</b>
            </div>
            <pre>{c.response}</pre>
          </div>
        )}
      </div>
    </Modal>
  );
}
