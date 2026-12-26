// Postes, en liens : la liste des postes par régie (on glisse un poste dans une autre) ; ce que peut le
// poste choisi, dessiné comme le Routage. Un lien est vert (autorisé) ou gris en pointillé ; on le
// change par sa case, son port ou le trait lui-même.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import { createPortal } from 'react-dom';
import { Laptop } from 'lucide-react';
import { Checkbox, Switch, Tag, t } from '@strata/ui';
import { FlowMark } from '../FlowMark';
import { curve } from '../routing/model';
import { ALL, canPick, hasApp, hasFlow, type AppLite, type Flow, type StationDoc } from './model';
import { byRoom, Here, Live, Logo, More, type V } from './Stations';

const cls = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');

export function AccessLegend() {
  return (
    <div className="rt-legend">
      {(
        [
          ['ok', t('Allowed')],
          ['off pt-cut', t('Not allowed')],
        ] as const
      ).map(([c, label]) => (
        <span key={c}>
          <svg width="26" height="8" aria-hidden="true">
            <g className={`rt-lk ${c}`}>
              <path className="vis" d="M1,4 L25,4" />
            </g>
          </svg>
          {label}
        </span>
      ))}
    </div>
  );
}

function List({ v, cur, pick }: { v: V; cur: StationDoc; pick: (id: string) => void }) {
  const [drag, setDrag] = useState<{ s: StationDoc; x: number; y: number; over: string | null } | null>(null);
  const dragged = useRef(0);
  const down = (s: StationDoc, e: React.PointerEvent) => {
    if (s.id === ALL || e.button !== 0 || e.pointerType !== 'mouse' || (e.target as Element).closest('button')) return;
    const [x0, y0] = [e.clientX, e.clientY];
    let on = false;
    const roomAt = (ev: PointerEvent) => (document.elementFromPoint(ev.clientX, ev.clientY)?.closest('[data-room]') as HTMLElement | null)?.dataset.room ?? null;
    const move = (ev: PointerEvent) => {
      if (!on && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 6) return;
      on = true;
      ev.preventDefault();
      setDrag({ s, x: ev.clientX, y: ev.clientY, over: roomAt(ev) });
    };
    const stop = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', up);
      removeEventListener('pointercancel', stop);
      setDrag(null);
    };
    const up = (ev: PointerEvent) => {
      stop();
      if (!on) return;
      dragged.current = Date.now();
      const room = roomAt(ev);
      if (room !== null && room !== s.room) v.move(s.id, room);
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', up);
    addEventListener('pointercancel', stop);
  };
  return (
    <section className="st-card rf-list">
      <header>
        <Laptop size={15} />
        <h2>{t('Stations')}</h2>
        <Tag>{v.doc.stations.length - 1}</Tag>
      </header>
      <nav className="rf-list-body" aria-label={t('Stations')}>
        {byRoom(v.doc).map(({ room, stations }) => (
          <div key={room.id} className={cls('pt-sec', drag && drag.over === room.id && drag.s.room !== room.id && 'pt-over')} data-room={room.id}>
            <div className="pt-h">
              <span>{room.name}</span>
              {room.id && <More onClick={(e) => v.roomMenu(e, room.id)} />}
            </div>
            {stations.map((s) => (
              <div
                key={s.id}
                role="button"
                tabIndex={0}
                data-station={s.id}
                className={cls('ppl-row pt-row', s.id === cur.id && 'on')}
                onClick={() => Date.now() - dragged.current > 300 && pick(s.id)}
                onKeyDown={(e) => e.key === 'Enter' && e.target === e.currentTarget && pick(s.id)}
                onContextMenu={(e) => v.stationMenu(e, s.id)}
                onPointerDown={(e) => down(s, e)}
              >
                <Live v={v} id={s.id} />
                <span className="ppl-txt">
                  <b>{s.name}</b>
                  <span className="pt-lg">{s.access.length ? v.apps.filter((a) => hasApp(s, a.id)).map((a) => <Logo key={a.id} app={a} size={14} />) : <small>—</small>}</span>
                </span>
                <Here v={v} id={s.id} />
                <More onClick={(e) => v.stationMenu(e, s.id)} />
              </div>
            ))}
          </div>
        ))}
      </nav>
      {drag &&
        createPortal(
          <div className="pt-ghost" style={{ left: drag.x + 10, top: drag.y + 8 }}>
            <Laptop size={14} />
            {drag.s.name}
          </div>,
          document.body,
        )}
    </section>
  );
}

