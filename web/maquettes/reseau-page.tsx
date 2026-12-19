// Système › Réseau refaite (maquette) : quatre onglets.
// - Interfaces : un seul tableau, une ligne par port, rangé par carte. Les rôles (Gestion, 2110 A,
//   2110 B, PTP, NDI) se choisissent dans la ligne, en étiquettes ; l'adresse aussi, une seule fois
//   (en DPDK, c'est celle que MTL donne au port). En DPDK, le lien vient de MTL : « DPDK · 25 Gb/s ».
// - ST 2110 : le mode MTL, l'usage des ports, A et B en lecture, leur charge, la place par format.
// - NDI, NMOS : leurs réglages.
// Tout passe par Enregistrer (les repères ambre) ; rien n'est retiré de la page d'avant.
import { useState } from 'react';
import { ArrowDownToLine, ArrowUpFromLine, ArrowUpRight, Cable, Check, ChevronDown, Gauge, ListChecks, Network as NetIcon, Radio, RefreshCw, SlidersHorizontal, Waves } from 'lucide-react';
import { Dropdown, Field, FieldGrid, IconButton, KeyValue, Modal, NumberField, Segmented, Switch, Table, Tag, formatNumber, openContextMenu, t, type MenuEntry } from '@strata/ui';
import { usePoll } from '../src/poll';
import { PageHero, type HeroTab } from '../src/settings/PageHero';
import { Bento, Tile } from '../src/settings/Bento';
import { TagInput } from '../src/settings/TagInput';
import { useHardware } from '../src/settings/hardware/common';
import { BigMeter, State, type Tone } from '../src/settings/hardware/bits';
import { featureOn, useFeatures } from '../src/settings/Features';
import { editHw, loadHw, switchHw, useHw, useHwMark, useSwitching, type Capacity, type HwConfig, type Nic, type NmosStatus, type Snapshot } from '../src/settings/hardware/store';

// ---------- Les données ----------
/** Les adresses d'une interface : celles d'Ubuntu, DHCP, ou fixes ; et son MTU. */
export interface Iface {
  mode: 'system' | 'dhcp' | 'static';
  address: string;
  gateway: string;
  dns: string[];
  mtu: number | null;
}
export type Ifaces = Record<string, Iface>;
type Cfg = HwConfig & { ifaces?: Ifaces };

type RoleKey = 'management' | 'media1' | 'media2' | 'ptp' | 'ndi';
const ROLES: { k: RoleKey; label: string }[] = [
  { k: 'management', label: 'Gestion' },
  { k: 'media1', label: '2110 A' },
  { k: 'media2', label: '2110 B' },
  { k: 'ptp', label: 'PTP' },
  { k: 'ndi', label: 'NDI' },
];
type Io = NonNullable<HwConfig['network']['mediaIo']>;
const IO: { value: Io; label: string; hint: string }[] = [
  { value: 'off', label: 'Non', hint: 'Arrêté' },
  { value: 'kernel', label: 'Noyau', hint: 'Simple' },
  { value: 'afXdp', label: 'AF_XDP', hint: 'Rapide' },
  { value: 'dpdk', label: 'DPDK', hint: 'Exclusif' },
];
type Traffic = Record<string, { rx: number; tx: number }>;

const roles = (c: HwConfig) => c.network as unknown as Record<RoleKey, string>;
const ifaceOf = (c: HwConfig, nic: Nic): Iface => (c as Cfg).ifaces?.[nic.name] ?? { mode: 'system', address: nic.ipv4[0] ?? '', gateway: '', dns: [], mtu: null };
const mediaOf = (c: HwConfig) => [c.network.media1, c.network.media2].filter(Boolean);
/** Le port est tenu par MTL en DPDK (Linux ne le voit plus). */
const byMtl = (c: HwConfig, name: string) => c.network.mediaIo === 'dpdk' && mediaOf(c).includes(name);

function editIface(nic: Nic, fn: (x: Iface) => void) {
  editHw((x) => {
    const c = x as Cfg;
    const cur = ifaceOf(c, nic);
    c.ifaces = { ...(c.ifaces ?? {}), [nic.name]: { ...cur } };
    fn(c.ifaces[nic.name]);
  });
}

function speed(mb?: number | null) {
  if (!mb) return '—';
  return mb >= 1000 ? `${formatNumber(mb / 1000)} Gb/s` : `${mb} Mb/s`;
}
function rate(mbps: number): string {
  return mbps >= 1000 ? `${formatNumber(mbps / 1000, undefined, 1)} Gb/s` : `${Math.round(mbps)} Mb/s`;
}

