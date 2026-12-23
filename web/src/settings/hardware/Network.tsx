// Système › Réseau, en quatre onglets (une adresse chacun : /reglages/reseau[/st2110|/ndi|/nmos]).
// - Interfaces : un seul tableau, une ligne par port, rangé par carte. Les rôles (Gestion, 2110 A,
//   2110 B, PTP, NDI) se choisissent dans la ligne, en étiquettes ; l'adresse aussi, une seule fois
//   (en DPDK, c'est celle que MTL prend). Le reste des adresses (Ubuntu, DHCP, passerelle, DNS, MTU)
//   dans une petite fenêtre. En DPDK, le lien et le débit viennent de MTL : « DPDK · 25 Gb/s ».
// - ST 2110 : le mode de MTL, l'usage des ports, A et B en lecture, leur charge, la place par format.
// - NDI, NMOS : leurs réglages.
// Tout attend Enregistrer : les rôles et le reste dans le matériel, les adresses dans le réglage `ip`
// d'une interface (changes/kinds.ts), avec le retour arrière automatique du serveur.
import { useEffect, useMemo, useState } from 'react';
import { ArrowDownToLine, ArrowUpFromLine, ArrowUpRight, Cable, Check, ChevronDown, Gauge, ListChecks, Network as NetIcon, Radio, RefreshCw, SlidersHorizontal, Waves } from 'lucide-react';
import { Dropdown, Field, FieldGrid, IconButton, KeyValue, Modal, NumberField, Segmented, Switch, Table, Tag, confirmDialog, formatNumber, openContextMenu, t, tc, toast, type MenuEntry } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { navigate } from '../../router';
import { netPath, type NetTab } from '../nav';
import { usePoll } from '../../poll';
import { usePending, usePendingStore } from '../../changes/store';
import { PageHero, type HeroTab } from '../PageHero';
import { Bento, Tile } from '../Bento';
import { TagInput } from '../TagInput';
import { featureOn, useFeatures } from '../Features';
import { useHardware } from './common';
import { BigMeter, State, type Tone } from './bits';
import { PTP_KVM, editHw, loadHw, switchHw, useHw, useHwMark, useSwitching, type Capacity, type HwConfig, type Nic, type NmosStatus, type PortLoad, type Role, type Snapshot } from './store';

// ---------- Les données ----------

/** Les adresses d'une interface telles que Strata les règle (`GET /api/hardware/ip`). */
interface IfaceIp {
  name: string;
  mode: 'static' | 'dhcp';
  addresses: string[];
  gateway?: string | null;
  dns: string[];
  mtu?: number | null;
}
export interface IpState {
  interfaces: IfaceIp[];
  pendingUntil: number | null;
  reverted: boolean;
  error: string | null;
  defaultRoute: string | null;
}
/** Le réglage `ip` d'une interface (changes/kinds.ts) : Ubuntu, DHCP ou fixe. */
export interface IpDoc {
  mode: 'system' | 'dhcp' | 'static';
  addresses: string[];
  gateway: string;
  dns: string[];
  mtu: number | null;
}
export function ipDocOf(set?: IfaceIp | null): IpDoc {
  if (!set) return { mode: 'system', addresses: [], gateway: '', dns: [], mtu: null };
  return { mode: set.mode, addresses: [...set.addresses], gateway: set.gateway ?? '', dns: [...set.dns], mtu: set.mtu ?? null };
}

/** Le débit d'une interface vue par le noyau (`GET /api/hardware/traffic`), en bits/s. */
type Traffic = Record<string, { rx: number; tx: number }>;

const ROLE_KEYS: Role[] = ['management', 'media1', 'media2', 'ptp', 'ndi'];
const roleLabel = (k: Role) => ({ management: t('Management'), media1: '2110 A', media2: '2110 B', ptp: 'PTP', ndi: 'NDI' })[k];
type Io = NonNullable<HwConfig['network']['mediaIo']>;
const IO: { value: Io; label: () => string; hint: () => string }[] = [
  { value: 'off', label: () => t('No'), hint: () => tc('mtl', 'Stopped') },
  { value: 'kernel', label: () => t('Kernel'), hint: () => tc('mtl', 'Simple') },
  { value: 'afXdp', label: () => 'AF_XDP', hint: () => tc('mtl', 'Fast') },
  { value: 'dpdk', label: () => 'DPDK', hint: () => tc('mtl', 'Exclusive') },
];

