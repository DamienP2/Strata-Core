// Flux › Gestion des flux › Sorties : les sorties du serveur d'un type (2110, SDI, NDI, IP ; l'onglet
// du bas, Manage.tsx), avec ce qui sort (aperçu), si elle envoie, et qui s'en sert :
// - prise par un plugin : son logo et son canal (« Air · Player 1 »), qui mène à ses réglages ;
//   × la libère (confirmé quand elle envoie) ;
// - routée : la source qu'elle envoie, à changer dans le menu ; × la coupe (confirmé) ;
// - libre : le menu y route une source, ou la donne à un canal d'un plugin (la même affectation
//   que Réglages › le plugin › Flux : `/api/apps/<id>/outputs`).
// Chaque choix s'applique aussitôt ; les autres pages le voient par les révisions (`outputs`).
// « Nouveau flux » (`AddOutput`, en haut de la page) ouvre la fenêtre de création du type (celle de
// sa page) ; la corbeille supprime une sortie créée (2110, NDI, IP ; pas une sortie SDI).
import { Suspense, lazy, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeftRight, ArrowUpRight, Check, ChevronDown, Plus, Search, Trash2, X } from 'lucide-react';
import { ChangeTag, confirmDialog, openContextMenu, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { useRevs } from '../resource';
import { navigate } from '../router';
import { KIND_LABEL, PluginIcon, holderName, loadDests, useDestSources, useDests, useDestsLoaded, useDestsPoll, usePluginChannels, usePlugins, type DestInfo, type PluginChannel, type SourceChoice } from './hardware/Dest';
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

/** Le groupe d'une source dans le menu. */
const GROUP: Record<string, () => string> = { sdi: () => 'SDI', '2110': () => '2110', stream: () => 'IP', pattern: () => t('Test patterns') };
const GROUP_ORDER = ['sdi', '2110', 'stream', 'pattern'];

/** Un choix du menu : une source, ou un canal d'un plugin. */
export interface Pick {
  key: string;
  label: string;
  group: string;
  note?: string;
  disabled?: boolean;
  on?: boolean;
  run: () => void;
}

/** Le bouton et sa liste (avec une recherche : `placeholder`, une source par défaut). */
export function SourceMenu({ label, free, picks, disabled, placeholder, className, title }: {
  label: ReactNode;
  free: boolean;
  picks: Pick[];
  disabled?: boolean;
  placeholder?: string;
  className?: string;
  title?: string;
}) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const [place, setPlace] = useState<{ left: number; top?: number; bottom?: number } | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const show = () => {
    const r = btn.current?.getBoundingClientRect();
    if (!r) return;
    const up = innerHeight - r.bottom < 390 && r.top > innerHeight - r.bottom;
    setPlace(up ? { left: r.left, bottom: innerHeight - r.top + 4 } : { left: r.left, top: r.bottom + 4 });
    setQ('');
    setOpen(true);
  };
  useLayoutEffect(() => {
    if (!open || !list.current || !place) return;
    const r = list.current.getBoundingClientRect();
    if (r.right > innerWidth - 8) setPlace({ ...place, left: Math.max(8, innerWidth - 8 - r.width) });
  }, [open, place]);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => {
      const n = e.target as Node;
      if (!list.current?.contains(n) && !btn.current?.contains(n)) setOpen(false);
    };
    const key = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', key);
    addEventListener('resize', () => setOpen(false), { once: true });
    return () => {
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('keydown', key);
    };
  }, [open]);
  const words = q.trim().toLowerCase();
  const shown = picks.filter((p) => !words || `${p.label} ${p.note ?? ''}`.toLowerCase().includes(words));
  let last = '';
  return (
    <>
      <button ref={btn} type="button" disabled={disabled} title={title} aria-label={title} className={`st-dd-btn${free ? ' free' : ''}${open ? ' open' : ''}${className ? ` ${className}` : ''}`} aria-haspopup="listbox" aria-expanded={open} onClick={() => (open ? setOpen(false) : show())}>
        <span className="st-dd-label">{label}</span>
        <ChevronDown size={12} />
      </button>
      {open &&
        place &&
        createPortal(
          <div ref={list} className="st-dd-list core-so-list" role="listbox" style={place}>
            <label className="core-so-q">
              <Search size={14} />
              <input autoFocus placeholder={placeholder ?? t('Source')} value={q} onChange={(e) => setQ(e.target.value)} />
            </label>
            <div className="core-so-opts">
              {shown.length ? (
                shown.map((p) => {
                  const head = p.group !== last;
                  last = p.group;
                  return [
                    head && (
                      <div key={`g-${p.group}`} className="st-dd-group">
                        {p.group}
                      </div>
                    ),
                    <div
                      key={p.key}
                      role="option"
                      aria-selected={!!p.on}
                      aria-disabled={p.disabled}
                      className={`st-dd-opt${p.on ? ' on' : ''}${p.disabled ? ' off' : ''}`}
                      onClick={() => {
                        if (p.disabled) return;
                        setOpen(false);
                        if (!p.on) p.run();
                      }}
                    >
                      <span className="st-dd-check">{p.on && <Check size={13} />}</span>
                      <span className="st-dd-text">{p.label}</span>
                      {p.note && <span className="st-dd-note">{p.note}</span>}
                    </div>,
                  ];
                })
              ) : (
                <div className="core-so-none">—</div>
              )}
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}

/** Les sorties d'un type (`kind` : celui de `/api/destinations`). */
export function OutputsList({ kind }: { kind: DestInfo['kind'] | 'all' }) {
  useDestsPoll();
  const revs = useRevs(['outputs', 'apps', 'hardware', 'streams']);
  useEffect(() => {
    void loadDests();
  }, [revs]);
  const loaded = useDestsLoaded();
  const { list: dests, fresh } = useAllDests();
  const plugins = usePlugins();
  const channels = usePluginChannels();
  const sources = useDestSources();
  const rows = dests.filter((d) => kind === 'all' || d.kind === kind);
  const nameOf = (id: string) => dests.find((d) => d.id === id)?.name ?? id;

  const after = async (p: Promise<unknown>) => {
    try {
      await p;
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await loadDests();
  };
  const route = (d: DestInfo, source: string) => after(api('PUT', '/api/destinations/feed', { id: d.id, source }));
  /** Les sorties d'un canal d'un plugin deviennent `ids`. */
  const give = (plugin: string, channel: string, ids: string[], force = false) => after(api('PUT', `/api/apps/${encodeURIComponent(plugin)}/outputs`, { channel, outputs: ids, force }));
  const outsOf = (plugin: string, channel: string) => channels.find((c) => c.plugin === plugin && c.id === channel)?.outputs ?? dests.filter((x) => x.plugin === plugin && x.channel === channel).map((x) => x.id);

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
  const cut = async (d: DestInfo) => {
    if (!(await confirmDialog({ title: t('Cut {name}?', { name: d.name }), confirm: t('Cut it'), danger: true }))) return;
    await route(d, '');
  };
  const release = async (d: DestInfo) => {
    const onAir = d.sending || d.used;
    if (onAir && !(await confirmDialog({ title: t('Remove {name}?', { name: d.name }), message: holderName(d, plugins), confirm: t('Remove'), danger: true }))) return;
    await give(
      d.plugin,
      d.channel,
      outsOf(d.plugin, d.channel).filter((x) => x !== d.id),
      onAir,
    );
  };

  const picks = (d: DestInfo): Pick[] => {
    const list: Pick[] = sources
      .filter((s: SourceChoice) => GROUP[s.kind] && s.output !== d.id)
      .sort((a, b) => GROUP_ORDER.indexOf(a.kind) - GROUP_ORDER.indexOf(b.kind) || a.label.localeCompare(b.label))
      .map((s) => ({ key: `s:${s.flow}`, label: s.label, group: GROUP[s.kind](), on: !d.plugin && d.source === s.flow, run: () => void route(d, s.flow) }));
    // Libre : aussi les canaux des plugins qui peuvent sortir ici.
    if (!d.plugin && !d.source) {
      const chs = channels.filter((c: PluginChannel) => d.fit.includes(c.plugin) && plugins.some((p) => p.id === c.plugin));
      for (const c of chs) {
        const app = plainName(plugins.find((p) => p.id === c.plugin)?.name ?? c.plugin);
        const has = !c.many && c.outputs.length > 0;
        list.push({
          key: `p:${c.plugin}:${c.id}`,
          label: c.id ? `${app} · ${c.name || c.id}` : app,
          group: t('Plugins'),
          note: has ? c.outputs.map(nameOf).join(', ') : undefined,
          disabled: has,
          run: () => void give(c.plugin, c.id, c.many ? [...c.outputs, d.id] : [d.id]),
        });
      }
    }
    return list;
  };

  const use = (d: DestInfo) => {
    // Pas encore enregistrée : rien à y router avant.
    if (fresh.has(d.id)) return <span className="core-gf-none">—</span>;
    const p = plugins.find((x) => x.id === d.plugin);
    if (d.plugin && p) {
      const to = `/reglages/applis/${encodeURIComponent(d.plugin)}/flux`;
      return (
        <div className="core-so-route">
          <a className="core-so-plug" href={to} title={plainName(p.name)} onClick={(e) => (e.preventDefault(), navigate(to))}>
            <PluginIcon icon={p.icon} />
            {holderName(d, plugins)}
            <ArrowUpRight size={13} />
          </a>
          <button type="button" className="st-icon-btn ghost small" title={t('Remove')} aria-label={t('Remove')} onClick={() => void release(d)}>
            <X size={14} />
          </button>
        </div>
      );
    }
    const label = d.source ? (sources.find((s) => s.flow === d.source)?.label ?? d.source) : t('Free');
    return (
      <div className="core-so-route">
        <SourceMenu label={label} free={!d.source} picks={picks(d)} />
        {d.source && (
          <button type="button" className="st-icon-btn ghost small" title={t('Cut')} aria-label={t('Cut')} onClick={() => void cut(d)}>
            <X size={14} />
          </button>
        )}
      </div>
    );
  };

  if (loaded && !rows.length) return <NoFlow icon={ArrowLeftRight} />;
  return (
    <>
      {loaded && (
        <section className="st-card">
          <div className="core-so-scroll">
            <table className="core-so-table">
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
                  <tr key={d.id} className={[d.plugin ? 'lock' : '', gone(d) ? 'core-gone' : fresh.has(d.id) ? 'core-new' : ''].filter(Boolean).join(' ') || undefined}>
                    <td className="pic">{d.preview ? <Preview src={d.preview} on={d.sending} empty="" /> : <span className="core-so-nopic" />}</td>
                    <td>
                      <div className="core-so-name">
                        <b>
                          {d.name}
                          {kind === 'all' && <span className="core-so-tag">{KIND_LABEL[d.kind] ?? d.kind}</span>}
                          {d.tag && <span className="core-so-tag">{d.tag}</span>}
                          {!gone(d) && (fresh.has(d.id) ? <ChangeTag kind="new" /> : touched(d) && <ChangeTag kind="changed" />)}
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
              </tbody>
            </table>
          </div>
        </section>
      )}
    </>
  );
}