/** L'état du lien d'un port : vu par MTL en DPDK, par Linux sinon. */
function linkOf(snap: Snapshot, cap: Capacity | null, nic: Nic, used: boolean): { tone: Tone; text: string; rx?: number; tx?: number } {
  if (byMtl(snap.config, nic.name)) {
    const p = cap?.ports.find((x) => x.iface === nic.name);
    if (!p) return { tone: 'warn', text: 'DPDK · arrêté' };
    if (p.up === false) return { tone: 'bad', text: 'DPDK · pas de lien' };
    return { tone: 'ok', text: `DPDK · ${speed(p.speed)}`, rx: p.measured?.rx ?? p.used.rx, tx: p.measured?.tx ?? p.used.tx };
  }
  if (nic.up === false) return { tone: used ? 'bad' : undefined, text: t('No link') };
  return { tone: 'ok', text: speed(nic.speed) };
}

// ---------- Les onglets ----------
type TabId = 'interfaces' | 'st2110' | 'ndi' | 'nmos';

function tabOf(path: unknown[]): TabId | null {
  const [a, b] = path;
  if (a === 'ifaces') return 'interfaces';
  if (a === 'network') return b === 'mediaIo' || b === 'mediaMode' ? 'st2110' : 'interfaces';
  if (a === 'ndi') return 'ndi';
  if (a === 'nmos') return 'nmos';
  return null;
}

