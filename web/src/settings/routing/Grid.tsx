// Flux › Routage, en matrice : Sources en colonnes, Destinations en lignes.
// Comme une grille de régie (X-Y) : une ligne par destination, qui reçoit une source (un point au
// plus par ligne, lu à plat) ; une colonne par source, qui peut aller vers plusieurs. Les noms des
// colonnes sont à la verticale, jamais coupés : la hauteur de l'en-tête suit le plus long. Au
// survol, la ligne au-dessus dit « Source → Destination · reçoit … ». Les types se choisissent en
// bas de la carte, côté Sources puis côté Destinations.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ArrowRight, Plus } from 'lucide-react';
import { Empty, t } from '@strata/ui';
import { PluginIcon } from '../hardware/Dest';
import { FlowMark } from '../FlowMark';
import { alreadyIn, APP_KIND, cardOf, DST_KINDS, fits, KIND_LABEL, kindsOf, linkClass, SRC_KINDS, type DestNode, type PluginNode, type SourceNode } from './model';
import { cls, Dot, showDst, showSrc, type View } from './columns';

type MxGroup = { key: string; label: string; kind?: string; plug?: PluginNode; ports: string[] };

export function GridView({ v, action }: { v: View; action?: ReactNode }) {
  const { m } = v;
  const [hov, setHov] = useState<{ r: string; c: number } | null>(null);
  const [tall, setTall] = useState(0);
  // La case visée (sur écran tactile, elle reste) : un clic hors des cases ou Échap la quitte.
  useEffect(() => {
    if (!hov) return;
    const away = (e: PointerEvent) => {
      if (!(e.target as Element).closest('.rt-grid td, .rt-grid th, .st-menu, .st-modal-back')) setHov(null);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !document.querySelector('.st-modal-back, .st-menu')) setHov(null);
    };
    document.addEventListener('pointerdown', away, true);
    addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      removeEventListener('keydown', key);
    };
  }, [hov]);
  const heads = useRef<HTMLTableRowElement>(null);
  // Le routage d'un plugin : ses entrées (une ligne chacune), ou ses sorties (une colonne chacune).
  const S = v.b;
  const near = (side: string, list: (SourceNode | DestNode)[], order: readonly string[]): MxGroup[] => [
    ...kindsOf(list, order).filter((k) => k !== APP_KIND).map((k) => ({ key: `${side}:${k}`, label: KIND_LABEL[k] ?? k, kind: k, ports: list.filter((x) => x.kind === k).map((x) => x.id) })),
    ...m.plugins.map((p) => ({ key: `${side}:p:${cardOf(p.id)}`, label: p.label, plug: p, ports: list.filter((x) => x.owner === p).map((x) => x.id) })),
  ];
  const mine = (ports: (p: PluginNode) => { port: string }[]): MxGroup[] => (S.plugin ? S.plugins.map((p) => ({ key: `P:${cardOf(p.id)}`, label: p.label, plug: p, ports: ports(p).map((x) => x.port) })) : []);
  const outs = !!S.plugin && v.side === 'out';
  const colGroups: MxGroup[] = (S.plugin ? (outs ? mine((p) => p.outputs) : near('S', S.sources, SRC_KINDS)) : [
    ...kindsOf(m.sources, SRC_KINDS).map((k) => ({ key: `S:${k}`, label: KIND_LABEL[k] ?? k, kind: k, ports: m.sources.filter((s) => s.kind === k && showSrc(v, s)).map((s) => s.id) })),
    ...(v.srcType === 'all' ? m.plugins.map((p) => ({ key: `O:${cardOf(p.id)}`, label: p.label, plug: p, ports: p.outputs.map((x) => x.port) })) : []),
  ]).filter((g) => g.ports.length);
  const rowGroups: MxGroup[] = (S.plugin ? (outs ? near('D', S.dests, DST_KINDS) : mine((p) => p.inputs)) : [
    ...kindsOf(m.dests, DST_KINDS).map((k) => ({ key: `D:${k}`, label: KIND_LABEL[k] ?? k, kind: k, ports: m.dests.filter((d) => d.kind === k && showDst(v, d)).map((d) => d.id) })),
    ...(v.dstType === 'all' ? m.plugins.map((p) => ({ key: `I:${cardOf(p.id)}`, label: p.label, plug: p, ports: p.inputs.map((x) => x.port) })) : []),
  ]).filter((g) => g.ports.length);
  const cols = colGroups.flatMap((g) => g.ports.map((port, i) => ({ port, group: g, first: i === 0 })));
  const names = cols.map((c) => m.ix.get(c.port)?.name ?? c.port);
  const nameKey = names.join('\n');
  // Les noms à la verticale, entiers : l'en-tête a la hauteur du plus long.
  useLayoutEffect(() => {
    const spans = heads.current?.querySelectorAll<HTMLElement>('th.v > span') ?? [];
    let h = 0;
    spans.forEach((x) => (h = Math.max(h, x.offsetHeight)));
    setTall(Math.ceil(h));
  }, [nameKey]);
  const gLabel = (g: MxGroup) => (
    <>
      {g.plug && <PluginIcon icon={g.plug.icon} size={13} />}
      {g.kind ? <FlowMark kind={g.kind} height={11} /> : <span>{g.label}</span>}
    </>
  );
  const at = (e: React.MouseEvent) => {
    const td = (e.target as HTMLElement).closest('td');
    const r = (td?.parentElement as HTMLElement | null)?.dataset.r;
    const c = Number(td?.dataset.c ?? -1);
    return r && c >= 0 && cols[c] ? { r, c, x: td!.classList.contains('x') } : null;
  };
  // Un clic : relier ; à la place d'un autre, le remplacer (demandé d'abord) ; sur le lien en place,
  // le même petit menu que sur un lien (l'activer ou le désactiver, le couper). Immédiat,
  // « Annuler » ensuite.
  const click = (e: React.MouseEvent) => {
    const h = at(e);
    if (!h || h.x) return;
    const port = cols[h.c].port;
    if (m.routes[h.r] !== port) return void m.link(h.r, port);
    // Sous la case (pas sous la table).
    const td = (e.target as HTMLElement).closest('td');
    m.linkMenu({ clientX: e.clientX, clientY: e.clientY, type: 'click', currentTarget: td, preventDefault: () => e.preventDefault(), stopPropagation: () => e.stopPropagation() }, h.r);
  };
  const over = (e: React.MouseEvent) => {
    const h = at(e);
    if (h?.r !== hov?.r || h?.c !== hov?.c) setHov(h ? { r: h.r, c: h.c } : null);
  };
  // Le corps ne se refait pas au survol (la ligne et la colonne éclairées passent par une feuille
  // de style).
  const body = useMemo(
    () =>
      rowGroups.map((g) => [
        <tr key={g.key} className="g">
          <th>{gLabel(g)}</th>
          <td colSpan={cols.length} />
        </tr>,
        ...g.ports.map((r) => {
          const R = m.ix.get(r)!;
          const f = m.routes[r];
          const n = m.nodes.get(r);
          const st = m.linkSt(r);
          return (
            <tr key={r} data-r={r}>
              <th data-tip={R.full !== R.name ? R.full : undefined}>
                <div className="rt-rh">
                  {n && n.type !== 'plugin' && <Dot st={n.state} cause={n.cause} />}
                  {R.add ? <Plus size={12} className="rt-add" aria-label="+" /> : <span>{R.name}</span>}
                </div>
              </th>
              {cols.map((c, i) => {
                const x = !fits(m.ix, c.port, r, m.routes) || alreadyIn(m.ix, m.routes, r, c.port);
                return (
                  <td key={c.port} data-c={i} className={cls(c.first && 'first', x && 'x')}>
                    {f === c.port && <i className={linkClass(st)} />}
                  </td>
                );
              })}
            </tr>
          );
        }),
      ]),
    [m.routes, m.g, v.srcType, v.dstType, S.plugin, v.side], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const hc = hov ? cols[hov.c] : undefined;
  const now = hov ? m.routes[hov.r] : undefined;
  return (
    <div className="st-card rt-mx rt-fill">
      <div className="rt-mxhint">
        {hov && hc ? (
          <>
            <b>{m.full(hc.port)}</b>
            <ArrowRight size={13} />
            <b>{m.full(hov.r)}</b>
            {now && now !== hc.port && (
              <span>
                · {t('receives')} {m.full(now)}
              </span>
            )}
          </>
        ) : null}
        {action && <div className="rt-act">{action}</div>}
      </div>
      <div className="rt-mxscroll" onMouseLeave={() => setHov(null)}>
        {hov && (
          <style>{`.rt-grid td[data-c="${hov.c}"], .rt-grid tr[data-r="${CSS.escape(hov.r)}"] > td { background-color: var(--rt-cross); } .rt-grid th.v[data-c="${hov.c}"], .rt-grid tr[data-r="${CSS.escape(hov.r)}"] > th { background-color: var(--accent-soft); color: var(--text); } .rt-grid tr[data-r="${CSS.escape(hov.r)}"] > td[data-c="${hov.c}"]:not(.x) { background-color: var(--accent-soft); }`}</style>
        )}
        {!cols.length || !rowGroups.length ? (
          <Empty text={t('No flow')} />
        ) : (
          <table className="rt-grid" style={{ ['--tall' as string]: `${tall}px` }} onClick={click} onMouseOver={over}>
            <thead>
              <tr>
                <th className="corner" rowSpan={2}>
                  <span className="rt-ax rt-ax-src">{outs ? t('Outputs') : t('Sources')}</span>
                  <span className="rt-ax rt-ax-dst">{S.plugin && !outs ? t('Inputs') : t('Destinations')}</span>
                </th>
                {colGroups.map((g) => (
                  <th key={g.key} className="g" colSpan={g.ports.length} data-tip={g.label}>
                    <div>{gLabel(g)}</div>
                  </th>
                ))}
              </tr>
              <tr ref={heads}>
                {cols.map((c, i) => {
                  const n = m.nodes.get(c.port);
                  return (
                    <th key={c.port} data-c={i} className={cls('v', c.first && 'first', n?.state === 'standby' && 'sb')}>
                      <span>{names[i]}</span>
                    </th>
                  );
                })}
              </tr>
            </thead>
            <tbody>{body}</tbody>
          </table>
        )}
      </div>
    </div>
  );
}
