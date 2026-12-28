// Réglages › Gate : les relais de la DMZ (Strata Gate). Ce qui passe en ce moment, ce qui est permis,
// la liaison. Les réglages attendent comme les autres (changes/) ; l'appairage, couper et retirer
// sont immédiats.
import { useMemo, useState } from 'react';
import { ArrowDownToLine, Check, DoorOpen, Ellipsis, Globe, Plus, Power, Radio, RefreshCw, Server, Trash2, TriangleAlert, X } from 'lucide-react';
import { Button, confirmDialog, Field, formatNumber, IconButton, openContextMenu, Segmented, Switch, t, Tabs, tn, toast } from '@strata/ui';
import { api } from '../api';
import { usePending } from '../changes/store';
import { friendly } from '../errors';
import { useRememberedTab } from '../remember';
import { useResource } from '../resource';
import { PluginIcon } from './hardware/Dest';
import { PageHero } from './PageHero';
import { CopyValue, NewFlowModal, Row } from './NewFlow';
import { gateDoc, type GateDoc, type GatesView, type GateView, type GateLine as Line } from './gateDoc';
import './gate.css';

type Tab = 'now' | 'services' | 'link';
const INSTALL = 'curl -fsSL https://github.com/DamienP2/Strata-Gate/releases/latest/download/install.sh | sudo bash';

const rate = (kbps: number) => (kbps >= 1000 ? `${formatNumber(kbps / 1000, undefined, 1)} Mb/s` : `${Math.round(kbps)} kb/s`);
const clock = (s: number) => {
  const x = Math.max(0, Math.floor(s));
  return `${Math.floor(x / 3600)}:${String(Math.floor(x / 60) % 60).padStart(2, '0')}:${String(x % 60).padStart(2, '0')}`;
};