export function NetworkPage() {
  const hw = useHardware();
  const edits = useHw((s) => s.edits);
  const features = useFeatures((x) => x.list);
  const st2110 = featureOn(features, 'st2110');
  const ndi = featureOn(features, 'ndi');
  const [tab, setTab] = useState<TabId>('interfaces');
  const cap = usePoll<Capacity>(st2110 ? '/api/hardware/ports' : null, 2000);
  const traffic = usePoll<Traffic>('/api/hardware/traffic', 2000);
  const nmos = usePoll<NmosStatus>(st2110 ? '/api/hardware/nmos' : null, 5000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const pending = (id: TabId) => edits.filter((e) => tabOf(e.path as unknown[]) === id).length || undefined;
  const nics = shownNics(snap, draft);
  const tabs: HeroTab[] = [
    { id: 'interfaces', label: t('Interfaces'), count: nics.length, pending: pending('interfaces') },
    ...(st2110 ? [{ id: 'st2110', label: 'ST 2110', pending: pending('st2110') }] : []),
    ...(ndi ? [{ id: 'ndi', label: 'NDI', pending: pending('ndi') }] : []),
    ...(st2110 ? [{ id: 'nmos', label: 'NMOS', pending: pending('nmos') }] : []),
  ];
  return (
    <>
      <PageHero
        title={t('Network')}
        tabs={tabs}
        value={tab}
        onTab={(v) => setTab(v as TabId)}
        tabsLabel={t('Network')}
        actions={<IconButton icon={<RefreshCw size={15} />} tip={t('Look again')} size="md" onClick={() => void loadHw()} />}
      />
      {tab === 'interfaces' && <Interfaces snap={snap} draft={draft} nics={nics} cap={cap} traffic={traffic} />}
      {tab === 'st2110' && <St2110 snap={snap} draft={draft} cap={cap} onPorts={() => setTab('interfaces')} />}
      {tab === 'ndi' && <Ndi snap={snap} draft={draft} onPorts={() => setTab('interfaces')} />}
      {tab === 'nmos' && <Nmos snap={snap} draft={draft} status={nmos} />}
    </>
  );
}

/** Les interfaces montrées : les physiques, et les virtuelles qui ont une adresse ou un rôle. */
function shownNics(snap: Snapshot, draft: HwConfig): Nic[] {
  const n = roles(draft);
  return snap.nics.filter((x) => x.kind !== 'virtual' || x.ipv4.length > 0 || ROLES.some((r) => n[r.k] === x.name));
}

// ---------- Interfaces ----------
function Interfaces({ snap, draft, nics, cap, traffic }: { snap: Snapshot; draft: HwConfig; nics: Nic[]; cap: Capacity | null; traffic: Traffic | null }) {
  const [editing, setEditing] = useState<Nic | null>(null);
  const groups: { title: string; note?: string; list: Nic[] }[] = [];
  const cards = new Map<string, Nic[]>();
  const board: Nic[] = [];
  const other: Nic[] = [];
  for (const x of nics) {
    if (x.kind === 'virtual' || x.kind === 'wifi') other.push(x);
    else if (x.pci && !x.onboard) cards.set(x.pci, [...(cards.get(x.pci) ?? []), x]);
    else board.push(x);
  }
  for (const [pci, ports] of cards) groups.push({ title: ports[0].model ?? t('Network card'), note: pci, list: ports.sort((a, b) => (a.port ?? 0) - (b.port ?? 0)) });
  if (board.length) groups.push({ title: t('Motherboard'), list: board });
  if (other.length) groups.push({ title: t('Other'), list: other });
  return (
    <section className="st-card">
      <Table className="core-ctbl mq-net">
        <thead>
          <tr>
            <th>{t('Interface')}</th>
            <th>{t('Roles')}</th>
            <th>{t('Address')}</th>
            <th>{t('Link')}</th>
            <th className="r">{t('Rate')}</th>
            <th className="r">MTU</th>
            <th className="act" />
          </tr>
        </thead>
        <tbody>
          {groups.map((g) => [
            <tr key={`g-${g.title}-${g.note ?? ''}`} className="grp">
              <td colSpan={7}>
                {g.title} {g.note && <span className="st-mono">{g.note}</span>}
              </td>
            </tr>,
            ...g.list.map((x) => <IfaceRow key={x.name} nic={x} snap={snap} draft={draft} cap={cap} traffic={traffic} onMore={() => setEditing(x)} />),
          ])}
        </tbody>
      </Table>
      {editing && <IpModal nic={editing} current={ifaceOf(draft, editing)} onClose={() => setEditing(null)} />}
    </section>
  );
}

function IfaceRow({ nic, snap, draft, cap, traffic, onMore }: { nic: Nic; snap: Snapshot; draft: HwConfig; cap: Capacity | null; traffic: Traffic | null; onMore: () => void }) {
  const name = nic.name;
  const n = roles(draft);
  const was = roles(snap.config);
  const mine = ROLES.filter((r) => n[r.k] === name);
  const ifc = ifaceOf(draft, nic);
  const mtl = byMtl(draft, name);
  const link = linkOf(snap, cap, nic, mine.length > 0);
  const rx = link.rx ?? traffic?.[name]?.rx ?? 0;
  const tx = link.tx ?? traffic?.[name]?.tx ?? 0;
  const dirty = ROLES.some((r) => (n[r.k] === name) !== (was[r.k] === name)) || JSON.stringify(ifc) !== JSON.stringify(ifaceOf(snap.config, nic));
  const toggle = (k: RoleKey, on: boolean) =>
    editHw((x) => {
      const m = roles(x);
      if (!on) {
        m[k] = '';
        return;
      }
      m[k] = name;
      // A et B sont deux ports différents.
      if (k === 'media1' && m.media2 === name) m.media2 = '';
      if (k === 'media2' && m.media1 === name) m.media1 = '';
    });
  const dpdk = draft.network.mediaIo === 'dpdk';
  const items: MenuEntry[] = ROLES.map((r) => {
    const on = n[r.k] === name;
    // En DPDK, un port média n'est plus à Linux : ni la gestion ni le NDI n'y passent.
    const blocked = !on && dpdk && ((mtl && (r.k === 'management' || r.k === 'ndi')) || ((r.k === 'media1' || r.k === 'media2') && (n.management === name || n.ndi === name)));
    return {
      label: r.label,
      icon: <Check size={14} style={{ visibility: on ? 'visible' : 'hidden' }} />,
      side: !on && n[r.k] ? n[r.k] : undefined,
      disabled: blocked,
      onClick: () => toggle(r.k, !on),
    };
  });
  return (
    <tr className={dirty ? 'core-dirty' : undefined}>
      <td className="mq-c-name">
        <strong className="st-mono">{name}</strong>
      </td>
      <td className="mq-c-roles">
        <button type="button" className="mq-roles" aria-label={t('Roles')} onClick={(e) => openContextMenu(e, items)}>
          {mine.length ? mine.map((r) => <Tag key={r.k}>{r.label}</Tag>) : <span className="st-muted">—</span>}
          <ChevronDown size={13} />
        </button>
      </td>
      <td className="mq-c-addr">
        {ifc.mode === 'dhcp' && !mtl ? (
          <span className="mq-addr-ro">
            <span className="st-mono">{nic.ipv4[0] ?? '—'}</span>
            <Tag>DHCP</Tag>
          </span>
        ) : (
          <input
            className="st-mono mq-addr"
            aria-label={t('Address')}
            value={ifc.mode === 'static' || mtl ? ifc.address : (nic.ipv4[0] ?? '')}
            placeholder="—"
            onChange={(e) =>
              editIface(nic, (x) => {
                x.mode = 'static';
                x.address = e.target.value.trim();
              })
            }
          />
        )}
      </td>
      <td className="mq-c-link">
        <State tone={link.tone}>{link.text}</State>
      </td>
      <td className="r mq-c-rate st-num">
        {rx || tx ? (
          <span className="mq-rate">
            <ArrowDownToLine size={12} />
            {rate(rx)}
            <ArrowUpFromLine size={12} />
            {rate(tx)}
          </span>
        ) : (
          <span className="st-muted">—</span>
        )}
      </td>
      <td className="r mq-c-mtu st-mono st-muted">{ifc.mtu ?? nic.mtu ?? '—'}</td>
      <td className="act mq-c-act">{!mtl && <IconButton ghost icon={<SlidersHorizontal size={14} />} tip="IP" onClick={onMore} />}</td>
    </tr>
  );
}

/** Le détail des adresses d'une interface : Ubuntu, DHCP ou fixe, la passerelle, le DNS, le MTU. */
function IpModal({ nic, current, onClose }: { nic: Nic; current: Iface; onClose: () => void }) {
  const [v, setV] = useState<Iface>(current);
  const set = (p: Partial<Iface>) => setV((x) => ({ ...x, ...p }));
  const list = (s: string) => s.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean);
  return (
    <Modal
      title={nic.name}
      onClose={onClose}
      onSubmit={() => {
        editIface(nic, (x) => Object.assign(x, v));
        onClose();
      }}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary">
            OK
          </button>
        </>
      }
    >
      <Field label={t('Addresses')} group>
        <Segmented<Iface['mode']>
          className="core-seg-full"
          value={v.mode}
          onChange={(mode) => set({ mode })}
          options={[
            { value: 'system', label: 'Ubuntu' },
            { value: 'dhcp', label: 'DHCP' },
            { value: 'static', label: t('Fixed') },
          ]}
        />
      </Field>
      {v.mode === 'static' && (
        <FieldGrid two>
          <Field label={t('Address and prefix')}>
            <input className="st-mono" value={v.address} placeholder="10.0.0.2/24" onChange={(e) => set({ address: e.target.value })} />
          </Field>
          <Field label={t('Gateway')}>
            <input className="st-mono" value={v.gateway} placeholder="—" onChange={(e) => set({ gateway: e.target.value })} />
          </Field>
        </FieldGrid>
      )}
      {v.mode !== 'system' && (
        <FieldGrid two>
          <Field label="DNS">
            <input className="st-mono" value={v.dns.join(', ')} placeholder="—" onChange={(e) => set({ dns: list(e.target.value) })} />
          </Field>
          <Field label="MTU">
            <input className="st-mono" value={v.mtu ?? ''} placeholder="1500" onChange={(e) => set({ mtu: e.target.value.replace(/[^0-9]/g, '') ? Number(e.target.value.replace(/[^0-9]/g, '')) : null })} />
          </Field>
        </FieldGrid>
      )}
    </Modal>
  );
}

