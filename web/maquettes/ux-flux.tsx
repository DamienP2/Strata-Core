// Maquette « audit UX » : Exploitation › Routage (version simple de la vue Liens), Entrées, Sorties,
// et la fenêtre d'un flux (un seul motif : éditable tout de suite, « Avancé » replié).
// Le lien et la marche / arrêt s'appliquent tout de suite ; le reste attend « Enregistrer (n) ».
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowUpRight, ChevronDown, Copy, ExternalLink, LogIn, LogOut, Pin, Plus, Trash2, Waypoints } from 'lucide-react';
import { ChangeTag, Dropdown, Empty, Modal, NumberField, Switch, TextInput, confirmDialog, openContextMenu, toast, type DropOption } from '@strata/ui';
import { PageHero } from '../src/settings/PageHero';
import { FlowState, Fold, Ico, Lnk, More, Pic, Pills, Setting } from './ux-shell';
import {
  DESTS,
  KIND_LABEL,
  PLUGINS,
  SOURCES,
  dstOf,
  dstState,
  fullName,
  go,
  isOn,
  pluginOf,
  srcOf,
  srcState,
  useCfg,
  useLive,
  useNav,
  usersOf,
  type Dst,
  type Kind,
  type PageId,
  type Src,
} from './ux-mock';

// ---------- Les gestes immédiats ----------
async function route(d: Dst, to: string) {
  const l = useLive.getState();
  const was = l.routes[d.id];
  if (was && to && was !== to && dstState(l, d).tone === 'ok') {
    const ok = await confirmDialog({
      title: `${fullName(d)} envoie ${fullName(srcOf(was)!)}`,
      message: `Remplacer par ${fullName(srcOf(to)!)} ?`,
      confirm: 'Remplacer',
      cancel: 'Annuler',
    });
    if (!ok) return;
  }
  useLive.setState((s) => ({ routes: { ...s.routes, [d.id]: to } }));
  toast(to ? `${fullName(d)} ← ${fullName(srcOf(to)!)}` : `${fullName(d)} : sans source`);
}
function power(id: string, name: string, v: boolean, src: boolean) {
  useLive.setState((s) => ({ on: { ...s.on, [id]: v } }));
  toast(`${name} : ${v ? 'en marche' : src ? 'coupée' : 'arrêtée'}`);
}

/** Le nom (en attente s'il a changé), avec le repère « Modifié ». */
function Name({ f, sub }: { f: Src | Dst; sub?: ReactNode }) {
  const v = useCfg((s) => s.vals[`flow.${f.id}.name`]) as string;
  const was = useCfg((s) => s.saved[`flow.${f.id}.name`]) as string;
  return (
    <div className="ux-name">
      <Ico kind={f.kind} plugin={f.plugin} />
      <div>
        <b>
          {f.plugin ? `${pluginOf(f.plugin)!.name} · ${v}` : v} {v !== was && <ChangeTag kind="changed" />}
        </b>
        {(sub ?? (f.where !== f.name && f.kind !== 'plugin' ? f.where : null)) && <small>{sub ?? f.where}</small>}
      </div>
    </div>
  );
}

const srcOptions = (d: Dst): DropOption[] => [
  { value: '', label: '—' },
  ...(['2110', 'sdi', 'ndi', 'ip', 'mire', 'plugin'] as Kind[]).flatMap((k) =>
    SOURCES.filter((s) => s.kind === k && !(d.plugin && s.plugin === d.plugin)).map((s) => ({
      value: s.id,
      label: fullName(s),
      group: KIND_LABEL[k],
      icon: <Ico kind={s.kind} plugin={s.plugin} />,
    })),
  ),
];

/** La source d'une destination : le seul choix, appliqué tout de suite. */
export function SourcePick({ d }: { d: Dst }) {
  const v = useLive((s) => s.routes[d.id]);
  return (
    <div className="ux-src" onClick={(e) => e.stopPropagation()}>
      <Dropdown value={v} options={srcOptions(d)} onChange={(x) => void route(d, x)} />
    </div>
  );
}