const roles = (c: HwConfig) => c.network as Record<Role, string>;
const mediaOf = (c: HwConfig) => [c.network.media1, c.network.media2].filter(Boolean);
/** Le port est tenu par MTL en DPDK (le noyau ne le voit plus). */
const byMtl = (c: HwConfig, name: string) => c.network.mediaIo === 'dpdk' && mediaOf(c).includes(name);

function speed(mb?: number | null) {
  if (!mb) return '';
  return mb >= 1000 ? `${formatNumber(mb / 1000)} Gb/s` : `${mb} Mb/s`;
}
/** Un débit en Mb/s, lisible. */
function rate(mbps: number): string {
  return mbps >= 1000 ? `${formatNumber(mbps / 1000, undefined, 1)} Gb/s` : `${Math.round(mbps)} Mb/s`;
}

/** L'état du lien d'un port et son débit (Mb/s) : vus par MTL en DPDK, par le noyau sinon. */
function linkOf(snap: Snapshot, cap: Capacity | null, traffic: Traffic | null, nic: Nic, used: boolean): { tone: Tone; text: string; rx?: number; tx?: number } {
  const name = nic.name;
  if (nic.dpdk || byMtl(snap.config, name)) {
    const err = snap.media?.ports.find((p) => p.iface === name)?.error;
    if (err) return { tone: 'bad', text: friendly(err) };
    const p = cap?.ports.find((x) => x.iface === name);
    if (p?.up === false) return { tone: 'bad', text: `DPDK · ${t('No link')}` };
    // MTL fermé : rien de mesuré.
    const on = !!p?.shown;
    return { tone: on ? 'ok' : undefined, text: ['DPDK', speed(p?.speed)].filter(Boolean).join(' · '), rx: p?.shown?.rx, tx: p?.shown?.tx };
  }
  const k = traffic?.[name];
  const r = k ? { rx: k.rx / 1e6, tx: k.tx / 1e6 } : {};
  if (nic.up === false) return { tone: used ? 'bad' : undefined, text: t('No link'), ...r };
  return { tone: nic.up ? 'ok' : undefined, text: speed(nic.speed) || '—', ...r };
}

// ---------- Les onglets ----------


/** L'onglet d'un champ changé du matériel ; null : d'une autre page. */
function tabOf(path: unknown[]): NetTab | null {
  const [a, b] = path;
  if (a === 'network') return b === 'mediaIo' || b === 'mediaMode' || b === 'media1Address' || b === 'media2Address' ? 'st2110' : 'interfaces';
  if (a === 'ndi') return 'ndi';
  if (a === 'nmos') return 'nmos';
  return null;
}

