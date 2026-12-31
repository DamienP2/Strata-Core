// Les pièces communes aux onglets d'un studio : l'en-tête avec son nombre, la carte et son image en direct, le bouton
// « Tester » et sa réponse.
import { useEffect, useRef, useState, type ComponentType, type ReactNode } from 'react';
import { Check, CircleAlert, Minus, PlugZap, Plus } from 'lucide-react';
import { Button, confirmDialog, Segmented, t } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { FlowPill } from '../flowState';
import { Preview } from '../hardware/Inputs';
import type { Graph } from '../routing/model';
import { addPlayer, callOf, countOf, dropMics, dropPlayer, LINE_NAME, linesOf, losing, MOST, newId, noNet, type Gear, type Live, type Plug, type StudioDoc } from './model';
import { screenSpot } from './plateau/set';

export type Edit = (fn: (s: StudioDoc) => void) => void;
export type Icon = ComponentType<{ size?: number }>;
/** Ce que reçoit chaque onglet ; `saved` : le plugin connaît ce studio. */
export interface Tab {
  s: StudioDoc;
  edit: Edit;
  g: Graph;
  live: Live | null;
  app: string;
  saved: boolean;
  all: StudioDoc[];
}

// ---------- Le nombre ----------

const USUAL: Record<Gear, string> = { ...LINE_NAME, cameras: 'Camera {n}', screens: 'Screen {n}', recorders: 'Recorder {n}' };
const usual = (k: Gear) => (n: number) => t(USUAL[k], { n });

/** Un nom de départ que personne n'a : « Caméra 3 ». */
function named(k: Gear, l: { name: string }[]) {
  let n = l.length + 1;
  while (l.some((x) => x.name === usual(k)(n))) n++;
  return usual(k)(n);
}

/** Le premier canal de Strata Call que rien ne prend. */
function freeCall(g: Graph, all: StudioDoc[]): string {
  const call = g.nodes.find((n) => n.type === 'plugin' && n.plugin === 'call');
  const used = new Set([...g.links.filter((l) => l.to.startsWith('i:')).map((l) => l.from), ...all.flatMap((x) => (x.lines ?? []).map((l) => l.source))]);
  return (call?.type === 'plugin' && call.outputs.find((o) => /^\d+$/.test(callOf(o.port)) && !used.has(o.port))?.port) || '';
}

function more(x: StudioDoc, k: Gear, g: Graph, all: StudioDoc[]) {
  if (k === 'cameras') x.cameras.push({ id: newId('c'), kind: 'ptz', name: named(k, x.cameras), address: '', port: 0, user: '', password: '', x: 0, z: 0, h: 0, source: '' });
  else if (k === 'screens') x.set.screens.push({ id: newId('e'), name: named(k, x.set.screens), back: '', net: noNet(), ...screenSpot(x.set.screens.length) });
  else if (k === 'recorders') x.recorders.push({ id: newId('r'), kind: 'air', name: named(k, x.recorders), channel: '', profile: '', address: '', user: '', password: '', records: 'pgm', aux: 0 });
  else if (k === 'player') addPlayer(x, named(k, x.players));
  // Les canaux de Strata Call se valent : le premier libre.
  else x.lines = [...(x.lines ?? []), { id: newId('l'), kind: k, name: named(k, linesOf(x, k)), first: 0, last: 0, source: k === 'call' ? freeCall(g, all) : '' }];
}

function less(x: StudioDoc, k: Gear) {
  if (k === 'cameras' || k === 'recorders') x[k].pop();
  else if (k === 'screens') {
    const w = x.set.screens.pop();
    for (const [to, from] of Object.entries(x.sends)) if (w && from.endsWith(`set-${w.id}`)) delete x.sends[to];
  }
  else if (k === 'player') dropPlayer(x);
  else x.lines = (x.lines ?? []).filter((l) => l !== linesOf(x, k).at(-1));
  dropMics(x);
}

function Count({ k, name, s, edit, g, all }: { k: Gear; name: string } & Pick<Tab, 's' | 'edit' | 'g' | 'all'>) {
  const n = countOf(s, k);
  const drop = async () => {
    const lost = losing(s, k, usual(k));
    if (lost && !(await confirmDialog({ title: t('Remove {name}?', { name: lost }), message: t('Its settings and its link go with it.'), confirm: t('Remove'), danger: true }))) return;
    edit((x) => less(x, k));
  };
  return (
    <span className="sx-n">
      <button type="button" aria-label={t('One less: {name}', { name })} disabled={!n} onClick={() => void drop()}>
        <Minus size={15} />
      </button>
      <strong>{n}</strong>
      <button type="button" aria-label={t('One more: {name}', { name })} disabled={n >= MOST[k]} onClick={() => edit((x) => more(x, k, g, all))}>
        <Plus size={15} />
      </button>
    </span>
  );
}

/** Le titre d'un bloc, son nombre s'il se règle, et ce qu'on y fait à droite. */
export function Top({ title, k, tab, children }: { title: string; k?: Gear; tab?: Tab; children?: ReactNode }) {
  return (
    <header className="sx-top">
      <h3>{title}</h3>
      {k && tab && <Count k={k} name={title} {...tab} />}
      <span className="st-spacer" />
      {children}
    </header>
  );
}

// ---------- Les essais ----------

