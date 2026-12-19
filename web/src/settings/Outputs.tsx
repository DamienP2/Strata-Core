// Flux › Gestion des flux › Sorties : les sorties du serveur d'un type (2110, SDI, NDI, IP ; l'onglet
// du bas, Manage.tsx) et les entrées des plugins (onglet « Plugins »), avec ce qui sort (aperçu), si
// elle envoie, et ce qui l'alimente : le menu de source (Routing.tsx), le seul endroit où il se
// choisit (une source du serveur, ou un canal d'un plugin pour une sortie) ; « — » le retire. En
// attente jusqu'à « Enregistrer ».
// « Nouveau flux » (`AddOutput`, en haut de la page) ouvre la fenêtre de création du type (celle de
// sa page) ; la corbeille supprime une sortie créée (2110, NDI, IP ; pas une sortie SDI).
import { Suspense, lazy, useEffect, useMemo, useState } from 'react';
import { ArrowLeftRight, ChevronDown, Plus, Trash2 } from 'lucide-react';
import { ChangeTag, openContextMenu, t, toast, Table } from '@strata/ui';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { useRevs } from '../resource';
import { KIND_LABEL, loadDests, useDests, useDestsLoaded, useDestsPoll, usePlugins, type DestInfo } from './hardware/Dest';
import { SourcePick, srcOf, useFlashRow, usePluginInputs, type Routes, type Src } from './Routing';
import { inputId } from './routes';
import { Preview } from './hardware/Inputs';
import { useHardware } from './hardware/common';
import { editHw, loadHw, useHw, type HwConfig } from './hardware/store';
import { usePendingStore, type Change } from '../changes/store';
import type { Edit } from '../edits';
import { NoFlow } from './FlowHead';

// Les fenêtres de création, celles des pages de chaque type (chargées avec elles).
const New2110 = lazy(() => import('./hardware/St2110').then((m) => ({ default: m.New2110 })));
const NewNdiOutput = lazy(() => import('./hardware/Ndi').then((m) => ({ default: m.NewNdiOutput })));
const NewStreamOutput = lazy(() => import('./Streams').then((m) => ({ default: m.NewStreamOutput })));

/** Les sorties qu'on crée (et supprime) ici ; une sortie SDI est un connecteur. */
const MADE: DestInfo['kind'][] = ['2110', 'ndi', 'stream'];

/** Un changement du matériel, en attente (lu d'abord s'il ne l'est pas). */
async function editHwLoaded(fn: (x: HwConfig) => void) {
  if (!useHw.getState().draft) await loadHw();
  editHw(fn);
}

/** Supprime une sortie créée (en attente), par la même route que sa page. */
function removeDest(d: DestInfo): Promise<unknown> {
  if (d.kind === 'stream') return import('./Streams').then((m) => m.removeStreamOutput(d.id));
  if (d.kind === 'ndi') {
    const id = d.id.replace(/^ndi:/, '');
    return editHwLoaded((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).filter((y) => y.id !== id)));
  }
  const group = d.id.replace(/^2110:/, '');
  return editHwLoaded((x) => void (x.flows = x.flows.filter((f) => (f.group || f.id) !== group)));
}

/** Les sorties créées (ici ou dans la page de leur type) mais pas encore enregistrées : le serveur ne
 * les connaît pas encore, elles sont montrées tout de suite, marquées. Un flux 2110 : un par groupe,
 * son image ou son premier son (comme le serveur). */
export function pendingDests(list: Change[]): DestInfo[] {
  type O = Record<string, unknown>;
  const added = (kind: string, field: string): O[] =>
    list
      .filter((c) => c.kind === kind && c.key === '')
      .flatMap((c) => c.edits)
      .filter((e) => e.path.length === 2 && e.path[0] === field && typeof e.path[1] === 'object' && e.base === undefined && !!e.value && typeof e.value === 'object')
      .map((e) => e.value as O);
  const row = (x: { id: string; kind: DestInfo['kind']; name: string; enabled: boolean } & Partial<DestInfo>): DestInfo => ({
    plugin: '',
    channel: '',
    channelName: '',
    source: '',
    audioOnly: false,
    used: false,
    fit: [],
    preview: '',
    detail: '',
    tag: '',
    sending: false,
    ...x,
  });
  const out: DestInfo[] = [];
  const flows = added('hardware', 'flows').filter((f) => f.direction === 'output');
  const groupOf = (f: O) => String(f.group || f.id);
  for (const g of [...new Set(flows.map(groupOf))]) {
    const m = flows.filter((f) => groupOf(f) === g);
    const main = m.find((f) => f.essence === 'video') ?? m.find((f) => f.essence === 'audio');
    if (main) out.push(row({ id: `2110:${g}`, kind: '2110', name: String(main.name ?? g), enabled: m.some((f) => f.enabled), audioOnly: main.essence === 'audio', detail: String(main.red ?? '') }));
  }
  for (const o of added('hardware', 'ndiOutputs')) out.push(row({ id: `ndi:${String(o.id)}`, kind: 'ndi', name: String(o.name ?? o.id), enabled: !!o.enabled }));
  for (const o of added('streams', 'outputs')) {
    const url = String(o.url ?? '').toLowerCase();
    out.push(row({ id: String(o.id), kind: 'stream', name: String(o.name ?? o.id), enabled: !!o.enabled, tag: url.includes('://') ? url.split('://')[0].toUpperCase() : '' }));
  }
  return out;
}

