// Flux › Sorties : toutes les sorties du serveur (SDI, 2110, IP, NDI ; un onglet en bas par type),
// avec ce qui sort (aperçu), si elle envoie, et qui s'en sert :
// - prise par un plugin : son logo et son canal (« Air · Player 1 »), qui mène à ses réglages ;
//   × la libère (confirmé quand elle envoie) ;
// - routée : la source qu'elle envoie, à changer dans le menu ; × la coupe (confirmé) ;
// - libre : le menu y route une source, ou la donne à un canal d'un plugin (la même affectation
//   que Réglages › le plugin › Flux : `/api/apps/<id>/outputs`).
// Chaque choix s'applique aussitôt ; les autres pages le voient par les révisions (`outputs`).
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { ArrowUpRight, Check, ChevronDown, MonitorUp, Search, X } from 'lucide-react';
import { Empty, confirmDialog, t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { useRememberedTab } from '../remember';
import { useRevs } from '../resource';
import { navigate } from '../router';
import { KIND_LABEL, KIND_ORDER, PluginIcon, holderName, loadDests, useDestSources, useDests, useDestsLoaded, useDestsPoll, usePluginChannels, usePlugins, type DestInfo, type PluginChannel, type SourceChoice } from './hardware/Dest';
import { Preview } from './hardware/Inputs';

type Kind = (typeof KIND_ORDER)[number];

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

/** Le bouton et sa liste (avec une recherche). */
export function SourceMenu({ label, free, picks, disabled }: { label: string; free: boolean; picks: Pick[]; disabled?: boolean }) {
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
      <button ref={btn} type="button" disabled={disabled} className={`st-dd-btn${free ? ' free' : ''}${open ? ' open' : ''}`} aria-haspopup="listbox" aria-expanded={open} onClick={() => (open ? setOpen(false) : show())}>
        <span className="st-dd-label">{label}</span>
        <ChevronDown size={12} />
      </button>
      {open &&
        place &&
        createPortal(
          <div ref={list} className="st-dd-list core-so-list" role="listbox" style={place}>
            <label className="core-so-q">
              <Search size={14} />
              <input autoFocus placeholder={t('Source')} value={q} onChange={(e) => setQ(e.target.value)} />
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

export function OutputsPage() {
  useDestsPoll();
  const revs = useRevs(['outputs', 'apps', 'hardware', 'streams']);
  useEffect(() => {
    void loadDests();
  }, [revs]);
  const loaded = useDestsLoaded();
  const dests = useDests();
  const plugins = usePlugins();
  const channels = usePluginChannels();
  const sources = useDestSources();
  const [kind, setKind] = useRememberedTab<Kind>('outputs.kind', 'sdi', KIND_ORDER);
  const rows = dests.filter((d) => d.kind === kind);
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

  return (
    <>
      <div className="core-apphead">
        <span className="core-app-icon big page">
          <MonitorUp size={26} />
        </span>
        <div>
          <h1>{t('Outputs')}</h1>
        </div>
        <div className="st-spacer" />
      </div>
      {loaded && (
        <section className="st-card">
          {rows.length ? (
            <div className="core-so-scroll">
              <table className="core-so-table">
                <thead>
                  <tr>
                    <th className="pic" />
                    <th>{t('Output')}</th>
                    <th className="st">{t('State')}</th>
                    <th className="use">{t('Use')}</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((d) => (
                    <tr key={d.id} className={d.plugin ? 'lock' : undefined}>
                      <td className="pic">{d.preview ? <Preview src={d.preview} on={d.sending} empty="" /> : <span className="core-so-nopic" />}</td>
                      <td>
                        <div className="core-so-name">
                          <b>
                            {d.name}
                            {d.tag && <span className="core-so-tag">{d.tag}</span>}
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
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <Empty text="—" />
          )}
        </section>
      )}
      <nav className="core-bottom-tabs" aria-label={t('Outputs')}>
        {KIND_ORDER.map((k) => (
          <button key={k} type="button" className={kind === k ? 'on' : undefined} aria-pressed={kind === k} onClick={() => setKind(k)}>
            {KIND_LABEL[k]}
            <small>{dests.filter((d) => d.kind === k).length}</small>
          </button>
        ))}
      </nav>
    </>
  );
}