export function GatePage() {
  const [tab, setTab] = useRememberedTab<Tab>('gate.tab', 'now', ['now', 'services', 'link']);
  const [sel, setSel] = useRememberedTab<string>('gate.sel', '');
  const [adding, setAdding] = useState(false);
  const res = useResource<GatesView>('/api/gates', 'gates', { ms: 2000 });
  const data = res.data;
  if (!data) return <PageHero title="Gate" />;
  const g = data.gates.find((x) => x.id === sel) ?? data.gates[0];
  const act = async (f: () => Promise<unknown>) => {
    try {
      await f();
      await res.reload();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const remove = async (x: GateView) => {
    if (await confirmDialog({ title: t('Remove {name}?', { name: x.name }), message: t('Nothing will go through it any more. Adding it again needs a new code.'), confirm: t('Remove'), danger: true })) void act(() => api('DELETE', `/api/gates/${x.id}`));
  };
  const menu = (e: React.MouseEvent, x: GateView) => openContextMenu(e, [{ label: t('Remove'), icon: <Trash2 size={14} />, danger: true, onClick: () => void remove(x) }]);
  return (
    <>
      <PageHero title="Gate" />
      {!g ? (
        <div className="gt-empty">
          <h3>{t('Open Call, the intercom and the external sources to the Internet, from a server in the DMZ')}</h3>
          <ol>
            <li>
              {t('On the server of the DMZ (Ubuntu or Mac):')}
              <CopyValue value={INSTALL} />
            </li>
            <li>{t('It shows a code at the end: add it here.')}</li>
          </ol>
          <Button variant="primary" icon={<Plus size={14} />} onClick={() => setAdding(true)}>
            {t('Add a Gate')}
          </Button>
        </div>
      ) : (
        <div className="acc grp sd gt">
          <nav className="acc-groups" aria-label="Gate">
            {data.gates.map((x) => (
              <div key={x.id} role="button" tabIndex={0} className={`acc-group${x === g ? ' on' : ''}`} onClick={() => setSel(x.id)} onKeyDown={(e) => e.key === 'Enter' && e.target === e.currentTarget && setSel(x.id)} onContextMenu={(e) => menu(e, x)}>
                <span className="acc-group-av">
                  <DoorOpen size={16} />
                </span>
                <span className="acc-group-txt">
                  <b>{x.name}</b>
                  <small>{x.domain || x.host}</small>
                </span>
                <span className={`gt-on${x.paused ? ' off' : x.connected ? '' : ' bad'}`} title={x.paused ? t('Cut') : x.connected ? t('Connected') : t('Not connected')} />
                <IconButton tip={t('More')} ghost icon={<Ellipsis size={14} />} onClick={(e: React.MouseEvent) => (e.stopPropagation(), menu(e, x))} />
              </div>
            ))}
            <button type="button" className="acc-group sd-new" onClick={() => setAdding(true)}>
              <span className="acc-group-av">
                <Plus size={14} />
              </span>
              <span className="acc-group-txt">
                <b>{t('Add a Gate')}</b>
              </span>
            </button>
          </nav>
          <Detail key={g.id} g={g} data={data} tab={tab} setTab={setTab} act={act} />
        </div>
      )}
      {adding && (
        <AddGate
          first={!data.gates.length}
          onClose={() => setAdding(false)}
          onDone={async (v) => {
            const fresh = v.gates.find((x) => !data.gates.some((y) => y.id === x.id));
            if (fresh) {
              setSel(fresh.id);
              setTab('services');
            }
            setAdding(false);
            await res.reload();
          }}
        />
      )}
    </>
  );
}

type Act = (f: () => Promise<unknown>) => Promise<void>;

function Detail({ g, data, tab, setTab, act }: { g: GateView; data: GatesView; tab: Tab; setTab: (t: Tab) => void; act: Act }) {
  const key = JSON.stringify(gateDoc(g));
  const server = useMemo<GateDoc>(() => JSON.parse(key), [key]);
  const p = usePending<GateDoc>('gate', g.id, server, g.name);
  const d = p.view ?? server;
  return (
    <section className="acc-detail">
      <div className="sd-tabs">
        <Tabs
          label={g.name}
          value={tab}
          onChange={setTab}
          items={[
            { id: 'now', label: t('In progress') },
            { id: 'services', label: t('Permissions') },
            { id: 'link', label: t('gate|Link') },
          ]}
        />
      </div>
      {g.paused ? (
        <div className="gt-err cut">
          <Power size={16} />
          {t('Everything is cut')}
          <span className="st-spacer" />
          <Button size="sm" onClick={() => void act(() => api('POST', `/api/gates/${g.id}/pause`, { on: false }))}>
            {t('Restore')}
          </Button>
        </div>
      ) : (
        !g.connected && (
          <div className="gt-err">
            <TriangleAlert size={16} />
            {g.error ? friendly(g.error) : t('Connecting…')}
          </div>
        )
      )}
      {tab === 'now' && <Now g={g} data={data} act={act} />}
      {tab === 'services' && <Services g={g} d={d} data={data} p={p} />}
      {tab === 'link' && <LinkTab g={g} d={d} data={data} p={p} act={act} />}
    </section>
  );
}

type Pend = ReturnType<typeof usePending<GateDoc>>;

function Wire({ a, b, on }: { a: string; b: string; on: boolean }) {
  return (
    <span className={`gt-wire${on ? '' : ' still'}`}>
      <span className="gt-flow in">
        <i />
      </span>
      <span className="gt-flow out">
        <i />
      </span>
      <em>{a}</em>
      <em>{b}</em>
    </span>
  );
}

function Now({ g, data, act }: { g: GateView; data: GatesView; act: Act }) {
  const n = g.lines.length;
  const cutAll = async () => {
    if (await confirmDialog({ title: t('Cut everything?'), message: t('Nothing goes through {name} until it is restored.', { name: g.name }), confirm: t('Cut everything'), danger: true })) void act(() => api('POST', `/api/gates/${g.id}/pause`, { on: true }));
  };
  const cut = async (x: Line) => {
    if (await confirmDialog({ title: t('Cut {name}?', { name: x.name }), confirm: t('gate|Cut'), danger: true })) void act(() => api('POST', `/api/gates/${g.id}/cut`, { line: x.id }));
  };
  const wire = <Wire a={g.connected ? rate(g.rxKbps) : ''} b={g.connected ? rate(g.txKbps) : ''} on={g.connected && n > 0} />;
  return (
    <>
      <div className="gt-map">
        <span className="gt-node">
          <i>
            <Server size={22} />
          </i>
          <b>Core</b>
          <small>Intranet</small>
        </span>
        {wire}
        <span className="gt-node main">
          <i>
            <DoorOpen size={26} />
          </i>
          <b>{g.name}</b>
          <small>DMZ</small>
        </span>
        {wire}
        <span className="gt-node">
          <i>
            <Globe size={22} />
          </i>
          <b>Internet</b>
          <small>{tn(n, '{n} connection', '{n} connections')}</small>
        </span>
      </div>
      <div className="gt-list">
        <header>
          <h3 className="sd-h">{t('In progress')}</h3>
          <span className="st-spacer" />
          {!g.paused && (
            <Button size="sm" variant="danger" icon={<Power size={13} />} onClick={() => void cutAll()}>
              {t('Cut everything')}
            </Button>
          )}
        </header>
        {n === 0 ? (
          <p className="st-muted">{t('Nothing goes through at the moment.')}</p>
        ) : (
          <table className="gt-tbl">
            <thead>
              <tr>
                <th>{t('Name')}</th>
                <th>{t('Type')}</th>
                <th>{t('Since')}</th>
                <th>{t('Bitrate')}</th>
                <th>{t('Delay')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {g.lines.map((x) => (
                <tr key={x.id}>
                  <td>
                    <span className="gt-name">
                      <span className="gt-ico">{x.app ? <PluginIcon icon={data.apps.find((a) => a.id === x.app)?.icon ?? ''} size={16} /> : <Radio size={16} />}</span>
                      <b>{x.name}</b>
                    </span>
                  </td>
                  <td>
                    <span className="gt-dir">
                      <ArrowDownToLine size={13} />
                      {x.kind}
                    </span>
                  </td>
                  <td className="num">{clock(g.now - x.since)}</td>
                  <td className="num">{rate(x.kbps)}</td>
                  <td className={`num${x.ms > 250 ? ' bad' : ''}`}>{x.ms > 0 ? `${Math.round(x.ms)} ms` : '—'}</td>
                  <td>
                    <IconButton tip={t('gate|Cut')} ghost icon={<X size={14} />} onClick={() => void cut(x)} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}

function Services({ g, d, data, p }: { g: GateView; d: GateDoc; data: GatesView; p: Pend }) {
  const inUse = (n: number) => (n ? <span className="gt-n">{t('{n} in progress', { n })}</span> : <span />);
  return (
    <div className="gt-srv">
      {data.apps.map((a) => {
        const on = d.apps.includes(a.id);
        return (
          <article key={a.id} className={on ? '' : 'off'}>
            <span className="gt-ico">
              <PluginIcon icon={a.icon ?? ''} size={17} />
            </span>
            <span className="gt-t">
              <b>{a.name}</b>
              <small>{a.text}</small>
            </span>
            <code>{d.domain && `${a.id}.${d.domain}`}</code>
            {inUse(g.lines.filter((x) => x.app === a.id).length)}
            <Switch checked={on} title={a.name} onChange={(v) => p.edit((x) => void (x.apps = v ? [...x.apps, a.id].sort() : x.apps.filter((y) => y !== a.id)))} />
          </article>
        );
      })}
      <article className={d.sources ? '' : 'off'}>
        <span className="gt-ico">
          <Radio size={17} />
        </span>
        <span className="gt-t">
          <b>{t('External sources')}</b>
          <small>{t('SRT, RTMP and RIST, received or fetched on demand')}</small>
        </span>
        <code>{d.domain}</code>
        {inUse(g.lines.filter((x) => !x.app).length)}
        <Switch checked={d.sources} title={t('External sources')} onChange={(v) => p.set({ sources: v })} />
      </article>
    </div>
  );
}

function Certificate({ g }: { g: GateView }) {
  const webs = g.webs ?? [];
  const bad = webs.find((w) => w.error || !w.cert || w.cert === 'self');
  if (!webs.length) return <>—</>;
  if (bad)
    return (
      <>
        <TriangleAlert size={14} className="warn" />
        {bad.error ? friendly(bad.error) : t('{host}: in progress', { host: bad.host })}
      </>
    );
  const until = Math.min(...webs.map((w) => w.until ?? Infinity));
  return (
    <>
      <Check size={14} className="ok" />
      {Number.isFinite(until) ? t('Valid until {date}', { date: new Date(until * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'long' }) }) : t('Valid')}
    </>
  );
}

function LinkTab({ g, d, data, p, act }: { g: GateView; d: GateDoc; data: GatesView; p: Pend; act: Act }) {
  const [busy, setBusy] = useState(false);
  const f = data.firewall;
  const update = async () => {
    setBusy(true);
    await act(async () => {
      const r = await api<{ version: string; was: string }>('POST', `/api/gates/${g.id}/update`);
      toast(r.version === r.was ? t('Gate is up to date') : t('Gate restarts in version {v}', { v: r.version }), 'ok');
    });
    setBusy(false);
  };
  return (
    <div className="gt-two">
      <section>
        <h3 className="sd-h">Gate</h3>
        <Field label={t('Name')} changed={p.mark('name').changed}>
          <input value={d.name} onChange={(e) => p.set({ name: e.target.value })} />
        </Field>
        <Field label={t('Domain name')} changed={p.mark('domain').changed}>
          <input className="st-mono" value={d.domain} placeholder="gate.exemple.fr" onChange={(e) => p.set({ domain: e.target.value.trim() })} />
        </Field>
        <Field label={t('Address seen by the Core')} changed={p.mark('host').changed}>
          <input className="st-mono" value={d.host} onChange={(e) => p.set({ host: e.target.value.trim() })} />
        </Field>
        <Field label={t('Role')} group changed={p.mark('spare').changed}>
          <Segmented<'main' | 'spare'>
            value={d.spare ? 'spare' : 'main'}
            onChange={(v) => p.set({ spare: v === 'spare' })}
            options={[
              { value: 'main', label: t('gate|Main') },
              { value: 'spare', label: t('gate|Backup') },
            ]}
          />
        </Field>
        <dl className="gt-facts">
          {d.domain && (
            <>
              <dt>DNS</dt>
              <dd className="gt-dns">
                {d.domain}, *.{d.domain}
              </dd>
            </>
          )}
          <dt>{t('Certificate')}</dt>
          <dd>
            <Certificate g={g} />
          </dd>
          <dt>{t('Version')}</dt>
          <dd>
            {g.version ?? '—'}
            {g.connected && (
              <Button size="sm" variant="ghost" icon={<RefreshCw size={13} />} disabled={busy} onClick={() => void update()}>
                {t('Update')}
              </Button>
            )}
          </dd>
        </dl>
      </section>
      <section>
        <h3 className="sd-h">{t('To open in the firewall')}</h3>
        <div className="gt-fw">
          <header>
            <b>Internet</b>
            <span>{t('gate|to')}</span>
            <b>Gate</b>
          </header>
          <p>
            <code>443</code>
            <span>TCP</span>
            {t('Pages of Call and of the intercom')}
          </p>
          <p>
            <code>{f.turn}</code>
            <span>UDP</span>
            {t('Sound and picture of Call')}
          </p>
          <p>
            <code>
              {f.from} – {f.to}
            </code>
            <span>UDP</span>
            {t('SRT and RIST received')}
          </p>
          <p>
            <code>{f.rtmp}</code>
            <span>TCP</span>
            {t('RTMP received')}
          </p>
          <header>
            <b>Core</b>
            <span>{t('gate|to')}</span>
            <b>Gate</b>
          </header>
          <p>
            <code>{f.link}</code>
            <span>UDP</span>
            {t('The encrypted link')}
          </p>
          <header>
            <b>Gate</b>
            <span>{t('gate|to')}</span>
            <b>Core</b>
          </header>
          <p className="none">
            <Check size={15} />
            {t('No port')}
          </p>
        </div>
      </section>
    </div>
  );
}

function AddGate({ first, onClose, onDone }: { first: boolean; onClose: () => void; onDone: (v: GatesView) => void }) {
  const [name, setName] = useState(first ? 'Gate' : t('Backup Gate'));
  const [host, setHost] = useState('');
  const [code, setCode] = useState('');
  const [spare, setSpare] = useState(!first);
  const [busy, setBusy] = useState(false);
  const letters = code.replace(/[^A-Z0-9]/g, '');
  const create = async () => {
    setBusy(true);
    try {
      onDone(await api<GatesView>('POST', '/api/gates', { name: name.trim(), host: host.trim(), code: `${letters.slice(0, 4)}-${letters.slice(4)}`, spare }));
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <NewFlowModal title={t('Add a Gate')} sub="" icon={<DoorOpen size={16} />} valid={!busy && !!name.trim() && !!host.trim() && letters.length === 8} action={busy ? t('Connecting…') : t('Add')} onClose={onClose} onCreate={() => void create()}>
      <Row label={t('Name')}>
        <input value={name} onChange={(e) => setName(e.target.value)} />
      </Row>
      <Row label={t('Address')}>
        <input className="st-mono" value={host} placeholder="192.168.200.10" onChange={(e) => setHost(e.target.value)} />
      </Row>
      <Row label="Code">
        <input className="st-mono gt-code" value={code} placeholder="XXXX-XXXX" maxLength={9} onChange={(e) => setCode(e.target.value.toUpperCase())} />
      </Row>
      <Row label={t('Role')}>
        <Segmented<'main' | 'spare'>
          value={spare ? 'spare' : 'main'}
          onChange={(v) => setSpare(v === 'spare')}
          options={[
            { value: 'main', label: t('gate|Main') },
            { value: 'spare', label: t('gate|Backup') },
          ]}
        />
      </Row>
      <p className="gt-note">{t('The code is shown on the Gate server at the end of its installation, or with: sudo strata-gate code')}</p>
    </NewFlowModal>
  );
}
