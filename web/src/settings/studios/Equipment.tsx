// L'équipement d'un studio : combien de caméras, d'entrées son, de Calls, de canaux Graphics, de places… Chaque
// nombre fait les cartes de Caméras et d'Audio et les ports de Flux ; ce qui n'a pas encore de source se voit.
import type { ComponentType } from 'react';
import { Armchair, AudioLines, HardDrive, Laptop, Layers, Minus, Monitor, Phone, Plus, Video } from 'lucide-react';
import { confirmDialog, t, tn } from '@strata/ui';
import type { Graph } from '../routing/model';
import { callOf, countOf, dropMics, LINE_NAME, linesOf, losing, mostOf, newId, type Gear, type LineKind, type StudioDoc } from './model';
import { setPlaces } from './Set';
import { screenSpot } from './plateau/set';

type Icon = ComponentType<{ size?: number }>;
const GEAR: { id: Gear; icon: Icon; label: () => string }[] = [
  { id: 'cameras', icon: Video, label: () => t('Cameras') },
  { id: 'audio', icon: AudioLines, label: () => t('Audio inputs') },
  { id: 'call', icon: Phone, label: () => 'Calls' },
  { id: 'graphics', icon: Layers, label: () => t('Graphics channels') },
  { id: 'places', icon: Armchair, label: () => t('Places at the table') },
  { id: 'other', icon: Laptop, label: () => t('Other sources') },
  { id: 'screens', icon: Monitor, label: () => t('Set screens') },
  { id: 'recorders', icon: HardDrive, label: () => t('Recorders') },
];
const USUAL: Record<Gear, string> = { ...LINE_NAME, cameras: 'Camera {n}', places: 'Place {n}', screens: 'Screen {n}', recorders: 'HyperDeck {n}' };
const usual = (k: Gear) => (n: number) => t(USUAL[k], { n });
const isLine = (k: Gear): k is LineKind => k in LINE_NAME;

/** Un nom de départ que personne n'a : « Caméra 3 ». */
function named(k: Gear, l: { name: string }[]) {
  let n = l.length + 1;
  while (l.some((x) => x.name === usual(k)(n))) n++;
  return usual(k)(n);
}

/** Le premier canal de Strata Call que rien ne prend. */
function freeCall(g: Graph, taken: string[]): string {
  const call = g.nodes.find((n) => n.type === 'plugin' && n.plugin === 'call');
  const used = new Set([...g.links.filter((l) => l.to.startsWith('i:')).map((l) => l.from), ...taken]);
  return (call?.type === 'plugin' && call.outputs.find((o) => /^\d+$/.test(callOf(o.port)) && !used.has(o.port))?.port) || '';
}

function more(x: StudioDoc, k: Gear, g: Graph, taken: string[]) {
  if (k === 'cameras') x.cameras.push({ id: newId('c'), kind: 'ptz', name: named(k, x.cameras), address: '', port: 0, user: '', password: '', x: 0, z: 0, h: 0, source: '' });
  else if (k === 'places') setPlaces(x, x.set.table.places.length + 1);
  else if (k === 'screens') x.set.screens.push({ id: newId('e'), name: named(k, x.set.screens), back: '', ...screenSpot(x.set.screens.length) });
  else if (k === 'recorders') x.recorders.push({ id: newId('r'), kind: 'hyperdeck', name: named(k, x.recorders), address: '', user: '', password: '', records: 'pgm', aux: 0 });
  // Les canaux de Strata Call se valent : le premier libre.
  else x.lines?.push({ id: newId('l'), kind: k, name: named(k, linesOf(x, k)), first: 0, last: 0, source: k === 'call' ? freeCall(g, taken) : '' });
}

function less(x: StudioDoc, k: Gear) {
  if (k === 'cameras' || k === 'recorders') x[k].pop();
  else if (k === 'places') setPlaces(x, x.set.table.places.length - 1);
  else if (k === 'screens') x.set.screens.pop();
  else x.lines = (x.lines ?? []).filter((l) => l !== linesOf(x, k).at(-1));
  dropMics(x);
}

export function Equipment({ s, all, edit, g }: { s: StudioDoc; all: StudioDoc[]; edit: (fn: (s: StudioDoc) => void) => void; g: Graph }) {
  const taken = all.flatMap((x) => (x.lines ?? []).map((l) => l.source));
  const says = (k: Gear): [string, boolean?] => {
    const n = countOf(s, k);
    if (k === 'places') return [t('Around the table')];
    if (k === 'recorders') return [t('On top of the server')];
    const l = k === 'cameras' ? s.cameras : k === 'screens' ? s.set.screens : linesOf(s, k as LineKind);
    if (!n) return [t('gear|None')];
    const names = l.map((x) => x.name).join(', ');
    if (k === 'screens') return [names];
    const bare = l.filter((x) => 'source' in x && !x.source).length;
    if (bare) return [tn(bare, '{n} to link', '{n} to link'), true];
    return [k === 'other' ? names : k === 'cameras' || k === 'audio' ? t('gear|All linked') : t('All linked')];
  };
  const drop = async (k: Gear) => {
    const name = losing(s, k, usual(k));
    if (name && !(await confirmDialog({ title: t('Remove {name}?', { name }), message: t('Its settings and its link go with it.'), confirm: t('Remove'), danger: true }))) return;
    edit((x) => less(x, k));
  };
  return (
    <div className="eq-l">
      {GEAR.filter((x) => s.lines || !isLine(x.id)).map(({ id, icon: I, label }) => {
        const n = countOf(s, id);
        const [text, warn] = says(id);
        return (
          <article key={id} className="eq">
            <header>
              <I size={18} />
              <b>{label()}</b>
            </header>
            <div className="eq-n">
              <button type="button" aria-label={t('One less: {name}', { name: label() })} disabled={n <= (id === 'places' ? 1 : 0)} onClick={() => void drop(id)}>
                <Minus size={16} />
              </button>
              <strong>{n}</strong>
              <button type="button" aria-label={t('One more: {name}', { name: label() })} disabled={n >= mostOf(s, id)} onClick={() => edit((x) => more(x, id, g, taken))}>
                <Plus size={16} />
              </button>
            </div>
            <small className={warn ? 'warn' : ''} title={text}>
              {text}
            </small>
          </article>
        );
      })}
    </div>
  );
}