// ---------- ST 2110 ----------
function St2110({ snap, draft, cap, onPorts }: { snap: Snapshot; draft: HwConfig; cap: Capacity | null; onPorts: () => void }) {
  const r = draft.network;
  const io = r.mediaIo ?? 'off';
  const redundant = r.mediaMode !== 'separate';
  const mk = useHwMark();
  const ioLabel = (v: unknown) => IO.find((x) => x.value === v)?.label ?? String(v);
  const useLabel = (v: unknown) => (v === 'separate' ? 'Indépendants' : '2022-7');
  const setIo = (v: Io) =>
    editHw((x) => {
      x.network.mediaIo = v;
    });
  const ports = io === 'off' ? [] : (cap?.ports ?? []);
  return (
    <Bento>
      <Tile icon={<Waves size={15} />} title="MTL" span={2}>
        <Field label={t('Mode')} group changed={mk(['network', 'mediaIo'], ioLabel)} hint={IO.find((x) => x.value === io)?.hint}>
          <Segmented<Io> className="core-seg-full" value={io} onChange={setIo} options={IO.map((x) => ({ value: x.value, label: x.label }))} />
        </Field>
        <Field label={t('Use of the two ports')} group changed={mk(['network', 'mediaMode'], useLabel)}>
          <Segmented<'redundant' | 'separate'>
            className="core-seg-full"
            value={redundant ? 'redundant' : 'separate'}
            onChange={(v) => editHw((x) => void (x.network.mediaMode = v))}
            options={[
              { value: 'redundant', label: '2022-7' },
              { value: 'separate', label: 'Indépendants' },
            ]}
          />
        </Field>
      </Tile>
      <Tile icon={<NetIcon size={15} />} title="Ports" span={2} right={<IconButton ghost icon={<ArrowUpRight size={14} />} tip={t('Interfaces')} onClick={onPorts} />}>
        <div className="st-kvs mq-ports">
          <PortLine label="A" name={r.media1} snap={snap} draft={draft} cap={cap} />
          <PortLine label="B" name={r.media2} snap={snap} draft={draft} cap={cap} need={redundant} />
        </div>
      </Tile>
      {ports.map((p) => (
        <PortTile key={p.iface} span={1} p={p} cap={cap!} />
      ))}
      {io !== 'off' && cap && cap.formats.length > 0 && <RoomTile span={2} cap={cap} />}
    </Bento>
  );
}

