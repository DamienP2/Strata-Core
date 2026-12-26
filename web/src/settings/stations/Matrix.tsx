// Postes, en matrice : les postes en lignes, par régie ; pour chaque plugin, l'accès, puis
// ses canaux (préparation, antenne) et ses flux.
// Un clic donne ou retire ; un flux d'un plugin sans accès donne le plugin avec ce seul flux.
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowRight, Clapperboard, Laptop, LogIn, LogOut } from 'lucide-react';
import { t } from '@strata/ui';
import { canPick, hasApp, hasFlow, levelOf, type AppLite, type Flow, type Port } from './model';
import { byRoom, Here, Live, Logo, More, type V } from './Stations';

interface Col {
  app: AppLite;
  f?: Flow;
  p?: Port;
}

const NAMES = 240;

export function MatrixView({ v }: { v: V }) {
  const [hov, setHov] = useState<{ r: string; c: number } | null>(null);
  const [tall, setTall] = useState(0);
  const [wide, setWide] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const heads = useRef<HTMLTableRowElement>(null);
  const cols: Col[] = v.apps.flatMap((app) => [{ app }, ...v.ports[app.id].flatMap((p): Col[] => (p.levels ? [{ app, p }] : p.flows.map((f) => ({ app, f }))))]);
  const names = cols.map((c) => c.p?.name ?? c.f?.name ?? t('Access'));
  const nameKey = names.join('\n');
  useLayoutEffect(() => {
    let h = 0;
    heads.current?.querySelectorAll<HTMLElement>('th.v > span').forEach((x) => (h = Math.max(h, x.offsetHeight)));
    setTall(Math.ceil(h) + 24);
  }, [nameKey]);
  useEffect(() => {
    const ro = new ResizeObserver(([e]) => setWide(e.contentRect.width));
    if (box.current) ro.observe(box.current);
    return () => ro.disconnect();
  }, []);
  // Les colonnes prennent la largeur de la carte.
  const cw = Math.max(32, Math.min(90, (wide - NAMES - 3) / Math.max(1, cols.length)));

  const at = (e: React.MouseEvent) => {
    const td = (e.target as HTMLElement).closest<HTMLElement>('td[data-c]');
    const r = (td?.parentElement as HTMLElement | null)?.dataset.r;
    return r ? { r, c: Number(td!.dataset.c) } : null;
  };
  const stationOf = (id: string) => v.doc.stations.find((s) => s.id === id);
  const click = (e: React.MouseEvent) => {
    const h = at(e);
    const s = h && stationOf(h.r);
    const c = h && cols[h.c];
    if (!s || !c) return;
    if (c.p) {
      const k = (e.target as HTMLElement).closest<HTMLElement>('[data-k]')?.dataset.k as 'p' | 'a' | undefined;
      const l = levelOf(s, c.app.id, c.p);
      if (k) v.giveLevel(s.id, c.app, c.p, { ...l, [k]: !l[k] });
      return;
    }
    if (!c.f) v.giveApp(s.id, c.app, !hasApp(s, c.app.id));
    else v.giveFlow(s.id, c.app, c.f, !hasFlow(s, c.app.id, c.f.key));
  };
  const hs = hov && stationOf(hov.r);
  const hc = hov && cols[hov.c];
  return (
    <div className="st-card rt-mx rt-fill pt-m">
      <div className="rt-mxhint">
        {hs && hc && (
          <>
            <b>{hs.name}</b>
            <ArrowRight size={13} />
            <b>{hc.app.name}</b>
            {hc.f && (
              <span>
                · {hc.f.portName} {hc.f.side === 'inputs' ? '←' : '→'} {hc.f.name}
              </span>
            )}
          </>
        )}
      </div>
      <div className="rt-mxscroll" ref={box} style={{ ['--cw' as string]: `${cw}px`, ['--rh' as string]: `min(${NAMES}px, 45vw)` }} onMouseLeave={() => setHov(null)}>
        {hov && (
          <style>{`.rt-grid td[data-c="${hov.c}"], .rt-grid tr[data-r="${CSS.escape(hov.r)}"] > td { background-color: var(--rt-cross); } .rt-grid th.v[data-c="${hov.c}"] { color: var(--text); }`}</style>
        )}
        <table
          className="rt-grid"
          style={{ ['--tall' as string]: `${tall}px` }}
          onClick={click}
          onMouseOver={(e) => {
            const h = at(e);
            if (h?.r !== hov?.r || h?.c !== hov?.c) setHov(h);
          }}
        >
          <thead>
            <tr>
              <th className="corner" rowSpan={2}>
                <span className="rt-ax rt-ax-src">{t('Plugins')}</span>
                <span className="rt-ax rt-ax-dst">{t('Stations')}</span>
              </th>
              {v.apps.map((a) => (
                <th key={a.id} className="g" colSpan={cols.filter((c) => c.app === a).length} data-tip={a.name}>
                  <div>
                    <Logo app={a} size={14} />
                    <span>{a.name}</span>
                  </div>
                </th>
              ))}
            </tr>
            <tr ref={heads}>
              {cols.map((c, i) => (
                <th key={i} data-c={i} className={c.f || c.p ? 'v' : 'v first'}>
                  <span>{names[i]}</span>
                  <em>{(c.f ?? c.p) && ((c.f ?? c.p)!.side === 'inputs' ? <LogIn size={12} /> : <LogOut size={12} />)}</em>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {byRoom(v.doc).map(({ room, stations }) => [
              <tr key={`r:${room.id}`} className="g">
                <th>
                  {room.id ? <Clapperboard size={13} /> : <Laptop size={13} />}
                  <span>{room.name}</span>
                  <b className="pt-grow" />
                  {room.id && <More onClick={(e) => v.roomMenu(e, room.id)} />}
                </th>
                <td colSpan={cols.length} />
              </tr>,
              ...stations.map((s) => (
                <tr key={s.id} data-r={s.id} onContextMenu={(e) => v.stationMenu(e, s.id)}>
                  <th>
                    <div className="rt-rh">
                      <Live v={v} id={s.id} />
                      <span>{s.name}</span>
                      <Here v={v} id={s.id} />
                      <b className="pt-grow" />
                      <More onClick={(e) => v.stationMenu(e, s.id)} />
                    </div>
                  </th>
                  {cols.map((c, i) => {
                    const app = hasApp(s, c.app.id);
                    const l = c.p && levelOf(s, c.app.id, c.p);
                    if (l)
                      return (
                        <td key={i} data-c={i} className={app ? '' : 'pt-na'}>
                          {app && (
                            <span className="pt-duo">
                              <i data-k="p" className={l.p ? 'p' : ''} />
                              <i data-k="a" className={l.a ? 'a' : ''} />
                            </span>
                          )}
                        </td>
                      );
                    const on = c.f ? hasFlow(s, c.app.id, c.f.key) : app;
                    return (
                      <td key={i} data-c={i} className={c.f ? (app ? (canPick(c.app, c.f) ? '' : 'pt-fixed') : 'pt-na') : 'first'}>
                        {on && <i className={c.f ? 'ok' : 'pt-all'} />}
                      </td>
                    );
                  })}
                </tr>
              )),
            ])}
          </tbody>
        </table>
      </div>
    </div>
  );
}