/** Les sorties du serveur, puis celles créées en attente (`fresh`). */
export function useAllDests(): { list: DestInfo[]; fresh: Set<string> } {
  const dests = useDests();
  const pending = usePendingStore((x) => x.list);
  return useMemo(() => {
    const fresh = pendingDests(pending).filter((d) => !dests.some((x) => x.id === d.id));
    return { list: [...dests, ...fresh], fresh: new Set(fresh.map((d) => d.id)) };
  }, [dests, pending]);
}

/** « Nouveau flux » d'un type ; depuis « Tous » (`all`), le type se choisit dans un menu. */
export function AddOutput({ kind: tab }: { kind: DestInfo['kind'] | 'all' }) {
  const hw = useHardware();
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<DestInfo['kind']>('2110');
  const kind = tab === 'all' ? picked : tab;
  if (tab !== 'all' && (!MADE.includes(kind) || (kind !== 'stream' && !hw))) return null;
  const close = () => {
    setOpen(false);
    void loadDests();
  };
  const choose = (e: React.MouseEvent) =>
    openContextMenu(
      e,
      MADE.filter((k) => k === 'stream' || hw).map((k) => ({
        label: KIND_LABEL[k] ?? k,
        onClick: () => {
          setPicked(k);
          setOpen(true);
        },
      })),
    );
  return (
    <>
      <button type="button" className="st-btn primary" onClick={(e) => (tab === 'all' ? choose(e) : setOpen(true))}>
        <Plus size={14} /> {t('New flow')}
        {tab === 'all' && <ChevronDown size={14} />}
      </button>
      <Suspense fallback={null}>
        {open && hw && kind === '2110' && <New2110 dir="output" draft={hw[1]} onClose={close} />}
        {open && hw && kind === 'ndi' && <NewNdiOutput taken={(hw[1].ndiOutputs ?? []).map((o) => o.id)} onClose={close} />}
        {open && kind === 'stream' && <NewStreamOutput onClose={close} />}
      </Suspense>
    </>
  );
}

/** Les sorties d'un type (`kind` : celui de `/api/destinations` ; `plugin` : les entrées des
 * plugins ; `all` : tout), chacune avec son menu de source (`r` : le routage, `cat` : les sources). */