export function NetworkPage({ tab: asked = 'interfaces' }: { tab?: NetTab }) {
  const hw = useHardware();
  const edits = useHw((s) => s.edits);
  const ipPending = usePendingStore((s) => s.list.filter((c) => c.kind === 'ip').reduce((n, c) => n + c.edits.length, 0));
  const features = useFeatures((x) => x.list);
  const st2110 = featureOn(features, 'st2110');
  const ndi = featureOn(features, 'ndi');
  const tab: NetTab = (asked === 'st2110' || asked === 'nmos') && !st2110 ? 'interfaces' : asked === 'ndi' && !ndi ? 'interfaces' : asked;
  const ip = usePoll<IpState>('/api/hardware/ip', 2000);
  const cap = usePoll<Capacity>(st2110 && (tab === 'interfaces' || tab === 'st2110') ? '/api/hardware/ports' : null, 2000);
  const traffic = usePoll<Traffic>(tab === 'interfaces' ? '/api/hardware/traffic' : null, 2000);
  const nmos = usePoll<NmosStatus>(st2110 && tab === 'nmos' ? '/api/hardware/nmos' : null, 5000);
  const clock = usePoll<{ ptp: { locked: boolean } }>(tab === 'interfaces' ? '/api/hardware/clock' : null, 5000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const pending = (id: NetTab) => edits.filter((e) => tabOf(e.path as unknown[]) === id).length + (id === 'interfaces' ? ipPending : 0) || undefined;
  const nics = shownNics(snap, draft);
  const tabs: HeroTab[] = [
    { id: 'interfaces', label: t('Interfaces'), count: nics.length, pending: pending('interfaces') },
    ...(st2110 ? [{ id: 'st2110', label: 'ST 2110', pending: pending('st2110') }] : []),
    ...(ndi ? [{ id: 'ndi', label: 'NDI', pending: pending('ndi') }] : []),
    ...(st2110 ? [{ id: 'nmos', label: 'NMOS', pending: pending('nmos') }] : []),
  ];
  const go = (v: NetTab) => navigate(netPath(v));
  return (
    <>
      <PageHero
        title={t('Network')}
        tabs={tabs}
        value={tab}
        onTab={(v) => go(v as NetTab)}
        tabsLabel={t('Network')}
        actions={<IconButton icon={<RefreshCw size={15} />} tip={t('Look again')} size="md" onClick={() => void loadHw()} />}
      />
      {ip && <PendingIp ip={ip} />}
      {tab === 'interfaces' && (
        <Interfaces snap={snap} draft={draft} nics={nics} cap={cap} traffic={traffic} ip={ip} st2110={st2110} ndi={ndi} ptpLocked={!!clock?.ptp.locked} />
      )}
      {tab === 'st2110' && <St2110 snap={snap} draft={draft} cap={cap} ip={ip} onPorts={() => go('interfaces')} />}
      {tab === 'ndi' && <Ndi snap={snap} draft={draft} onPorts={() => go('interfaces')} />}
      {tab === 'nmos' && <Nmos snap={snap} draft={draft} status={nmos} />}
    </>
  );
}

/** Les interfaces montrées : les physiques, et les virtuelles qui ont une adresse ou un rôle. */
function shownNics(snap: Snapshot, draft: HwConfig): Nic[] {
  const n = roles(draft);
  return snap.nics.filter((x) => x.kind !== 'virtual' || x.ipv4.length > 0 || ROLE_KEYS.some((r) => n[r] === x.name));
}

/** Un changement d'adresse à garder ou défaire, avant le retour arrière automatique. */
function PendingIp({ ip }: { ip: IpState }) {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(id);
  }, []);
  if (!ip.pendingUntil) return null;
  const left = Math.max(0, Math.round(ip.pendingUntil - now));
  const act = async (what: 'confirm' | 'revert') => {
    try {
      await api('POST', `/api/hardware/ip/${what}`);
      toast(what === 'confirm' ? t('Network settings kept') : t('Previous network settings restored'));
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <div className="core-pending">
      <span>
        <strong>{t('New network settings to confirm')}</strong> {t('Without confirmation, the previous ones come back in {time}.', { time: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}` })}
      </span>
      <span className="st-spacer" />
      <button type="button" className="st-btn small" onClick={() => void act('revert')}>
        {t('Go back now')}
      </button>
      <button type="button" className="st-btn small primary" onClick={() => void act('confirm')}>
        {t('Keep')}
      </button>
    </div>
  );
}

// ---------- Interfaces ----------

interface RowCtx {
  snap: Snapshot;
  draft: HwConfig;
  cap: Capacity | null;
  traffic: Traffic | null;
  ip: IpState | null;
  keys: Role[];
  ptpLocked: boolean;
}

function Interfaces({ snap, draft, nics, cap, traffic, ip, st2110, ndi, ptpLocked }: { snap: Snapshot; draft: HwConfig; nics: Nic[]; cap: Capacity | null; traffic: Traffic | null; ip: IpState | null; st2110: boolean; ndi: boolean; ptpLocked: boolean }) {
  const [editing, setEditing] = useState<Nic | null>(null);
  const keys = ROLE_KEYS.filter((k) => (k === 'media1' || k === 'media2' ? st2110 : k === 'ndi' ? ndi : true));
  const groups: { title: string; note?: string; list: Nic[]; missing?: boolean }[] = [];
  const cards = new Map<string, Nic[]>();
  const board: Nic[] = [];
  const wifi: Nic[] = [];
  const virt: Nic[] = [];
  for (const x of nics) {
    if (x.kind === 'virtual') virt.push(x);
    else if (x.kind === 'wifi') wifi.push(x);
    else if (x.pci && !x.onboard) cards.set(x.pci, [...(cards.get(x.pci) ?? []), x]);
    else board.push(x);
  }
  for (const [pci, ports] of cards) groups.push({ title: ports[0].model ?? t('Network card'), note: pci, list: ports.sort((a, b) => (a.port ?? 0) - (b.port ?? 0)) });
  if (board.length) groups.push({ title: t('Motherboard'), list: board });
  if (wifi.length) groups.push({ title: 'Wi-Fi', list: wifi });
  if (virt.length) groups.push({ title: t('Virtual'), list: virt });
  // Un rôle donné à une interface qui n'est plus là (carte renommée, retirée).
  const n = roles(draft);
  const gone = [...new Set(keys.map((k) => n[k]).filter((v) => v && v !== PTP_KVM && !snap.nics.some((x) => x.name === v)))];
  if (gone.length) groups.push({ title: t('Not on this server'), list: gone.map((name) => ({ name, ipv4: [], onboard: false })), missing: true });
  const ctx: RowCtx = { snap, draft, cap, traffic, ip, keys, ptpLocked };
  const host = !!snap.ptpKvm || n.ptp === PTP_KVM;
  return (
    <section className="st-card">
      <Table className="core-ctbl core-net">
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
            ...g.list.map((x) => <IfaceRow key={x.name} nic={x} ctx={ctx} missing={g.missing} onMore={() => setEditing(x)} />),
          ])}
          {host && keys.includes('ptp') && [
            <tr key="g-host" className="grp">
              <td colSpan={7}>{t('Host')}</td>
            </tr>,
            <HostRow key="host" ctx={ctx} />,
          ]}
        </tbody>
      </Table>
      {ip?.error && (
        <div className="st-card-body">
          <p className="core-warn">{friendly(ip.error)}</p>
        </div>
      )}
      {editing && <IpModal nic={editing} ip={ip} media={mediaOf(draft).includes(editing.name) && draft.network.management !== editing.name && !!ip?.defaultRoute && ip.defaultRoute !== editing.name} onClose={() => setEditing(null)} />}
    </section>
  );
}

/** Le réglage `ip` d'une interface, en attente : stable tant que le serveur ne change pas. */
function useIp(ip: IpState | null, name: string) {
  const set = ip?.interfaces.find((i) => i.name === name);
  const key = ip ? JSON.stringify(set ?? null) : null;
  const server = useMemo(() => (key === null ? null : ipDocOf(set)), [key]);
  return usePending<IpDoc>('ip', name, server, name);
}

/** Change les rôles : `k` donné à `name` (ou retiré). A et B sont deux ports différents. */
function setRole(k: Role, name: string, on: boolean) {
  editHw((x) => {
    const m = roles(x);
    if (!on) {
      if (m[k] === name) m[k] = '';
      return;
    }
    m[k] = name;
    if (k === 'media1' && m.media2 === name) m.media2 = '';
    if (k === 'media2' && m.media1 === name) m.media1 = '';
  });
}

function RoleTags({ mine, items, title }: { mine: Role[]; items: MenuEntry[]; title?: (k: Role) => string | undefined }) {
  return (
    <button type="button" className="core-net-roles" aria-label={t('Roles')} onClick={(e) => openContextMenu(e, items)}>
      {mine.length ? (
        mine.map((k) => (
          <Tag key={k} title={title?.(k)}>
            {roleLabel(k)}
          </Tag>
        ))
      ) : (
        <span className="st-muted">—</span>
      )}
      <ChevronDown size={13} />
    </button>
  );
}

function IfaceRow({ nic, ctx, missing, onMore }: { nic: Nic; ctx: RowCtx; missing?: boolean; onMore: () => void }) {
  const { snap, draft, cap, traffic, ip, keys } = ctx;
  const name = nic.name;
  const n = roles(draft);
  const was = roles(snap.config);
  const mine = keys.filter((k) => n[k] === name);
  const p = useIp(ip, name);
  const v = p.view ?? ipDocOf(null);
  const dpdk = draft.network.mediaIo === 'dpdk';
  const mtl = !!nic.dpdk || byMtl(draft, name);
  const link = missing ? { tone: 'bad' as Tone, text: t('Not on this server') } : linkOf(snap, cap, traffic, nic, mine.length > 0);
  const dirty = keys.some((k) => (n[k] === name) !== (was[k] === name)) || p.dirty;
  const items: MenuEntry[] = keys.map((k) => {
    const on = n[k] === name;
    // En DPDK, un port média n'est plus au noyau : ni la gestion ni le NDI n'y passent ; une VF ne
    // tient pas le PTP.
    const blocked =
      !on &&
      dpdk &&
      ((mtl && (k === 'management' || k === 'ndi')) || ((k === 'media1' || k === 'media2') && (n.management === name || n.ndi === name)) || (k === 'ptp' && !!nic.vf && mtl));
    const other = n[k] === PTP_KVM ? t('Host') : n[k];
    return {
      label: roleLabel(k),
      icon: <Check size={14} style={{ visibility: on ? 'visible' : 'hidden' }} />,
      side: !on && other ? other : undefined,
      disabled: blocked,
      onClick: () => setRole(k, name, !on),
    };
  });
  const ptpNote = (k: Role) => (k !== 'ptp' ? undefined : mtl ? `MTL (DPDK)${ctx.ptpLocked ? '' : ` · ${t('Not locked')}`}` : nic.phc ? `/dev/${nic.phc}` : t('no hardware clock: less precise'));
  // L'adresse : la fixe ; sinon, en DPDK, celle que MTL prend ; sinon celle que voit le noyau.
  const mtlAddr = snap.media?.ports.find((x) => x.iface === name)?.address || (draft.network.media1 === name ? draft.network.media1Address : draft.network.media2 === name ? draft.network.media2Address : '') || '';
  // Pas encore en DPDK : celle que voit encore le noyau, que MTL gardera.
  const shownAddr = v.mode === 'static' ? (v.addresses[0] ?? '') : (mtl && mtlAddr) || (nic.ipv4[0] ?? '');
  // Le port d'administration réglé par Ubuntu ou en DHCP : sa passerelle se perdrait en passant en
  // fixe dans la ligne ; il se règle par sa fenêtre (adresse et passerelle ensemble).
  const canEdit = !missing && nic.kind !== 'virtual' && !!p.view && !(n.management === name && v.mode !== 'static');
  return (
    <tr className={dirty ? 'core-dirty' : undefined}>
      <td className="core-net-name">
        <strong className="st-mono">{name}</strong>
      </td>
      <td className="core-net-rl">
        <RoleTags mine={mine} items={items} title={ptpNote} />
      </td>
      <td className="core-net-addr">
        {v.mode === 'dhcp' && !mtl ? (
          <span className="core-net-ro">
            <span className="st-mono">{nic.ipv4[0] ?? '—'}</span>
            <Tag>DHCP</Tag>
          </span>
        ) : canEdit ? (
          <input
            className="st-mono"
            aria-label={t('Address')}
            value={shownAddr}
            placeholder="—"
            onChange={(e) =>
              p.edit((x) => {
                const a = e.target.value.trim();
                x.mode = 'static';
                x.addresses = a ? [a, ...x.addresses.slice(1)] : x.addresses.slice(1);
              })
            }
          />
        ) : (
          <span className="st-mono st-muted">{shownAddr || '—'}</span>
        )}
      </td>
      <td className="core-net-link">
        <State tone={link.tone}>{link.text}</State>
      </td>
      <td className="r core-net-rate st-num">
        <Rates rx={link.rx} tx={link.tx} />
      </td>
      <td className="r core-net-mtu st-mono st-muted">{v.mtu ?? nic.mtu ?? '—'}</td>
      <td className="act core-net-act">{canEdit && !mtl && <IconButton ghost icon={<SlidersHorizontal size={14} />} tip="IP" onClick={onMore} />}</td>
    </tr>
  );
}

/** Le PTP tenu par l'hôte (ptp_kvm, dans une VM) : une ligne à lui, son seul rôle est le PTP. */
function HostRow({ ctx }: { ctx: RowCtx }) {
  const { snap, draft } = ctx;
  const on = draft.network.ptp === PTP_KVM;
  const dirty = on !== (snap.config.network.ptp === PTP_KVM);
  const kvm = snap.ptpKvm;
  const other = draft.network.ptp && !on ? draft.network.ptp : undefined;
  const items: MenuEntry[] = [{ label: 'PTP', icon: <Check size={14} style={{ visibility: on ? 'visible' : 'hidden' }} />, side: other, onClick: () => setRole('ptp', PTP_KVM, !on) }];
  return (
    <tr className={dirty ? 'core-dirty' : undefined}>
      <td className="core-net-name">
        <strong className="st-mono">ptp_kvm</strong>
      </td>
      <td className="core-net-rl">
        <RoleTags mine={on ? ['ptp'] : []} items={items} />
      </td>
      <td className="core-net-addr st-mono st-muted">{kvm ?? '—'}</td>
      <td className="core-net-link">{kvm ? <State tone={on ? (ctx.ptpLocked ? 'ok' : 'warn') : undefined}>{t('Host (ptp_kvm)')}</State> : <State tone="bad">{t('ptp_kvm missing')}</State>}</td>
      <td className="r core-net-rate st-muted">—</td>
      <td className="r core-net-mtu st-muted">—</td>
      <td className="act core-net-act" />
    </tr>
  );
}

function Rates({ rx, tx }: { rx?: number | null; tx?: number | null }) {
  if (!rx && !tx) return <span className="st-muted">—</span>;
  return (
    <span className="core-net-rates">
      <ArrowDownToLine size={12} />
      {rate(rx ?? 0)}
      <ArrowUpFromLine size={12} />
      {rate(tx ?? 0)}
    </span>
  );
}

/** Les adresses d'une interface : Ubuntu, DHCP ou fixes, la passerelle, le DNS, le MTU (en attente).
 *  `media` : un port média n'a pas de passerelle (le serveur répondrait par le réseau 2110). */
function IpModal({ nic, ip, media, onClose }: { nic: Nic; ip: IpState | null; media: boolean; onClose: () => void }) {
  const p = useIp(ip, nic.name);
  const [v, setV] = useState<IpDoc>(() => {
    const cur = p.view ?? ipDocOf(null);
    return cur.mode === 'system' && !cur.addresses.length ? { ...cur, addresses: [...nic.ipv4] } : cur;
  });
  const set = (x: Partial<IpDoc>) => setV((o) => ({ ...o, ...x }));
  const list = (s: string) =>
    s
      .split(/[\s,;]+/)
      .map((x) => x.trim())
      .filter(Boolean);
  const [addresses, setAddresses] = useState(v.addresses.join(', '));
  const [dns, setDns] = useState(v.dns.join(', '));
  return (
    <Modal
      title={nic.name}
      onClose={onClose}
      onSubmit={() => {
        p.edit((x) => {
          x.mode = v.mode;
          // Rendue à Ubuntu : ce que Strata réglait est oublié.
          if (v.mode === 'system') Object.assign(x, ipDocOf(null));
          else {
            x.addresses = v.mode === 'static' ? list(addresses) : [];
            x.gateway = v.mode === 'static' && !media ? v.gateway.trim() : '';
            x.dns = list(dns);
            x.mtu = v.mtu;
          }
        });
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
        <Segmented<IpDoc['mode']>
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
            <input className="st-mono" value={addresses} placeholder="10.0.0.2/24" onChange={(e) => setAddresses(e.target.value)} />
          </Field>
          {!media && (
            <Field label={t('Gateway')}>
              <input className="st-mono" value={v.gateway} placeholder="—" onChange={(e) => set({ gateway: e.target.value })} />
            </Field>
          )}
        </FieldGrid>
      )}
      {v.mode !== 'system' && (
        <FieldGrid two>
          <Field label="DNS">
            <input className="st-mono" value={dns} placeholder="—" onChange={(e) => setDns(e.target.value)} />
          </Field>
          <Field label="MTU">
            <input
              className="st-mono"
              value={v.mtu ?? ''}
              placeholder="1500"
              onChange={(e) => {
                const d = e.target.value.replace(/[^0-9]/g, '');
                set({ mtu: d ? Number(d) : null });
              }}
            />
          </Field>
        </FieldGrid>
      )}
    </Modal>
  );
}

// ---------- ST 2110 ----------

function St2110({ snap, draft, cap, ip, onPorts }: { snap: Snapshot; draft: HwConfig; cap: Capacity | null; ip: IpState | null; onPorts: () => void }) {
  const r = draft.network;
  const io = r.mediaIo ?? 'off';
  const redundant = r.mediaMode !== 'separate';
  const mk = useHwMark();
  const ioLabel = (v: unknown) => IO.find((x) => x.value === v)?.label() ?? String(v);
  const useLabel = (v: unknown) => (v === 'separate' ? t('Independent') : '2022-7');
  const media = snap.media;
  const ports = io === 'off' ? [] : (cap?.ports ?? []);
  return (
    <Bento>
      <Tile icon={<Waves size={15} />} title="MTL" span={2}>
        <Field label={t('Mode')} group changed={mk(['network', 'mediaIo'], ioLabel)} hint={IO.find((x) => x.value === io)?.hint()}>
          <Segmented<Io> className="core-seg-full" value={io} onChange={(v) => editHw((x) => void (x.network.mediaIo = v))} options={IO.map((x) => ({ value: x.value, label: x.label() }))} />
        </Field>
        <Field label={t('Use of the two ports')} group changed={mk(['network', 'mediaMode'], useLabel)}>
          <Segmented<'redundant' | 'separate'>
            className="core-seg-full"
            value={redundant ? 'redundant' : 'separate'}
            onChange={(v) => editHw((x) => void (x.network.mediaMode = v))}
            options={[
              { value: 'redundant', label: '2022-7' },
              { value: 'separate', label: t('Independent') },
            ]}
          />
        </Field>
        {io === 'dpdk' && (media?.safe || media?.safeOpen) && <SafeMode noted={!!media.safe} />}
        {media?.problem && !media.active && io !== 'off' && <p className="core-warn">{friendly(media.problem)}</p>}
      </Tile>
      <Tile icon={<NetIcon size={15} />} title="Ports" span={2} right={<IconButton ghost icon={<ArrowUpRight size={14} />} tip={t('Interfaces')} onClick={onPorts} />}>
        <div className="st-kvs core-net-ports">
          <PortLine label="A" name={r.media1} snap={snap} draft={draft} cap={cap} ip={ip} />
          <PortLine label="B" name={r.media2} snap={snap} draft={draft} cap={cap} ip={ip} need={redundant} />
        </div>
      </Tile>
      {ports.map((p) => (
        <PortTile key={p.iface} span={2} p={p} cap={cap!} />
      ))}
      {io !== 'off' && cap && cap.formats.length > 0 && <RoomTile span={ports.length === 1 ? 2 : 4} cap={cap} />}
    </Bento>
  );
}

/** Le mode sûr de MTL (DPDK) : noté, on peut le quitter ; retiré, il reste jusqu'au redémarrage. */
function SafeMode({ noted }: { noted: boolean }) {
  const [busy, setBusy] = useState(false);
  const leave = async () => {
    if (!(await confirmDialog({ title: t('Leave safe mode?'), confirm: t('Retry without') }))) return;
    setBusy(true);
    try {
      await api('DELETE', '/api/hardware/mtl/safe');
      await loadHw();
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  return (
    <div className="core-line">
      <span>
        {t('Safe mode')}
        <span className="st-muted">{noted ? t('CPU pacing · {n} send queues', { n: '8' }) : t('Restart the Core')}</span>
      </span>
      {noted && (
        <button type="button" className="st-btn" disabled={busy} onClick={() => void leave()}>
          {t('Retry without')}
        </button>
      )}
    </div>
  );
}

/** Un port média, en lecture : son interface (choisie dans Interfaces), son lien, son adresse. */
function PortLine({ label, name, snap, draft, cap, ip, need }: { label: string; name: string; snap: Snapshot; draft: HwConfig; cap: Capacity | null; ip: IpState | null; need?: boolean }) {
  const nic = snap.nics.find((x) => x.name === name);
  if (!name || !nic)
    return (
      <KeyValue k={label}>
        {name ? <State tone="bad">{`${name} · ${t('Not on this server')}`}</State> : <State tone={need ? 'warn' : undefined}>—</State>}
      </KeyValue>
    );
  const link = linkOf(snap, cap, null, nic, true);
  const fixed = ip?.interfaces.find((i) => i.name === name && i.mode === 'static')?.addresses[0];
  const addr = fixed || (byMtl(draft, name) ? snap.media?.ports.find((p) => p.iface === name)?.address : nic.ipv4[0]);
  return (
    <KeyValue k={label}>
      <span className="core-net-port">
        <State tone={link.tone} title={link.text}>
          <span className="st-mono">{name}</span>
        </State>
        <span className="st-mono st-muted">{addr || '—'}</span>
      </span>
    </KeyValue>
  );
}

/** La charge d'un port : reçu et envoyé (part du lien), la place au format maison, les files. */
function PortTile({ p, cap, span }: { p: PortLoad; cap: Capacity; span?: number }) {
  const q = p.queues;
  const margin = Math.round(cap.headroom * 100);
  const house = cap.formats.find((f) => f.name === cap.house) ?? cap.formats[0];
  const gauge = (dir: 'rx' | 'tx') => {
    // En DPDK, rien tant que MTL n'est pas ouvert (le noyau n'a plus le port).
    const used = p.shown === undefined ? p.used[dir] : (p.shown?.[dir] ?? null);
    const pct = used != null && p.speed ? (used / p.speed) * 100 : null;
    return (
      <BigMeter
        label={dir === 'rx' ? t('Received') : t('Sent')}
        value={used != null ? rate(used) : '—'}
        right={pct != null ? `${Math.round(pct)} %` : undefined}
        pct={pct}
        tone={pct == null ? undefined : pct >= margin ? 'bad' : pct >= margin - 10 ? 'warn' : undefined}
        title={p.measured ? t('Measured {m} · planned {p}', { m: rate(p.measured[dir]), p: rate(p.planned[dir]) }) : t('Planned {p}', { p: rate(p.planned[dir]) })}
      />
    );
  };
  return (
    <Tile icon={<Gauge size={15} />} title={p.n === 2 ? 'B' : 'A'} span={span} right={p.up === false ? <State tone="bad">{t('Down')}</State> : <span className="st-mono st-muted">{p.iface}</span>}>
      {gauge('rx')}
      {gauge('tx')}
      {house && house.rx != null && house.tx != null && (
        <div className="core-port-foot">
          <span className="st-muted">{house.name}</span>
          <span className="st-num">{t('{rx} received · {tx} sent', { rx: String(house.rx), tx: String(house.tx) })}</span>
        </div>
      )}
      {q?.open && (
        <div className="core-port-foot" title={q.card ? t('The card gives at most {rx} receive and {tx} send queues', { rx: String(q.card.rx), tx: String(q.card.tx) }) : undefined}>
          <span className="st-muted">{t('Card queues')}</span>
          <span className="core-port-queues st-num">{`${q.needed.rx}/${q.open.rx} ↓ · ${q.needed.tx}/${q.open.tx} ↑`}</span>
        </div>
      )}
      {q?.restart && <State tone="warn">{t('Restart Strata Core to open more card queues')}</State>}
    </Tile>
  );
}

/** La place par format : combien de flux tiennent encore, reçus et envoyés. */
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
  const opts = [{ value: '', label: t('Management interface') }, ...shownNics(snap, draft).map((x) => ({ value: x.name, label: x.name, note: x.ipv4[0] ?? '' }))];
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
        // Coupé : la carte n'a que son en-tête.
        children={
          n.enabled ? (
            <>
              {status?.error ? <p className="core-warn">{friendly(status.error)}</p> : status?.running && status.url ? <span className="st-mono st-muted">{status.url}</span> : null}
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
          ) : undefined
        }
      />
    </Bento>
  );
}