/** Un port média, en lecture : son interface (choisie dans Interfaces), son lien, son adresse. */
function PortLine({ label, name, snap, draft, cap, need }: { label: string; name: string; snap: Snapshot; draft: HwConfig; cap: Capacity | null; need?: boolean }) {
  const nic = snap.nics.find((x) => x.name === name);
  if (!name || !nic)
    return (
      <KeyValue k={label}>
        <State tone={need ? 'warn' : undefined}>—</State>
      </KeyValue>
    );
  const link = linkOf(snap, cap, nic, true);
  const addr = byMtl(draft, name) || ifaceOf(draft, nic).mode === 'static' ? ifaceOf(draft, nic).address : nic.ipv4[0];
  return (
    <KeyValue k={label}>
      <span className="mq-port">
        <State tone={link.tone}>
          <span className="st-mono">{name}</span>
        </State>
        <span className="st-mono st-muted">{addr || '—'}</span>
      </span>
    </KeyValue>
  );
}

/** La charge d'un port : reçu et envoyé (part du lien), la place au format maison, les files. */
function PortTile({ p, cap, span }: { p: Capacity['ports'][number]; cap: Capacity; span?: number }) {
  const q = p.queues;
  const margin = Math.round(cap.headroom * 100);
  const house = cap.formats.find((f) => f.name === cap.house) ?? cap.formats[0];
  const gauge = (dir: 'rx' | 'tx') => {
    const used = p.used[dir];
    const pct = p.speed ? (used / p.speed) * 100 : null;
    return (
      <BigMeter
        label={dir === 'rx' ? t('Received') : t('Sent')}
        value={rate(used)}
        right={pct != null ? `${Math.round(pct)} %` : undefined}
        pct={pct}
        tone={pct == null ? undefined : pct >= margin ? 'bad' : pct >= margin - 10 ? 'warn' : undefined}
      />
    );
  };
  return (
    <Tile icon={<Gauge size={15} />} title={p.n === 2 ? 'B' : 'A'} span={span} right={<span className="st-mono st-muted">{p.iface}</span>}>
      {gauge('rx')}
      {gauge('tx')}
      {house && house.rx != null && house.tx != null && (
        <div className="core-port-foot">
          <span className="st-muted">{house.name}</span>
          <span className="st-num">{t('{rx} received · {tx} sent', { rx: String(house.rx), tx: String(house.tx) })}</span>
        </div>
      )}
      {q?.open && (
        <div className="core-port-foot">
          <span className="st-muted">{t('Card queues')}</span>
          <span className="core-port-queues st-num">
            <span>{`${q.needed.rx}/${q.open.rx} ↓ · ${q.needed.tx}/${q.open.tx} ↑`}</span>
          </span>
        </div>
      )}
      {q?.restart && <State tone="warn">{t('Restart Strata Core to open more card queues')}</State>}
    </Tile>
  );
}

function RoomTile({ cap, span }: { cap: Capacity; span?: number }) {
  return (
    <Tile icon={<ListChecks size={15} />} title={t('Room by format')} span={span} flush>
      <Table className="core-ctbl dense">
        <thead>
          <tr>
            <th>{t('Format')}</th>
            <th className="r">{t('Rate')}</th>
            <th className="r">{t('Received')}</th>
            <th className="r">{t('Sent')}</th>
          </tr>
        </thead>
        <tbody>
          {cap.formats.map((f) => (
            <tr key={f.name}>
              <td>{f.name}</td>
              <td className="r st-num st-muted">{rate(f.mbps)}</td>
              <td className="r st-num">{f.rx ?? '—'}</td>
              <td className="r st-num">{f.tx ?? '—'}</td>
            </tr>
          ))}
        </tbody>
      </Table>
    </Tile>
  );
}