export function OutputsList({ kind, r, cat }: { kind: DestInfo['kind'] | 'all' | 'plugin'; r: Routes; cat: Src[] }) {
  useDestsPoll();
  const revs = useRevs(['outputs', 'apps', 'hardware', 'streams']);
  useEffect(() => {
    void loadDests();
  }, [revs]);
  const loaded = useDestsLoaded();
  const { list: dests, fresh } = useAllDests();
  const plugins = usePlugins();
  const inputs = usePluginInputs();
  const rows = kind === 'plugin' ? [] : dests.filter((d) => kind === 'all' || d.kind === kind);
  const ins = kind === 'all' || kind === 'plugin' ? inputs : [];
  const flash = useFlashRow(loaded && r.ready);
  const pluginName = (id: string) => plainName(plugins.find((p) => p.id === id)?.name ?? id);
  const after = async (p: Promise<unknown>) => {
    try {
      await p;
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await loadDests();
  };

  /** Supprimée en attente (le récapitulatif le confirme). */
  const remove = (d: DestInfo) => after(removeDest(d));
  // Les sorties supprimées en attente : marquées jusqu'à l'enregistrement.
  const pending = usePendingStore((x) => x.list);
  const gone = (d: DestInfo) => {
    const del = (kind: string, list: string, id: string) =>
      pending.some((c) => c.kind === kind && c.edits.some((e) => e.path[0] === list && typeof e.path[1] === 'object' && e.path[1].id === id && e.path.length === 2 && e.value === undefined));
    if (d.kind === 'stream') return del('streams', 'outputs', d.id);
    if (d.kind === 'ndi') return del('hardware', 'ndiOutputs', d.id.replace(/^ndi:/, ''));
    const group = d.id.replace(/^2110:/, '');
    return pending.some((c) => c.kind === 'hardware' && c.edits.some((e) => e.path[0] === 'flows' && e.path.length === 2 && e.value === undefined && typeof e.path[1] === 'object' && ((e.base as { group?: string; id?: string } | undefined)?.group || (e.base as { id?: string } | undefined)?.id) === group));
  };
  /** Changée en attente (« Modifié ») : un de ses réglages. */
  const touched = (d: DestInfo) => {
    const ed = (kind: string) => pending.filter((c) => c.kind === kind && c.key === '').flatMap((c) => c.edits);
    const at = (e: Edit, list: string, id: (x: string) => boolean) => e.path[0] === list && typeof e.path[1] === 'object' && id(e.path[1].id);
    if (d.kind === 'stream') return ed('streams').some((e) => at(e, 'outputs', (x) => x === d.id));
    if (d.kind === 'ndi') return ed('hardware').some((e) => at(e, 'ndiOutputs', (x) => `ndi:${x}` === d.id));
    if (d.kind === 'sdi') {
      const [card, n] = d.id.replace(/^sdi:/, '').split('/');
      return ed('hardware').some((e) => e.path[0] === 'cards' && typeof e.path[1] === 'object' && e.path[1].id === card && (e.path.length < 4 || e.path[3] === Number(n) - 1));
    }
    const group = d.id.replace(/^2110:/, '');
    return ed('hardware').some((e) => at(e, 'flows', (x) => x === group || x.startsWith(`${group}-`)));
  };
  /** Son menu de source ; une sortie pas encore enregistrée : rien à y router avant. */
  const use = (d: DestInfo) =>
    fresh.has(d.id) ? (
      <span className="core-gf-none">—</span>
    ) : (
      <div className="core-so-route">
        <SourcePick r={r} cat={cat} id={d.id} out={d} />
      </div>
    );
  const changed = (id: string) => r.ready && (r.to[id] ?? '') !== (r.saved[id] ?? '');
  const cls = (...c: (string | false | undefined)[]) => c.filter(Boolean).join(' ') || undefined;

  if (loaded && !rows.length && !ins.length) return <NoFlow icon={ArrowLeftRight} />;
  return (
    <>
      {loaded && (
        <section className="st-card">
          <div className="core-so-scroll">
            <Table className="core-so-table" media>
              <thead>
                <tr>
                  <th className="pic" />
                  <th>{t('Output')}</th>
                  <th className="st">{t('State')}</th>
                  <th className="use">{t('Use')}</th>
                  <th className="act" />
                </tr>
              </thead>
              <tbody>
                {rows.map((d) => (
                  <tr key={d.id} id={`row-${d.id}`} className={cls(gone(d) ? 'core-gone' : fresh.has(d.id) && 'core-new', flash === d.id && 'core-flash')}>
                    <td className="pic">{d.preview ? <Preview src={d.preview} on={d.sending} empty="" /> : <span className="core-so-nopic" />}</td>
                    <td>
                      <div className="core-so-name">
                        <b>
                          {d.name}
                          {kind === 'all' && <span className="core-so-tag">{KIND_LABEL[d.kind] ?? d.kind}</span>}
                          {d.tag && <span className="core-so-tag">{d.tag}</span>}
                          {!gone(d) && (fresh.has(d.id) ? <ChangeTag kind="new" /> : (touched(d) || changed(d.id)) && <ChangeTag kind="changed" />)}
                        </b>
                        {d.detail && <small>{d.detail}</small>}
                      </div>
                    </td>
                    <td className="st">
                      <span className={`core-so-state${d.sending ? '' : ' off'}`}>
                        <span className={`st-dot${d.sending ? ' ok' : ''}`} />
                        {d.sending ? t('Sends') : t('Stopped')}
                      </span>
                    </td>
                    <td className="use">{use(d)}</td>
                    <td className="act">
                      {MADE.includes(d.kind) && (
                        <button type="button" className="st-icon-btn ghost small" title={t('Delete')} aria-label={t('Delete')} onClick={() => void remove(d)}>
                          <Trash2 size={14} />
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
                {ins.map((i) => {
                  const id = inputId(i.plugin, i.id);
                  const v = r.of(id);
                  const src = srcOf(cat, id, v);
                  return (
                    <tr key={id} id={`row-${id}`} className={cls(flash === id && 'core-flash')}>
                      <td className="pic">{src?.preview && src.on ? <Preview src={src.preview} on empty="" /> : <span className="core-so-nopic" />}</td>
                      <td>
                        <div className="core-so-name">
                          <b>
                            {i.name || i.id}
                            {kind === 'all' && <span className="core-so-tag">{t('Plugins')}</span>}
                            {changed(id) && <ChangeTag kind="changed" />}
                          </b>
                          <small>{pluginName(i.plugin)}</small>
                        </div>
                      </td>
                      <td className="st">
                        <span className={`core-so-state${i.busy ? '' : ' off'}`}>
                          <span className={`st-dot${i.busy ? ' ok' : ''}`} />
                          {i.busy ? t('Taken now') : v ? '—' : t('Free')}
                        </span>
                      </td>
                      <td className="use">
                        <div className="core-so-route">
                          <SourcePick r={r} cat={cat} id={id} inp={i} disabled={i.locked} />
                        </div>
                      </td>
                      <td className="act" />
                    </tr>
                  );
                })}
              </tbody>
            </Table>
          </div>
        </section>
      )}
    </>
  );
}