function newMenu(e: React.MouseEvent, side: 'in' | 'out') {
  const items = side === 'in' ? ['2110', 'NDI', 'SRT', 'RTMP', 'HLS', 'Mire'] : ['2110', 'NDI', 'SRT', 'RTMP', 'YouTube'];
  openContextMenu(
    e,
    items.map((x) => ({
      label: x,
      onClick: () => toast(`Nouvelle ${side === 'in' ? 'entrée' : 'sortie'} ${x}`),
    })),
  );
}

// ---------- Entrées ----------
type InF = 'all' | Kind;
const IN_PILLS: InF[] = ['all', '2110', 'sdi', 'ndi', 'ip', 'mire', 'plugin'];
type OutF = 'all' | '2110' | 'sdi' | 'ndi' | 'ip';
const OUT_PILLS: OutF[] = ['all', '2110', 'sdi', 'ndi', 'ip'];
const pillLabel = (k: string) => (k === 'all' ? 'Tout' : KIND_LABEL[k as Kind]);

export function Entrees() {
  const live = useLive();
  useCfg((s) => s.saved);
  const [f, setF] = useState<InF>('all');
  const open = useNav((s) => (s.go.page === 'entrees' ? s.go.open : undefined));
  const [win, setWin] = useState<string | null>(open ?? null);
  useEffect(() => setWin(open ?? null), [open]);
  const rows = SOURCES.filter((s) => f === 'all' || s.kind === f);
  return (
    <>
      <PageHero
        icon={<LogIn size={26} />}
        title="Entrées"
        actions={
          <button type="button" className="st-btn primary" onClick={(e) => newMenu(e, 'in')}>
            <Plus size={14} /> Nouvelle entrée <ChevronDown size={14} />
          </button>
        }
      />
      <Pills
        items={IN_PILLS.map((k) => ({
          id: k,
          label: pillLabel(k),
          n: SOURCES.filter((s) => k === 'all' || s.kind === k).length,
        }))}
        value={f}
        onChange={setF}
      />
      <section className="st-card">
        {rows.length ? (
          <div className="ux-scroll">
            <table className="ux-table">
              <thead>
                <tr>
                  <th className="ux-hide-m" />
                  <th>Nom</th>
                  <th className="ux-hide-m">État</th>
                  <th className="ux-hide-m">Destinations</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {rows.map((s) => {
                  const st = srcState(live, s);
                  const users = usersOf(live, s.id);
                  return (
                    <tr key={s.id} className="click" onClick={() => setWin(s.id)}>
                      <td className="pic ux-hide-m">
                        <Pic bg={st.tone === 'ok' ? s.pic : undefined} small />
                      </td>
                      <td>
                        <Name f={s} />
                        <div className="ux-show-m">
                          <FlowState s={st} />
                        </div>
                      </td>
                      <td className="ux-hide-m">
                        <FlowState s={st} />
                      </td>
                      <td className="ux-hide-m">
                        <div className="ux-links">
                          {users.map((d) => (
                            <Lnk key={d.id} to={{ page: 'routage', open: s.id }}>
                              <Ico kind={d.kind} plugin={d.plugin} /> {fullName(d)}
                            </Lnk>
                          ))}
                          {!users.length && <span className="ux-none">—</span>}
                        </div>
                      </td>
                      <td className="act" onClick={(e) => e.stopPropagation()}>
                        <div className="ux-act">
                          <Switch checked={isOn(live, s.id)} onChange={(v) => power(s.id, fullName(s), v, true)} />
                          <More
                            items={[
                              { label: 'Ouvrir', onClick: () => setWin(s.id) },
                              {
                                label: 'Voir dans Routage',
                                icon: <Waypoints size={14} />,
                                onClick: () => go({ page: 'routage', open: s.id }),
                              },
                              {
                                label: 'Garder active',
                                icon: <Pin size={14} />,
                                onClick: () => toast(`${fullName(s)} : gardée active`),
                              },
                              {
                                label: 'Dupliquer',
                                icon: <Copy size={14} />,
                                onClick: () => {},
                              },
                              'sep',
                              {
                                label: 'Supprimer',
                                icon: <Trash2 size={14} />,
                                danger: true,
                                onClick: () => {},
                              },
                            ]}
                          />
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <Empty icon={LogIn} text={`Aucune entrée ${pillLabel(f)}`}>
            <button type="button" className="st-btn primary" onClick={(e) => newMenu(e, 'in')}>
              <Plus size={14} /> Nouvelle entrée
            </button>
          </Empty>
        )}
      </section>
      {win && srcOf(win) && <FlowWindow f={srcOf(win)!} page="entrees" onClose={() => setWin(null)} />}
    </>
  );
}

// ---------- Sorties ----------
export function Sorties() {
  const live = useLive();
  useCfg((s) => s.saved);
  const [f, setF] = useState<OutF>('all');
  const open = useNav((s) => (s.go.page === 'sorties' ? s.go.open : undefined));
  const [win, setWin] = useState<string | null>(open ?? null);
  useEffect(() => setWin(open ?? null), [open]);
  const outs = DESTS.filter((d) => d.kind !== 'plugin');
  const rows = outs.filter((d) => f === 'all' || d.kind === f);
  return (
    <>
      <PageHero
        icon={<LogOut size={26} />}
        title="Sorties"
        actions={
          <button type="button" className="st-btn primary" onClick={(e) => newMenu(e, 'out')}>
            <Plus size={14} /> Nouvelle sortie <ChevronDown size={14} />
          </button>
        }
      />
      <Pills
        items={OUT_PILLS.map((k) => ({
          id: k,
          label: pillLabel(k),
          n: outs.filter((d) => k === 'all' || d.kind === k).length,
        }))}
        value={f}
        onChange={setF}
      />
      <section className="st-card">
        <div className="ux-scroll">
          <table className="ux-table">
            <thead>
              <tr>
                <th className="ux-hide-m" />
                <th>Nom</th>
                <th className="ux-hide-m">État</th>
                <th className="ux-hide-m">Source</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {rows.map((d) => {
                const st = dstState(live, d);
                return (
                  <tr key={d.id} className="click" onClick={() => setWin(d.id)}>
                    <td className="pic ux-hide-m">
                      <Pic bg={st.tone === 'ok' ? srcOf(live.routes[d.id])?.pic : undefined} small />
                    </td>
                    <td>
                      <Name f={d} />
                      <div className="ux-show-m">
                        <FlowState s={st} />
                        <SourcePick d={d} />
                      </div>
                    </td>
                    <td className="ux-hide-m">
                      <FlowState s={st} />
                    </td>
                    <td className="ux-hide-m">
                      <SourcePick d={d} />
                    </td>
                    <td className="act" onClick={(e) => e.stopPropagation()}>
                      <div className="ux-act">
                        <Switch checked={isOn(live, d.id)} onChange={(v) => power(d.id, fullName(d), v, false)} />
                        <More
                          items={[
                            { label: 'Ouvrir', onClick: () => setWin(d.id) },
                            {
                              label: 'Voir dans Routage',
                              icon: <Waypoints size={14} />,
                              onClick: () => go({ page: 'routage', open: d.id }),
                            },
                            {
                              label: 'Dupliquer',
                              icon: <Copy size={14} />,
                              onClick: () => {},
                            },
                            'sep',
                            {
                              label: 'Supprimer',
                              icon: <Trash2 size={14} />,
                              danger: true,
                              disabled: d.kind === 'sdi',
                              onClick: () => {},
                            },
                          ]}
                        />
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </section>
      {win && dstOf(win) && <FlowWindow f={dstOf(win)!} page="sorties" onClose={() => setWin(null)} />}
    </>
  );
}

// ---------- La fenêtre d'un flux ----------
const FORMATS = ['2160p50', '1080p50', '1080i50', '1080p25', '720p50', '720p25'].map((v) => ({ value: v, label: v }));
const isSrc = (f: Src | Dst): f is Src => SOURCES.includes(f as Src);

export function FlowWindow({ f, page, onClose }: { f: Src | Dst; page: PageId; onClose: () => void }) {
  const live = useLive();
  useCfg((s) => s.saved);
  const src = isSrc(f);
  const st = src ? srcState(live, f) : dstState(live, f);
  const pic = st.tone === 'ok' ? (src ? f.pic : srcOf(live.routes[f.id])?.pic) : undefined;
  const meta = (field: string) => ({ page, path: fullName(f), field });
  const users = src ? usersOf(live, f.id) : [];
  return (
    <Modal
      wide
      title={
        <span className="ux-modal-head">
          <Ico kind={f.kind} plugin={f.plugin} />
          {fullName(f)}
          <Switch checked={isOn(live, f.id)} onChange={(v) => power(f.id, fullName(f), v, src)} />
        </span>
      }
      onClose={onClose}
    >
      <div className="ux-win">
        <div className="ux-win-side">
          <Pic bg={pic} />
          <FlowState s={st} big />
          {st.fix && st.fix.page !== page && (
            <button type="button" className="st-btn small" style={{ alignSelf: 'flex-start' }} onClick={() => go(st.fix!)}>
              Régler <ArrowUpRight size={13} />
            </button>
          )}
        </div>
        <div className="ux-stack">
          <div className="st-grid two">
            <Setting<string> k={`flow.${f.id}.name`} meta={meta('Nom')} label="Nom">
              {(v, set) => <TextInput value={v} onChange={set} />}
            </Setting>
            {src ? (
              <div className="st-field">
                <span className="st-field-label">Destinations</span>
                <div className="ux-links" style={{ minHeight: 32 }}>
                  {users.map((d) => (
                    <Lnk key={d.id} to={{ page: 'routage', open: f.id }}>
                      <Ico kind={d.kind} plugin={d.plugin} /> {fullName(d)}
                    </Lnk>
                  ))}
                  {!users.length && <span className="ux-none">—</span>}
                </div>
              </div>
            ) : (
              <div className="st-field">
                <span className="st-field-label">Source</span>
                <SourcePick d={f} />
              </div>
            )}
            {f.format && (
              <Setting<string> k={`flow.${f.id}.format`} meta={meta('Format')} label="Format">
                {(v, set) => <Dropdown value={v} options={FORMATS} onChange={set} />}
              </Setting>
            )}
            {f.where && f.kind !== 'plugin' && (
              <div className="st-field">
                <span className="st-field-label">{f.kind === 'sdi' ? 'Connecteur' : f.kind === 'ip' ? 'Protocole' : 'Nom NDI'}</span>
                <span
                  style={{
                    minHeight: 32,
                    display: 'flex',
                    alignItems: 'center',
                  }}
                >
                  {f.where}
                </span>
              </div>
            )}
          </div>
          {f.kind !== 'plugin' && f.kind !== 'mire' && (
            <Fold title="Avancé">
              {f.addr ? (
                <div className="st-grid">
                  <Setting<string> k={`flow.${f.id}.a`} meta={meta('Multicast A')} label="Multicast A">
                    {(v, set) => <TextInput className="ux-mono" value={v} onChange={set} />}
                  </Setting>
                  <Setting<string> k={`flow.${f.id}.b`} meta={meta('Multicast B')} label="Multicast B">
                    {(v, set) => <TextInput className="ux-mono" value={v} onChange={set} />}
                  </Setting>
                  <Setting<number> k={`flow.${f.id}.port`} meta={meta('Port')} label="Port">
                    {(v, set) => <NumberField value={v} onChange={set} min={1} max={65535} />}
                  </Setting>
                </div>
              ) : f.kind === 'sdi' ? (
                <div className="ux-kv">
                  <span>Audio</span>
                  <span>16 canaux · 48 kHz</span>
                  <span>Timecode</span>
                  <span>RP 188 (ATC)</span>
                </div>
              ) : (
                <div className="ux-kv">
                  <span>Adresse</span>
                  <span>{f.kind === 'ip' ? (f.where === 'RTMP' ? 'rtmp://a.rtmp.youtube.com/live2' : 'srt://diff.regie.net:9000') : f.where}</span>
                  <span>Latence</span>
                  <span>120 ms</span>
                </div>
              )}
              {f.addr && (
                <div className="st-field">
                  <span className="st-field-label">SDP</span>
                  <pre className="core-pre ux-mono" style={{ margin: 0, maxHeight: 120, overflow: 'auto' }}>
                    {`v=0\no=- 1 1 IN IP4 192.168.110.20\ns=${f.name}\nc=IN IP4 ${f.addr.a}/64\nm=video ${f.addr.port} RTP/AVP 96\na=rtpmap:96 raw/90000\na=fmtp:96 sampling=YCbCr-4:2:2; width=1920; height=1080; interlace; exactframerate=25`}
                  </pre>
                </div>
              )}
            </Fold>
          )}
        </div>
      </div>
    </Modal>
  );
}

// ---------- Routage (version simple de la vue Liens) ----------
type RtF = 'all' | '2110' | 'sdi' | 'ndi' | 'ip' | 'mire';
const RT_PILLS: RtF[] = ['all', '2110', 'sdi', 'ndi', 'ip', 'mire'];

/** Tout ce qui est relié à `id`, en amont et en aval (un plugin laisse passer). */
function chainOf(routes: Record<string, string>, id: string): Set<string> {
  const out = new Set<string>([id]);
  const todo = [id];
  const plugOf = (x: string) => srcOf(x)?.plugin ?? dstOf(x)?.plugin;
  while (todo.length) {
    const x = todo.pop()!;
    const next: string[] = [];
    for (const d of DESTS) if (routes[d.id] === x) next.push(d.id);
    if (routes[x]) next.push(routes[x]);
    const p = plugOf(x);
    if (p) next.push(`plugin:${p}`);
    if (x.startsWith('plugin:')) {
      const q = x.slice(7);
      for (const s of SOURCES) if (s.plugin === q) next.push(s.id);
      for (const d of DESTS) if (d.plugin === q) next.push(d.id);
    }
    for (const n of next) if (!out.has(n)) (out.add(n), todo.push(n));
  }
  return out;
}

export function Routage() {
  const live = useLive();
  useCfg((s) => s.saved);
  const [f, setF] = useState<RtF>('all');
  const open = useNav((s) => (s.go.page === 'routage' ? s.go.open : undefined));
  const [focus, setFocus] = useState<string | null>(open ?? null);
  useEffect(() => setFocus(open ?? null), [open]);
  const box = useRef<HTMLDivElement>(null);
  const [paths, setPaths] = useState<{ id: string; d: string; s: string; t: string }[]>([]);
  const srcs = SOURCES.filter((s) => s.kind !== 'plugin' && (f === 'all' || s.kind === f));
  const dsts = DESTS.filter((d) => d.kind !== 'plugin' && (f === 'all' || d.kind === f));
  const chain = focus ? chainOf(live.routes, focus) : null;
  const dim = (id: string) => (chain && !chain.has(id) ? ' dim' : '');

  useLayoutEffect(() => {
    const measure = () => {
      const el = box.current;
      if (!el) return;
      const r0 = el.getBoundingClientRect();
      const at = (sel: string) => {
        const p = el.querySelector(sel)?.getBoundingClientRect();
        return p
          ? {
              x: p.left + p.width / 2 - r0.left,
              y: p.top + p.height / 2 - r0.top,
            }
          : null;
      };
      const list: typeof paths = [];
      for (const d of DESTS) {
        const s = live.routes[d.id];
        if (!s) continue;
        const a = at(`[data-out="${s}"]`);
        const b = at(`[data-in="${d.id}"]`);
        if (!a || !b) continue;
        const k = Math.max(40, (b.x - a.x) / 2);
        list.push({
          id: d.id,
          s,
          t: d.id,
          d: `M${a.x},${a.y} C${a.x + k},${a.y} ${b.x - k},${b.y} ${b.x},${b.y}`,
        });
      }
      setPaths(list);
    };
    measure();
    const ro = new ResizeObserver(measure);
    if (box.current) ro.observe(box.current);
    return () => ro.disconnect();
  }, [live.routes, f]);

  /** Un lien direct source → destination (sans plugin) : dessiné par-dessus la colonne des plugins. */
  const direct = (p: { s: string; t: string }) => !srcOf(p.s)?.plugin && !dstOf(p.t)?.plugin;
  const toText = (id: string) => usersOf(live, id).map(fullName).join(', ');
  const node = (x: Src | Dst, side: 'src' | 'dst', st: ReturnType<typeof srcState>) => (
    <div key={x.id} title={st.cause} className={`ux-rt-node${dim(x.id)}`} onClick={() => setFocus(focus === x.id ? null : x.id)}>
      {side === 'dst' && <span className="ux-rt-port l" data-in={x.id} />}
      <Pic bg={st.tone === 'ok' ? (isSrc(x) ? x.pic : srcOf(live.routes[x.id])?.pic) : undefined} small />
      <div className="ux-name">
        <Ico kind={x.kind} plugin={x.plugin} />
        <div>
          <b>{x.name}</b>
          <small>{st.label}</small>
          {side === 'src' && toText(x.id) && <span className="ux-rt-to">→ {toText(x.id)}</span>}
          {side === 'dst' && live.routes[x.id] && <span className="ux-rt-to">← {fullName(srcOf(live.routes[x.id])!)}</span>}
        </div>
      </div>
      <span className={`st-dot${st.tone === 'off' ? '' : ` ${st.tone}`}`} />
      {side === 'src' && <span className="ux-rt-port r" data-out={x.id} />}
    </div>
  );

  return (
    <>
      <PageHero
        icon={<Waypoints size={26} />}
        title="Routage"
        actions={
          <a className="st-btn ghost small" href="liens.html">
            Vue complète <ExternalLink size={13} />
          </a>
        }
      />
      <Pills items={RT_PILLS.map((k) => ({ id: k, label: pillLabel(k) }))} value={f} onChange={setF} />
      <div className="ux-rt" ref={box}>
        {[false, true].map((top) => (
          <svg key={String(top)} aria-hidden="true" className={top ? 'top' : undefined}>
            {paths
              .filter((p) => direct(p) === top)
              .map((p) => (
                <path key={p.id} d={p.d} className={chain ? (chain.has(p.s) && chain.has(p.t) ? 'on' : 'dim') : ''} />
              ))}
          </svg>
        ))}
        <div className="ux-rt-col">
          <h3>
            Sources <span>{srcs.length}</span>
          </h3>
          {srcs.map((s) => node(s, 'src', srcState(live, s)))}
        </div>
        <div className="ux-rt-col">
          <h3>
            Plugins <span>{PLUGINS.length}</span>
          </h3>
          {PLUGINS.map((p) => (
            <div key={p.id} className={`ux-rt-plug${dim(`plugin:${p.id}`)}`}>
              <header onClick={() => setFocus(focus === `plugin:${p.id}` ? null : `plugin:${p.id}`)} style={{ cursor: 'pointer' }}>
                <Ico kind="plugin" plugin={p.id} /> {p.name}
              </header>
              {DESTS.filter((d) => d.plugin === p.id).map((d) => node(d, 'dst', dstState(live, d)))}
              {SOURCES.filter((s) => s.plugin === p.id).map((s) => node(s, 'src', srcState(live, s)))}
            </div>
          ))}
        </div>
        <div className="ux-rt-col">
          <h3>
            Destinations <span>{dsts.length}</span>
          </h3>
          {dsts.map((d) => node(d, 'dst', dstState(live, d)))}
        </div>
      </div>
    </>
  );
}

export const FLUX_PAGES: Partial<Record<PageId, () => ReactNode>> = {
  routage: () => <Routage />,
  entrees: () => <Entrees />,
  sorties: () => <Sorties />,
};
