// Réglages › Serveurs : un maître et ses esclaves (brief § 4 bis). Sur le maître : ce serveur, ses
// esclaves, en ajouter (un code d'invitation), en détacher. Sur un esclave : son maître et ce
// serveur, s'en détacher. Un serveur seul peut se rattacher à un maître.
import { useEffect, useState, type ReactNode } from 'react';
import { ExternalLink, Link2, Plus, Server as ServerIcon, Unlink } from 'lucide-react';
import { Empty, Field, Modal, confirmDialog, t, timeAgo, toast, Table } from '@strata/ui';
import { api } from '../api';
import { friendly, pollError } from '../errors';
import { useJsonState, useMounted, useRepeat } from '../poll';
import { PageHero } from './PageHero';
import { Bento, Tile } from './Bento';
import { Row, State } from './Rows';

interface Member {
  id: string;
  name: string;
  url: string;
  addr?: string | null;
  joined: number;
  up: boolean;
  version?: string | null;
  apps: number;
  problems: number;
}

interface ClusterState {
  id: string;
  role: 'master' | 'member';
  master?: { id: string; name: string; url: string; joined: number; up: boolean; error?: string | null } | null;
  members: Member[];
}

/** Ce serveur : son nom, sa version, son adresse, ses plugins. */
interface Here {
  name: string;
  version: string;
  addresses: { label: string; url: string; app?: string }[];
  apps: { installed: number };
}

const settingsOf = (url: string) => `${url.replace(/\/$/, '')}/reglages/serveur`;

function Invite({ onClose }: { onClose: () => void }) {
  const [inv, setInv] = useState<{ code: string; expiresAt: number } | null>(null);
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    api<{ code: string; expiresAt: number }>('POST', '/api/cluster/invite')
      .then(setInv)
      .catch((e) => {
        toast(friendly(e), 'error');
        onClose();
      });
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const left = inv ? Math.max(0, Math.round((inv.expiresAt - now) / 1000)) : 0;
  return (
    <Modal title={t('Add a server')} icon={<Plus size={16} />} onClose={onClose} footer={<button type="button" className="st-btn" onClick={onClose}>{t('Close')}</button>}>
      {inv && (
        <div className="core-invite">
          <p>{t('On the slave: Settings › Servers › Join a master, with this address and this code.')}</p>
          <div className="core-line">
            <span>{t('Address of this master')}</span>
            <span className="st-mono">{location.origin}</span>
          </div>
          <div className="core-invite-code st-mono">{left > 0 ? inv.code : '— — —'}</div>
          <p className="st-muted core-note">{left > 0 ? t('Valid {m} min {s} s, once.', { m: Math.floor(left / 60), s: left % 60 }) : t('This code has expired.')}</p>
        </div>
      )}
    </Modal>
  );
}