export interface Said {
  ok: boolean;
  text: string;
}
export const tryIt = (studio: string, what: string, id = '', body: unknown = {}) => api<Said>('POST', '/api/studios/test', { studio, what, id, with: body }).catch((e): Said => ({ ok: false, text: friendly(e) }));

/** Qui s'essaie avec « Tout tester » : chaque bouton de l'onglet, l'un après l'autre. */
const waiting = new Set<() => Promise<void>>();
export const TestAll = () => {
  const [busy, setBusy] = useState(false);
  const run = async () => {
    setBusy(true);
    await Promise.all([...waiting].map((f) => f()));
    setBusy(false);
  };
  return (
    <Button size="sm" icon={<PlugZap size={14} />} disabled={busy} onClick={() => void run()}>
      {busy ? t('Testing…') : t('Test all')}
    </Button>
  );
};

export function Answer({ said }: { said: Said | null }) {
  if (!said?.text) return null;
  return (
    <small className={`sx-said ${said.ok ? 'ok' : 'ko'}`} role="status">
      {said.ok ? <Check size={13} /> : <CircleAlert size={13} />}
      {said.text}
    </small>
  );
}

/** « Tester », et ce que l'appareil a répondu ; la réponse s'en va quand ses réglages changent. */
export function Test({ tab, what, id = '', body = {}, label, off, solo, children }: { tab: Pick<Tab, 's' | 'saved'>; what: string; id?: string; body?: unknown; label?: string; off?: boolean; solo?: boolean; children?: ReactNode }) {
  const [said, setSaid] = useState<Said | null>(null);
  const [busy, setBusy] = useState(false);
  const key = JSON.stringify(body);
  useEffect(() => setSaid(null), [key]);
  const run = async () => {
    setBusy(true);
    setSaid(await tryIt(tab.s.id, what, id, body));
    setBusy(false);
  };
  const last = useRef(run);
  last.current = run;
  const no = off || !tab.saved;
  useEffect(() => {
    if (no || solo) return;
    const f = () => last.current();
    waiting.add(f);
    return () => void waiting.delete(f);
  }, [no, solo]);
  return (
    <div className="sx-test">
      <Button size="sm" icon={<PlugZap size={14} />} disabled={no || busy} title={tab.saved ? undefined : t('Save the studio first')} onClick={() => void run()}>
        {busy ? t('Testing…') : (label ?? t('Test'))}
      </Button>
      {children}
      <Answer said={said} />
    </div>
  );
}

// ---------- Les cartes ----------

/** L'image en direct d'un port du Routage (null : il n'en a pas). */
export function picOf(g: Graph, port: string): string | null {
  const out = /^o:([^/]+)\/ch:(.+)$/.exec(port);
  if (out) return `/api/sources/preview.jpg?source=${encodeURIComponent(`plugin/${out[1]}/${out[2]}`)}`;
  const n = g.nodes.find((x) => x.id === port);
  return (n?.type === 'source' && n.preview) || null;
}

/** L'image d'une carte : la source en direct, son numéro, son état. */
export function Shot({ src, n, pill, icon: I, tall, children }: { src: string | null; n?: ReactNode; pill?: ReactNode; icon: Icon; tall?: boolean; children?: ReactNode }) {
  return (
    <div className={`sx-shot${tall ? ' tall' : ''}`}>
      <span className="sd-pic">
        <I size={24} />
      </span>
      {src && <Preview src={src} on empty="" />}
      {children}
      {n !== undefined && <em className="sd-n">{n}</em>}
      {pill && <span className="sd-link">{pill}</span>}
      {src && (
        <span className="sx-live">
          <i />
          {t('Live')}
        </span>
      )}
    </div>
  );
}

export function Card({ shot, children }: { shot: ReactNode; children: ReactNode }) {
  return (
    <article className="sx-card">
      {shot}
      <div className="sx-body">{children}</div>
    </article>
  );
}

/** Le nom d'une carte, et un choix à côté. */
export function Name({ value, onChange, children }: { value: string; onChange: (v: string) => void; children?: ReactNode }) {
  return (
    <div className="sd-row">
      <input aria-label={t('Name')} value={value} maxLength={60} onChange={(e) => onChange(e.target.value)} />
      {children}
    </div>
  );
}

/** Strata Air, ou du matériel. */
export const By = ({ air, onChange }: { air: boolean; onChange: (air: boolean) => void }) => (
  <Segmented
    value={air ? 'air' : 'gear'}
    options={[
      { value: 'air', label: 'Strata Air' },
      { value: 'gear', label: t('Hardware') },
    ]}
    onChange={(v) => onChange(v === 'air')}
  />
);

export function Seen({ plug }: { plug?: Plug }) {
  return plug ? <FlowPill s={plug.online ? 'active' : 'fault'} cause={plug.online ? '' : t('no answer')} /> : null;
}

/** Une page du studio est ouverte quelque part, ou pas. */
export const Opened = ({ on }: { on: boolean }) => <span className={`core-fl-pill ${on ? 'ok' : ''}`}>{on ? t('studios|Open') : t('studios|Closed')}</span>;

/** Un mot de passe : celui qui est gardé se remplace entier. */
export function Password({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return <input type="password" autoComplete="new-password" value={value} onFocus={(e) => e.target.select()} onChange={(e) => onChange(e.target.value)} />;
}