// ---------- NDI ----------
function Ndi({ snap, draft, onPorts }: { snap: Snapshot; draft: HwConfig; onPorts: () => void }) {
  const mk = useHwMark();
  return (
    <Bento>
      <Tile icon={<Radio size={15} />} title={t('NDI library')} span={1}>
        <div className="core-ndi-lib">
          {snap.ndi.path ? <State tone="ok">{t('Installed')}</State> : <State tone="warn">{t('Not installed')}</State>}
          {snap.ndi.version && <span className="st-num st-muted">{snap.ndi.version}</span>}
        </div>
      </Tile>
      <Tile icon={<NetIcon size={15} />} title={t('Network')} span={3} right={<IconButton ghost icon={<ArrowUpRight size={14} />} tip={t('Interfaces')} onClick={onPorts} />}>
        <FieldGrid>
          <Field label={t('Interface')}>
            <input className="st-mono" readOnly value={draft.network.ndi || '—'} />
          </Field>
          <Field label={t('Discovery server')} changed={mk(['ndi', 'discovery'])}>
            <input className="st-mono" value={draft.ndi.discovery} placeholder="—" onChange={(e) => editHw((x) => void (x.ndi.discovery = e.target.value))} />
          </Field>
          <Field label={t('Machine name')} changed={mk(['ndi', 'machine'])}>
            <input value={draft.ndi.machine} placeholder={t('The computer’s')} onChange={(e) => editHw((x) => void (x.ndi.machine = e.target.value))} />
          </Field>
        </FieldGrid>
      </Tile>
    </Bento>
  );
}

// ---------- NMOS ----------
function Nmos({ snap, draft, status }: { snap: Snapshot; draft: HwConfig; status: NmosStatus | null }) {
  const n = draft.nmos ?? { enabled: false, port: 3212, interface: '' };
  const set = (fn: (x: NonNullable<HwConfig['nmos']>) => void) =>
    editHw((x) => {
      x.nmos = { ...(x.nmos ?? { enabled: false, port: 3212, interface: '' }) };
      fn(x.nmos);
    });
  const busy = useSwitching('nmos');
  const mk = useHwMark();
  const state = !n.enabled ? undefined : status?.error ? <State tone="bad">{t('Error')}</State> : status?.running ? <State tone="ok">{t('Announced')}</State> : <State tone="warn">{t('Not running')}</State>;
  const opts = [{ value: '', label: t('Management interface') }, ...shownNics(snap, draft).map((x) => ({ value: x.name, label: x.name }))];
  return (
    <Bento>
      <Tile
        icon={<Cable size={15} />}
        title="IS-04 · IS-05"
        span={4}
        right={
          <>
            {state}
            <Switch checked={n.enabled} disabled={busy} onChange={(v) => void switchHw('nmos', '', v, (x) => void (x.nmos = { ...(x.nmos ?? { port: 3212, interface: '' }), enabled: v }))} />
          </>
        }
      >
        {n.enabled ? (
          <>
            {status?.running && status.url && <span className="st-mono st-muted">{status.url}</span>}
            <FieldGrid>
              <Field label={t('Interface')} group changed={mk(['nmos', 'interface'], (v) => String(v || t('Management interface')))}>
                <Dropdown value={n.interface} options={opts} onChange={(v) => set((x) => void (x.interface = v))} />
              </Field>
              <Field label={t('Port')} changed={mk(['nmos', 'port'])}>
                <NumberField value={n.port} min={1} max={65535} onChange={(v) => set((x) => void (x.port = v))} />
              </Field>
            </FieldGrid>
            <FieldGrid two>
              <Field label={t('Allowed controllers')} group changed={mk(['nmos', 'allowed'])}>
                <TagInput value={n.allowed ?? []} onChange={(v) => set((x) => void (x.allowed = v))} placeholder="10.10.0.0/24" />
              </Field>
              <Field label={t('Web pages allowed to connect')} group changed={mk(['nmos', 'origins'])}>
                <TagInput value={n.origins ?? []} onChange={(v) => set((x) => void (x.origins = v))} placeholder="http://10.10.0.5:8080" />
              </Field>
            </FieldGrid>
          </>
        ) : null}
      </Tile>
    </Bento>
  );
}