function JoinCard({ onDone, span }: { onDone: () => void; span?: number }) {
  const [url, setUrl] = useState('');
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const join = async () => {
    setBusy(true);
    try {
      const r = await api<{ master: { name: string } }>('POST', '/api/cluster/join', { masterUrl: url, code });
      toast(t('This server is now a slave of {name}', { name: r.master.name }));
      onDone();
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  return (
    <Tile
      icon={<Link2 size={15} />}
      title={t('Join a master')}
      span={span}
      right={
        <button type="button" className="st-btn small primary core-sys-hb" disabled={busy || !url.trim() || !code.trim()} onClick={() => void join()}>
          <Link2 size={13} /> {t('Join')}
        </button>
      }
    >
      <div className="core-sys-form">
        <Field label={t('Address of the master')}>
          <input value={url} placeholder="https://192.168.1.10" onChange={(e) => setUrl(e.target.value)} />
        </Field>
        <Field label={t('Invitation code')}>
          <input className="st-mono" value={code} placeholder="ABCD-EFGH-JK" onChange={(e) => setCode(e.target.value)} />
        </Field>
      </div>
    </Tile>
  );
}

/** La carte de ce serveur : son rôle, son adresse, sa version (et ses plugins). */
function HereCard({ here, role, span, plugins }: { here: Here | null; role: string; span?: number; plugins?: boolean }) {
  const url = (here?.addresses.find((a) => !a.app && a.label === 'Cockpit')?.url ?? '').replace(/\/$/, '');
  return (
    <Tile icon={<ServerIcon size={15} />} title={here?.name ?? '…'} span={span} right={<span className="st-badge">{t('This server')}</span>}>
      <div className="core-sys-rows">
        <Row label={t('Role')}>
          <span className="st-badge">{role}</span>
        </Row>
        <Row label={t('Address')} title={url}>
          <span className="st-mono">{url || '—'}</span>
        </Row>
        <Row label={t('Version')}>
          <span className="st-num">{here?.version ?? '—'}</span>
        </Row>
        {plugins && <Row label={t('Plugins')}>{here?.apps.installed ?? '—'}</Row>}
      </div>
    </Tile>
  );
}

export function Servers() {
  const [st, setSt] = useJsonState<ClusterState | null>(null);
  const [here, setHere] = useState<Here | null>(null);
  const [inviting, setInviting] = useState(false);
  const mounted = useMounted();
  // `alive` : faux une fois la page quittée ; rien ne change alors.
  const read = (alive: () => boolean = mounted) =>
    api<ClusterState>('GET', '/api/cluster')
      .then((r) => alive() && setSt(r))
      .catch((e) => alive() && pollError(e));
  useRepeat('cluster', 3000, (alive) => read(alive));
  useEffect(() => {
    api<Here>('GET', '/api/server')
      .then(setHere)
      .catch(() => {});
  }, []);
  const hero = (actions?: ReactNode) => <PageHero icon={<ServerIcon size={26} />} title={t('Cluster')} actions={actions} />;
  if (!st) return hero();

  const detachMember = async (m: Member) => {
    const ok = await confirmDialog({ title: t('Detach {name}?', { name: m.name }), message: t('It becomes a server on its own again.'), confirm: t('Detach'), danger: true });
    if (!ok) return;
    try {
      await api('DELETE', `/api/cluster/members/${m.id}`);
      void read();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const leave = async () => {
    const ok = await confirmDialog({ title: t('Detach this server?'), message: t('It becomes a server on its own again.'), confirm: t('Detach'), danger: true });
    if (!ok) return;
    try {
      await api('POST', '/api/cluster/detach');
      void read();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };

  if (st.role === 'member' && st.master) {
    const m = st.master;
    return (
      <>
        {hero(
          <button type="button" className="st-btn" onClick={() => void leave()}>
            <Unlink size={14} /> {t('Detach from the master')}
          </button>,
        )}
        <Bento>
          <Tile icon={<ServerIcon size={15} />} title={m.name} span={2} right={m.up ? <State tone="ok">{t('Reachable')}</State> : <State tone="bad">{t('Unreachable')}</State>}>
            <div className="core-sys-rows">
              <Row label={t('Role')}>
                <span className="st-badge">{t('Master')}</span>
              </Row>
              <Row label={t('Address')}>
                <a className="core-sys-url" href={m.url} target="_blank" rel="noreferrer">
                  {m.url}
                </a>
              </Row>
              <Row label={t('Joined')}>{timeAgo(m.joined)}</Row>
              {m.error && (
                <Row label={t('Last error')}>
                  <span className="core-warn">{friendly(m.error)}</span>
                </Row>
              )}
            </div>
          </Tile>
          <HereCard here={here} role={t('Slave')} span={2} />
        </Bento>
      </>
    );
  }

  const n = st.members.length;
  return (
    <>
      {hero(
        <button type="button" className="st-btn primary" onClick={() => setInviting(true)}>
          <Plus size={14} /> {t('Add a server')}
        </button>,
      )}
      <Bento>
        <HereCard here={here} role={n ? t('Master') : t('On its own')} span={1} plugins />
        <Tile icon={<ServerIcon size={15} />} title={t('Slaves')} span={3} right={<span className="st-badge">{n}</span>}>
          {n === 0 ? (
            <Empty text={t('No other server yet')} />
          ) : (
            <div className="core-sys-scroll">
              <Table className="core-sys-table">
                <thead>
                  <tr>
                    <th>{t('Name')}</th>
                    <th>{t('Address')}</th>
                    <th>{t('State')}</th>
                    <th className="r">{t('Plugins')}</th>
                    <th className="r">{t('Problems')}</th>
                    <th className="r">{t('Joined')}</th>
                    <th className="fit" />
                  </tr>
                </thead>
                <tbody>
                  {st.members.map((m) => (
                    <tr key={m.id}>
                      <td>
                        {m.name}
                        {m.version && <span className="sub st-num">{m.version}</span>}
                      </td>
                      <td>
                        <a className="core-sys-url" href={m.url} target="_blank" rel="noreferrer">
                          {m.url}
                        </a>
                        {m.addr && !m.url.includes(m.addr) && <span className="sub st-mono">{m.addr}</span>}
                      </td>
                      <td>{m.up ? <State tone="ok">{t('Reachable')}</State> : <State tone="bad">{t('Unreachable')}</State>}</td>
                      <td className="r">{m.up ? m.apps : '—'}</td>
                      <td className="r">{!m.up ? '—' : m.problems ? <State tone="warn">{m.problems}</State> : 0}</td>
                      <td className="r st-muted">{timeAgo(m.joined)}</td>
                      <td className="r">
                        <span className="core-sys-acts">
                          <a className="st-btn small ghost" href={settingsOf(m.url)} target={`strata-settings-${m.id}`} rel="noreferrer" title={t('Settings of {name}', { name: m.name })}>
                            <ExternalLink size={14} />
                          </a>
                          <button type="button" className="st-btn small ghost" title={t('Detach')} onClick={() => void detachMember(m)}>
                            <Unlink size={14} />
                          </button>
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            </div>
          )}
        </Tile>
        {n === 0 && <JoinCard span={4} onDone={() => void read()} />}
      </Bento>
      {inviting && <Invite onClose={() => setInviting(false)} />}
    </>
  );
}