interface Drawn {
  id: string;
  d: string;
  on: boolean;
}

export function LinksView({ v, cur, pick }: { v: V; cur: StationDoc; pick: (id: string) => void }) {
  const board = useRef<HTMLDivElement>(null);
  const [geo, setGeo] = useState<{ w: number; h: number; links: Drawn[] }>({ w: 0, h: 0, links: [] });
  const [hov, setHov] = useState<string | null>(null);
  const key = useRef('');
  const rows = v.apps.flatMap((app) => (hasApp(cur, app.id) ? v.flows[app.id].map((f) => ({ id: `${app.id}>${f.port}>${f.key}`, app, f, on: hasFlow(cur, app.id, f.key) })) : []));
  const flip = (id: string) => {
    const r = rows.find((x) => x.id === id);
    if (r && canPick(r.app, r.f)) v.giveFlow(cur.id, r.app, r.f, !r.on);
  };

  const draw = () => {
    const B = board.current;
    if (!B) return;
    const b = B.getBoundingClientRect();
    const mid = (end: string, id: string) => {
      const r = B.querySelector(`[data-${end}="${CSS.escape(id)}"]`)?.getBoundingClientRect();
      return r && r.width ? ([r.left + r.width / 2 - b.left, r.top + r.height / 2 - b.top] as const) : null;
    };
    const links = rows.flatMap((r): Drawn[] => {
      const [far, near] = [mid('far', r.id), mid('near', r.id)];
      if (!far || !near) return [];
      const [A, Z] = r.f.side === 'inputs' ? [far, near] : [near, far];
      return [{ id: r.id, on: r.on, d: curve(A[0], A[1], Z[0], Z[1]) }];
    });
    const g = { w: b.width, h: b.height, links };
    const k = JSON.stringify(g);
    if (k === key.current) return;
    key.current = k;
    setGeo(g);
  };
  const drawRef = useRef(draw);
  drawRef.current = draw;
  useLayoutEffect(() => draw());
  useEffect(() => {
    const ro = new ResizeObserver(() => drawRef.current());
    if (board.current) ro.observe(board.current);
    void document.fonts?.ready.then(() => drawRef.current());
    return () => ro.disconnect();
  }, []);

  const count = (side: Flow['side']) => {
    const l = rows.filter((r) => r.f.side === side);
    return `${l.filter((r) => r.on).length} / ${l.length}`;
  };
  const far = (app: AppLite, side: Flow['side']) =>
    rows
      .filter((r) => r.app === app && r.f.side === side)
      .map(({ id, f, on }, i) => {
        const box = <Checkbox checked={on} disabled={!canPick(app, f)} onChange={() => flip(id)} />;
        const name = (
          <div className="rt-txt pt-tx">
            <span className="pt-n" data-tip={f.name}>
              {f.name}
            </span>
          </div>
        );
        const kind = <span className="rt-kind">{f.kind ? <FlowMark kind={f.kind} height={10} /> : <Logo app={v.apps.find((a) => a.id === f.plugin)} size={14} />}</span>;
        const port = <button type="button" className={cls('rt-port', on && 'on l-ok')} data-far={id} disabled={!canPick(app, f)} aria-label={f.name} onClick={() => flip(id)} />;
        return (
          <div key={id} style={{ gridRow: i + 1 }}>
            <div className={cls('rt-row', !on && 'pt-off')} onMouseEnter={() => setHov(id)} onMouseLeave={() => setHov(null)}>
              {side === 'inputs' ? (
                <>
                  {box}
                  {name}
                  {kind}
                  {port}
                </>
              ) : (
                <>
                  {port}
                  {kind}
                  {name}
                  {box}
                </>
              )}
            </div>
          </div>
        );
      });
  const near = (app: AppLite, side: Flow['side']) =>
    rows
      .filter((r) => r.app === app && r.f.side === side)
      .map(({ id, f, on }, i) => {
        const port = <span className={cls('rt-port rt-read', on && 'on l-ok')} data-near={id} />;
        const name = (
          <div className="rt-txt">
            <span className="rt-pname">{f.portName}</span>
          </div>
        );
        return (
          <div key={id} style={{ gridRow: i + 1 }} className={cls('rt-row', side === 'inputs' ? 'pi' : 'po', !on && 'pt-off')}>
            {side === 'inputs' ? port : name}
            {side === 'inputs' ? name : port}
          </div>
        );
      });

  // Le premier plugin, s'il est ouvert, monte en face des en-têtes.
  const lift = !!v.apps[0] && hasApp(cur, v.apps[0].id);
  const column = (side: Flow['side'], title: string, c: string) => (
    <section className={`st-card rt-col ${c}`} style={{ gridRow: `1 / ${v.apps.length + 3}` }}>
      <header>
        <h2 className="rt-ax">{title}</h2>
        <span className="st-count">{count(side)}</span>
      </header>
    </section>
  );
  return (
    <div className="pt-split">
      <List v={v} cur={cur} pick={pick} />
      <div className="rt-board pt-b" ref={board}>
        <div className="rt-lanes" style={{ gridTemplateRows: `42px repeat(${v.apps.length}, auto) 1fr` }}>
          {column('inputs', t('Sources'), 'rt-src')}
          {column('outputs', t('Destinations'), 'rt-dst')}
          {v.apps.map((app, i) => {
            const on = hasApp(cur, app.id);
            const first = !i && on;
            const at = { gridRow: i + (lift ? 2 : 1), '--i': i } as CSSProperties;
            const lines = cls('rt-lines', on && 'ports', first && 'first');
            const any = on && v.flows[app.id].length > 0;
            const inputs = (
              <div key={`${app.id}s`} className={`${lines} rt-src`} style={at}>
                {far(app, 'inputs')}
              </div>
            );
            // Le plugin d'abord : sur téléphone, ses flux sont dessous.
            return [
              <div key={app.id} className="rt-plg" style={at}>
                <div className={cls('rt-pcard', first && 'first', !on && 'pt-no')} data-app={app.id}>
                  <div className="rt-plug-h">
                    <Logo app={app} />
                    <div className="rt-txt">
                      <span className="pt-n">{app.name}</span>
                    </div>
                    <Switch checked={on} onChange={(x) => v.giveApp(cur.id, app, x)} />
                  </div>
                  {any && (
                    <div className="rt-plug-b">
                      {near(app, 'inputs')}
                      {near(app, 'outputs')}
                    </div>
                  )}
                </div>
              </div>,
              inputs,
              <div key={`${app.id}d`} className={`${lines} rt-dst`} style={at}>
                {far(app, 'outputs')}
              </div>,
            ];
          })}
        </div>
        <svg className="rt-links" viewBox={`0 0 ${geo.w || 1} ${geo.h || 1}`} aria-hidden="true">
          {geo.links.map((l) => (
            <g key={l.id} data-link={l.id} className={cls('rt-lk', l.on ? 'ok' : 'off pt-cut', hov === l.id && 'hi')} onClick={() => flip(l.id)}>
              <path className="vis" d={l.d} />
              <path className="hit" d={l.d} />
            </g>
          ))}
        </svg>
      </div>
    </div>
  );
}
