// Maquette « audit UX » : les pages de Système. Réseau (seul endroit des rôles), Synchro (PTP état et
// réglages, NTP, cadence maison, timecode), Cartes vidéo (carte choisie dans l'en-tête), Stockage
// (volumes, serveurs, espaces des plugins, seuils), et les pages plus simples.
import { useState, type ReactNode } from 'react';
import { Archive, ArrowUpRight, BrainCircuit, Clock, CloudDownload, EthernetPort, FileCog, Gauge, Globe, Gpu as GpuIcon, HardDrive, Plus, RefreshCw, Server, ToggleRight, Upload } from 'lucide-react';
import { Card, ChangeTag, Dropdown, FieldGrid, Modal, NumberField, Segmented, Switch, TextInput, toast } from '@strata/ui';
import { appIcon } from '../src/icons';
import { FLOW_ICON } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { FlowState, Fold, Ico, Lnk, More, Setting } from './ux-shell';
import { CARDS, DESTS, NICS, PLUGINS, SOURCES, add, dstState, isNew, srcState, useAdded, useAddedCount, useCfg, useLive, useNav, type PageId } from './ux-mock';

const opts = (list: (string | [string, string])[]) => list.map((x) => (typeof x === 'string' ? { value: x, label: x } : { value: x[0], label: x[1] }));
const m = (page: PageId, path: string, field: string) => ({
  page,
  path,
  field,
});
function useTab(def: string) {
  const t = useNav((s) => s.go.tab);
  const [v, setV] = useState(t ?? def);
  return [v, setV] as const;
}

// ---------- Réseau ----------
const ROLES = opts([['', '—'], 'A', 'B', 'PTP', 'NDI', 'Gestion']);

export function Reseau() {
  return (
    <>
      <PageHero
        icon={<EthernetPort size={26} />}
        title="Réseau"
        actions={
          <button type="button" className="st-btn">
            <RefreshCw size={14} /> Rechercher
          </button>
        }
      />
      <section className="st-card">
        <div className="ux-scroll">
          <table className="ux-table">
            <thead>
              <tr>
                <th>Interface</th>
                <th className="ux-hide-m">Adresse</th>
                <th>Lien</th>
                <th className="ux-hide-m">MTU</th>
                <th style={{ width: 200 }}>Rôle</th>
              </tr>
            </thead>
            <tbody>
              {NICS.map((c) => [
                <tr key={c.card}>
                  <th colSpan={5} className="sub">
                    {c.card}
                  </th>
                </tr>,
                ...c.list.map((n) => (
                  <tr key={n.id}>
                    <td>
                      <b className="ux-mono">{n.id}</b> {n.kind && <span className="ux-none">· {n.kind}</span>}
                    </td>
                    <td className="ux-mono ux-hide-m">{n.addr}</td>
                    <td>
                      <FlowState s={{ tone: !n.up ? 'bad' : n.warn ? 'warn' : 'ok', label: n.speed, cause: n.warn }} />
                    </td>
                    <td className="ux-mono ux-hide-m">{n.mtu}</td>
                    <td>
                      <Setting<string>
                        k={`role.${n.id}`}
                        meta={{
                          ...m('reseau', n.id, 'Rôle'),
                          show: (v) => (v ? String(v) : '—'),
                        }}
                        label=""
                      >
                        {(v, set) => <Dropdown value={v} options={ROLES} onChange={set} />}
                      </Setting>
                    </td>
                  </tr>
                )),
              ])}
            </tbody>
          </table>
        </div>
      </section>
    </>
  );
}

// ---------- Synchro ----------
const FORMATS = opts(['2160p50', '1080p50', '1080i50', '1080p25', '720p50']);

export function Synchro() {
  const role = useCfg((s) =>
    Object.entries(s.saved)
      .find(([k, v]) => k.startsWith('role.') && v === 'PTP')?.[0]
      .slice(5),
  );
  return (
    <>
      <PageHero icon={<Clock size={26} />} title="Synchro" />
      <div className="ux-line">
        <span className="st-dot ok" />
        <b>Verrouillé</b>
        <span className="ux-none">Meinberg M1000 · décalage +12 ns · {role ?? '—'}</span>
      </div>
      <div className="ux-cols">
        <Card icon={<Clock size={16} />} title="PTP">
          <FieldGrid two>
            <Setting<string>
              k="ptp.profile"
              meta={{
                ...m('synchro', 'PTP', 'Profil'),
                show: (v) => PROFILES.find((p) => p.value === v)?.label ?? String(v),
              }}
              label="Profil"
            >
              {(v, set) => <Dropdown value={v} options={PROFILES} onChange={set} />}
            </Setting>
            <Setting<number> k="ptp.domain" meta={m('synchro', 'PTP', 'Domaine')} label="Domaine">
              {(v, set) => <NumberField value={v} onChange={set} min={0} max={127} />}
            </Setting>
          </FieldGrid>
          <div className="st-field">
            <span className="st-field-label">Interface</span>
            <div className="ux-bar">
              <span className="ux-mono">{role ?? '—'}</span>
              <Lnk to={{ page: 'reseau', field: `role.${role ?? 'eno1'}` }}>
                Réseau <ArrowUpRight size={12} />
              </Lnk>
            </div>
          </div>
        </Card>
        <Card icon={<Gauge size={16} />} title="Cadence maison">
          <Setting<string> k="ptp.house" meta={m('synchro', '', 'Cadence maison')} label="Format">
            {(v, set) => <Dropdown value={v} options={FORMATS} onChange={set} />}
          </Setting>
        </Card>
        <Card
          icon={<Globe size={16} />}
          title="NTP"
          actions={
            <span className="ux-state">
              <span>
                <span className="st-dot ok" /> Synchronisé
              </span>
            </span>
          }
        >
          <Setting<string> k="ntp.servers" meta={m('synchro', 'NTP', 'Serveurs')} label="Serveurs">
            {(v, set) => <TextInput value={v} onChange={set} />}
          </Setting>
        </Card>
        <Card icon={<Clock size={16} />} title="Timecode">
          <FieldGrid two>
            <Setting<string>
              k="tc.source"
              meta={{
                ...m('synchro', 'Timecode', 'Source'),
                show: (v) => TC.find((p) => p.value === v)?.label ?? String(v),
              }}
              label="Source"
            >
              {(v, set) => <Dropdown value={v} options={TC} onChange={set} />}
            </Setting>
            <Setting<number> k="tc.offset" meta={m('synchro', 'Timecode', 'Décalage')} label="Décalage (images)">
              {(v, set) => <NumberField value={v} onChange={set} min={-25} max={25} />}
            </Setting>
          </FieldGrid>
        </Card>
      </div>
      <Fold title="Détails">
        <div className="ux-kv">
          <span>Grand maître</span>
          <span>00:1b:21:ff:fe:a4:5c:10</span>
          <span>Pas</span>
          <span>1</span>
          <span>ptp4l</span>
          <span>actif · ens4f1 · esclave</span>
          <span>chrony</span>
          <span>PHC /dev/ptp2 · ±40 ns</span>
          <span>Ports média (DPDK)</span>
          <span>PTP tenu par MTL</span>
        </div>
      </Fold>
    </>
  );
}
const PROFILES = opts([
  ['smpte', 'SMPTE 2059-2'],
  ['aes67', 'AES67'],
  ['default', '1588 par défaut'],
]);
const TC = opts([
  ['ptp', 'PTP'],
  ['ltc', 'LTC · DeckLink Quad 2 · SDI 1'],
  ['clock', 'Horloge du serveur'],
]);

// ---------- Cartes vidéo ----------
export function Cartes() {
  const [card, setCard] = useState('q2');
  const c = CARDS.find((x) => x.id === card)!;
  const live = useLive();
  const flowOn = (i: number, dir: string) => {
    const where = `${c.name} · SDI ${i}`;
    if (dir === 'in') {
      const s = SOURCES.find((x) => x.where === where);
      return s
        ? {
            name: s.name,
            st: srcState(live, s),
            go: { page: 'entrees' as PageId, open: s.id },
          }
        : null;
    }
    const d = DESTS.find((x) => x.where === where);
    return d
      ? {
          name: d.name,
          st: dstState(live, d),
          go: { page: 'sorties' as PageId, open: d.id },
        }
      : null;
  };
  const SdiIcon = FLOW_ICON.sdi;
  return (
    <>
      <PageHero
        icon={<SdiIcon size={26} />}
        title="Cartes vidéo"
        actions={
          <div style={{ width: 200 }}>
            <Dropdown value={card} options={CARDS.map((x) => ({ value: x.id, label: x.name }))} onChange={setCard} />
          </div>
        }
      />
      <Card
        icon={<Clock size={16} />}
        title="Référence"
        actions={
          <span className="ux-state">
            <span>
              <span className={`st-dot${c.ref ? ' ok' : ''}`} /> {c.ref ? `REF ${c.ref}` : 'Pas de REF'}
            </span>
          </span>
        }
      >
        <FieldGrid>
          <Setting<string>
            k={`sdi.${c.id}.sync`}
            meta={{
              ...m('cartes', c.name, 'Sorties calées sur'),
              show: (v) => (v === 'ref' ? 'REF' : 'Interne'),
            }}
            label="Sorties calées sur"
          >
            {(v, set) => (
              <Segmented
                value={v}
                options={[
                  { value: 'ref', label: 'REF', disabled: !c.ref },
                  { value: 'int', label: 'Interne' },
                ]}
                onChange={set}
              />
            )}
          </Setting>
          <Setting<number> k={`sdi.${c.id}.lines`} meta={m('cartes', c.name, 'Calage (lignes)')} label="Calage (lignes)">
            {(v, set) => <NumberField value={v} onChange={set} min={-1125} max={1125} />}
          </Setting>
          <Setting<number> k={`sdi.${c.id}.px`} meta={m('cartes', c.name, 'Calage (pixels)')} label="Calage (pixels)">
            {(v, set) => <NumberField value={v} onChange={set} min={-2200} max={2200} />}
          </Setting>
        </FieldGrid>
      </Card>
      <Card icon={<SdiIcon size={16} />} title="Connecteurs">
        <div className="ux-scroll" style={{ margin: '-16px' }}>
          <table className="ux-table">
            <thead>
              <tr>
                <th>Connecteur</th>
                <th>Sens</th>
                <th>Flux</th>
                <th className="ux-hide-m">État</th>
              </tr>
            </thead>
            <tbody>
              {Array.from({ length: c.n }, (_, k) => k + 1).map((i) => (
                <Conn key={`${c.id}${i}`} card={c.id} name={c.name} i={i} flow={flowOn} />
              ))}
            </tbody>
          </table>
        </div>
      </Card>
      <Card icon={<SdiIcon size={16} />} title="Cartes absentes">
        <div className="ux-bar">
          <span className="st-dot" />
          <span>DeckLink 8K Pro</span>
          <span className="ux-none">depuis le 12/12</span>
          <span className="st-spacer" />
          <button type="button" className="st-btn small">
            Oublier
          </button>
        </div>
      </Card>
    </>
  );
}
function Conn({
  card,
  name,
  i,
  flow,
}: {
  card: string;
  name: string;
  i: number;
  flow: (
    i: number,
    dir: string,
  ) => {
    name: string;
    st: ReturnType<typeof srcState>;
    go: { page: PageId; open: string };
  } | null;
}) {
  const dir = useCfg((s) => s.vals[`sdi.${card}.c${i}`]) as string;
  const f = flow(i, dir);
  return (
    <tr>
      <td>SDI {i}</td>
      <td>
        <Setting<string>
          k={`sdi.${card}.c${i}`}
          meta={{
            ...m('cartes', name, `SDI ${i} · sens`),
            show: (v) => (v === 'in' ? 'Entrée' : 'Sortie'),
          }}
          label=""
        >
          {(v, set) => (
            <Segmented
              value={v}
              options={[
                { value: 'in', label: 'Entrée' },
                { value: 'out', label: 'Sortie' },
              ]}
              onChange={set}
            />
          )}
        </Setting>
      </td>
      <td>{f ? <Lnk to={f.go}>{f.name}</Lnk> : <span className="ux-none">—</span>}</td>
      <td className="ux-hide-m">{f ? <FlowState s={f.st} /> : <span className="ux-none">—</span>}</td>
    </tr>
  );
}

// ---------- Stockage ----------
const VOLUMES = [
  { path: '/', name: 'Système', used: 93, free: '14 Go' },
  { path: '/data', name: 'Médias', used: 41, free: '2,2 To' },
  { path: '/mnt/nas-prod', name: 'NAS production', used: 62, free: '7,6 To' },
];
const STORES = [
  {
    name: 'NAS production',
    proto: 'SMB',
    addr: '//nas-prod.regie.local/media',
    ok: true,
  },
  {
    name: 'Archives',
    proto: 'NFS',
    addr: 'archives.regie.local:/export/strata',
    ok: true,
  },
  {
    name: 'Livraison',
    proto: 'SFTP',
    addr: 'sftp://livraison.example.net',
    ok: false,
  },
];
const PLACES = opts([
  ['data', '/data'],
  ['nas', 'NAS production'],
  ['arch', 'Archives'],
]);
const USED: Record<string, number> = { air: 120, livecut: 610, graphics: 8 };

export function Stockage() {
  const [neo, setNeo] = useState(false);
  const added = useAdded((a) => a.list).filter((x) => x.page === 'stockage');
  return (
    <>
      <PageHero icon={<HardDrive size={26} />} title="Stockage" />
      <Card icon={<HardDrive size={16} />} title="Volumes">
        <div className="ux-scroll" style={{ margin: '-16px' }}>
          <table className="ux-table">
            <tbody>
              {VOLUMES.map((v) => (
                <tr key={v.path}>
                  <td>
                    <div className="ux-name">
                      <div>
                        <b>{v.name}</b>
                        <small className="ux-mono">{v.path}</small>
                      </div>
                    </div>
                  </td>
                  <td className="ux-hide-m" style={{ width: '45%' }}>
                    <div className={`ux-meter${v.used >= 90 ? ' bad' : v.used >= 75 ? ' warn' : ''}`}>
                      <i style={{ width: `${v.used}%` }} />
                    </div>
                  </td>
                  <td className="act" style={{ whiteSpace: 'nowrap' }}>
                    {v.used} % · {v.free} libres
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
      <Card
        icon={<Server size={16} />}
        title="Serveurs de stockage"
        actions={
          <button type="button" className="st-btn small" onClick={() => setNeo(true)}>
            <Plus size={14} /> Nouveau serveur
          </button>
        }
      >
        <div className="ux-scroll" style={{ margin: '-16px' }}>
          <table className="ux-table">
            <thead>
              <tr>
                <th>Nom</th>
                <th>Protocole</th>
                <th className="ux-hide-m">Adresse</th>
                <th>État</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {[
                ...STORES.map((s) => ({ ...s, key: s.name })),
                ...added.map((a) => ({
                  name: a.label,
                  proto: a.path.split(' · ')[0],
                  addr: a.path.split(' · ')[1] ?? '',
                  ok: true,
                  key: a.key,
                })),
              ].map((s) => (
                <tr key={s.key}>
                  <td>
                    <b>{s.name}</b> {isNew(s.key) && <ChangeTag kind="new" />}
                  </td>
                  <td>{s.proto}</td>
                  <td className="ux-mono ux-hide-m">{s.addr}</td>
                  <td>
                    <FlowState s={s.ok ? { tone: 'ok', label: 'Joignable' } : { tone: 'bad', label: 'Injoignable' }} />
                  </td>
                  <td className="act">
                    <More items={[{ label: 'Tester', onClick: () => toast('Test…') }, { label: 'Modifier', onClick: () => {} }, 'sep', { label: 'Supprimer', danger: true, onClick: () => {} }]} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
      <Card icon={<HardDrive size={16} />} title="Espaces des plugins">
        <div className="ux-scroll" style={{ margin: '-16px' }}>
          <table className="ux-table">
            <tbody>
              {PLUGINS.map((p) => {
                const I = appIcon(p.icon);
                return (
                  <tr key={p.id}>
                    <td>
                      <div className="ux-name">
                        <span className="ux-ico">
                          <I size={16} />
                        </span>
                        <b>{p.name}</b>
                      </div>
                    </td>
                    <td className="ux-place">
                      <Setting<string>
                        k={`sto.${p.id}.place`}
                        meta={{
                          ...m('stockage', p.name, 'Emplacement'),
                          show: (v) => PLACES.find((x) => x.value === v)?.label ?? String(v),
                        }}
                        label=""
                      >
                        {(v, set) => <Dropdown value={v} options={PLACES} onChange={set} />}
                      </Setting>
                    </td>
                    <td className="ux-hide-m" style={{ width: '25%' }}>
                      <SpaceMeter id={p.id} />
                    </td>
                    <td style={{ width: 130 }}>
                      <Setting<number> k={`sto.${p.id}.limit`} meta={m('stockage', p.name, 'Limite (Go)')} label="">
                        {(v, set) => <NumberField value={v} onChange={set} min={1} suffix=" Go" />}
                      </Setting>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </Card>
      <Card icon={<Gauge size={16} />} title="Seuils">
        <FieldGrid>
          <Setting<number> k="sto.warn" meta={m('stockage', 'Seuils', 'Attention')} label="Attention">
            {(v, set) => <NumberField value={v} onChange={set} min={50} max={99} suffix=" %" />}
          </Setting>
          <Setting<number> k="sto.crit" meta={m('stockage', 'Seuils', 'Critique')} label="Critique">
            {(v, set) => <NumberField value={v} onChange={set} min={50} max={99} suffix=" %" />}
          </Setting>
          <div />
          <Setting<boolean> k="sto.stop" meta={m('stockage', 'Seuils', 'Arrêt des enregistrements')} label="Arrêt des enregistrements">
            {(v, set) => <Switch checked={v} onChange={set} />}
          </Setting>
          <Setting<number> k="sto.stopAt" meta={m('stockage', 'Seuils', 'Arrêt à')} label="Arrêt à">
            {(v, set) => <NumberField value={v} onChange={set} min={50} max={99} suffix=" %" />}
          </Setting>
        </FieldGrid>
      </Card>
      {neo && <NewStore onClose={() => setNeo(false)} />}
    </>
  );
}
function SpaceMeter({ id }: { id: string }) {
  const lim = useCfg((s) => s.vals[`sto.${id}.limit`]) as number;
  const pct = Math.min(100, Math.round((USED[id] / lim) * 100));
  return (
    <div className="ux-bar" style={{ flexWrap: 'nowrap' }}>
      <div className={`ux-meter${pct >= 90 ? ' bad' : pct >= 75 ? ' warn' : ''}`} style={{ flex: 1 }}>
        <i style={{ width: `${pct}%` }} />
      </div>
      <span className="ux-none" style={{ whiteSpace: 'nowrap' }}>
        {USED[id]} Go
      </span>
    </div>
  );
}
function NewStore({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState('');
  const [proto, setProto] = useState('SMB');
  const [addr, setAddr] = useState('');
  const n = useAddedCount('stockage');
  return (
    <Modal
      title="Nouveau serveur de stockage"
      onClose={onClose}
      onSubmit={() => {
        add({
          key: `store.${n}.${name}`,
          page: 'stockage',
          path: `${proto} · ${addr}`,
          label: name || 'Serveur',
        });
        onClose();
      }}
      footer={
        <button type="submit" className="st-btn primary">
          Ajouter
        </button>
      }
    >
      <FieldGrid two>
        <label className="st-field">
          <span className="st-field-label">Nom</span>
          <TextInput value={name} onChange={setName} />
        </label>
        <div className="st-field">
          <span className="st-field-label">Protocole</span>
          <Dropdown value={proto} options={opts(['SMB', 'NFS', 'SFTP', 'FTP', 'WebDAV', 'Dossier'])} onChange={setProto} />
        </div>
      </FieldGrid>
      <label className="st-field">
        <span className="st-field-label">Adresse</span>
        <TextInput value={addr} onChange={setAddr} placeholder="//nas.regie.local/partage" />
      </label>
    </Modal>
  );
}

// ---------- Pages plus simples ----------
export function Serveur() {
  return (
    <>
      <PageHero icon={<Globe size={26} />} title="Serveur" />
      <Card icon={<Globe size={16} />} title="Identité">
        <FieldGrid>
          <Setting<string> k="srv.name" meta={m('serveur', '', 'Nom')} label="Nom">
            {(v, set) => <TextInput value={v} onChange={set} />}
          </Setting>
          <Setting<string> k="srv.tz" meta={m('serveur', '', 'Fuseau')} label="Fuseau">
            {(v, set) => <Dropdown value={v} options={opts(['Europe/Paris', 'Europe/London', 'UTC'])} onChange={set} />}
          </Setting>
          <Setting<boolean> k="srv.https" meta={m('serveur', '', 'HTTPS')} label="HTTPS">
            {(v, set) => <Switch checked={v} onChange={set} />}
          </Setting>
        </FieldGrid>
        <div className="ux-kv">
          <span>Adresses</span>
          <span>https://strata-01.regie.local · 10.0.0.20</span>
          <span>Certificat</span>
          <span>Let’s Encrypt · jusqu’au 14/03/2027</span>
        </div>
      </Card>
    </>
  );
}

export function Gpu() {
  const [tab, setTab] = useTab('cartes');
  const meters = (vals: [string, number][]) =>
    vals.map(([k, v]) => (
      <div key={k} className="ux-bar" style={{ flexWrap: 'nowrap' }}>
        <span style={{ width: 90 }} className="ux-none">
          {k}
        </span>
        <div className="ux-meter" style={{ flex: 1 }}>
          <i style={{ width: `${v}%` }} />
        </div>
        <span className="ux-mono" style={{ width: 44, textAlign: 'right' }}>
          {v} %
        </span>
      </div>
    ));
  return (
    <>
      <PageHero
        icon={<GpuIcon size={26} />}
        title="GPU"
        tabs={[
          { id: 'cartes', label: 'Cartes', count: 2 },
          { id: 'file', label: "File d'attente", count: 1 },
        ]}
        value={tab}
        onTab={setTab}
      />
      {tab === 'cartes' ? (
        <div className="ux-cols">
          {[
            {
              name: 'NVIDIA RTX A4000',
              v: [
                ['Calcul', 22],
                ['Encodage', 35],
                ['Mémoire', 48],
              ] as [string, number][],
              dev: '/dev/dri/renderD128 · PCI 0000:65:00.0 · pilote 560.35',
            },
            {
              name: 'Intel UHD 770',
              v: [
                ['Calcul', 4],
                ['Encodage', 0],
                ['Mémoire', 6],
              ] as [string, number][],
              dev: '/dev/dri/renderD129 · PCI 0000:00:02.0 · i915',
            },
          ].map((g) => (
            <Card key={g.name} icon={<GpuIcon size={16} />} title={g.name}>
              {meters(g.v)}
              <Fold title="Détails de la carte">
                <span className="ux-mono">{g.dev}</span>
              </Fold>
            </Card>
          ))}
        </div>
      ) : (
        <section className="st-card">
          <div className="ux-alert">
            <span className="st-dot ok" />
            <div>
              <b>Air · transcodage</b>
              <small>NVIDIA RTX A4000 · 64 %</small>
            </div>
            <span />
          </div>
        </section>
      )}
    </>
  );
}

const PROFILS: Record<string, { name: string; codec: string; rate: string; by: string }[]> = {
  video: [
    { name: 'Antenne HD', codec: 'H.264', rate: '12 Mb/s', by: 'Diffusion' },
    { name: 'Web', codec: 'H.264', rate: '6 Mb/s', by: 'YouTube' },
    { name: 'Archive', codec: 'XDCAM HD 422', rate: '50 Mb/s', by: 'Air' },
  ],
  image: [{ name: 'Vignette', codec: 'JPEG', rate: '—', by: 'Air' }],
  son: [
    {
      name: 'Stéréo',
      codec: 'AAC',
      rate: '192 kb/s',
      by: 'Diffusion, YouTube',
    },
    { name: 'PCM', codec: 'PCM 24 bits', rate: '2,3 Mb/s', by: 'Air' },
  ],
};
export function Profils() {
  const [tab, setTab] = useTab('video');
  return (
    <>
      <PageHero
        icon={<FileCog size={26} />}
        title="Profils d'encodage"
        tabs={[
          { id: 'video', label: 'Vidéo', count: 3 },
          { id: 'image', label: 'Image', count: 1 },
          { id: 'son', label: 'Son', count: 2 },
        ]}
        value={tab}
        onTab={setTab}
        actions={
          <button type="button" className="st-btn primary">
            <Plus size={14} /> Nouveau profil
          </button>
        }
      />
      <section className="st-card">
        <table className="ux-table">
          <thead>
            <tr>
              <th>Nom</th>
              <th>Codec</th>
              <th>Débit</th>
              <th className="ux-hide-m">Utilisé par</th>
            </tr>
          </thead>
          <tbody>
            {PROFILS[tab].map((p) => (
              <tr key={p.name} className="click">
                <td>
                  <b>{p.name}</b>
                </td>
                <td>{p.codec}</td>
                <td className="ux-mono">{p.rate}</td>
                <td className="ux-hide-m">{p.by}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </>
  );
}

export function Fonctions() {
  const row = (k: string, label: string, state: ReactNode, extra?: ReactNode) => (
    <Setting<boolean> k={k} meta={m('fonctions', '', label)} label={label}>
      {(v, set) => (
        <div className="ux-bar">
          {state}
          <span className="st-spacer" />
          {extra}
          <Switch checked={v} onChange={set} />
        </div>
      )}
    </Setting>
  );
  return (
    <>
      <PageHero icon={<ToggleRight size={26} />} title="Fonctions" />
      <section className="st-card">
        <div className="st-card-body">
          {row('fn.2110', 'ST 2110', <FlowState s={{ tone: 'ok', label: 'Prêt' }} />)}
          {row('fn.ip', 'IP (SRT, RTMP, HLS)', <FlowState s={{ tone: 'ok', label: 'Prêt' }} />)}
          {row(
            'fn.ndi',
            'NDI',
            <FlowState s={{ tone: 'warn', label: 'Non installé' }} />,
            <button type="button" className="st-btn small" onClick={() => toast('Installation de NDI…')}>
              <Upload size={13} /> Installer
            </button>,
          )}
          {row(
            'fn.mxl',
            'MXL',
            <FlowState
              s={{
                tone: 'warn',
                label: 'Ne se charge pas',
                cause: 'Images non partagées avec les plugins',
              }}
            />,
          )}
          <Fold title="Détails">
            <span className="ux-mono">libmxl.so: cannot open shared object file: No such file or directory</span>
          </Fold>
          {row('fn.ai', 'IA', <FlowState s={{ tone: 'ok', label: 'Prêt' }} />)}
        </div>
      </section>
    </>
  );
}

export function Ia() {
  return (
    <>
      <PageHero icon={<BrainCircuit size={26} />} title="IA" />
      <section className="st-card">
        {[
          ['Transcription', 'Whisper large-v3', 'ok', 'Prêt'],
          ['Sous-titres', 'Whisper large-v3', 'ok', 'Prêt'],
          ['Résumé', '—', 'off', 'Sans modèle'],
        ].map(([a, b, tone, st]) => (
          <div key={a} className="ux-alert">
            <span className={`st-dot ${tone === 'ok' ? 'ok' : ''}`} />
            <div>
              <b>{a}</b>
              <small>{b}</small>
            </div>
            <span className="ux-none">{st}</span>
          </div>
        ))}
      </section>
    </>
  );
}

export function Capacites() {
  const [tab, setTab] = useTab('repartition');
  return (
    <>
      <PageHero
        icon={<Gauge size={26} />}
        title="Capacités"
        tabs={[
          { id: 'repartition', label: 'Répartition' },
          { id: 'capacites', label: 'Capacités' },
          { id: 'historique', label: 'Historique' },
        ]}
        value={tab}
        onTab={setTab}
        actions={
          <button type="button" className="st-btn">
            Lancer un test
          </button>
        }
      />
      <section className="st-card">
        <table className="ux-table">
          <thead>
            <tr>
              <th>Flux</th>
              <th>En cours</th>
              <th>Encore possible</th>
            </tr>
          </thead>
          <tbody>
            {[
              ['2110 · 1080i50', 5, 19],
              ['SDI · 1080i50', 6, 6],
              ['SRT · H.264 12 Mb/s', 1, 7],
              ['NDI · 1080p50', 1, 11],
            ].map(([a, b, c]) => (
              <tr key={a as string}>
                <td>{a}</td>
                <td className="ux-mono">{b}</td>
                <td className="ux-mono">{c}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </>
  );
}

export function Maj() {
  const rows = [
    {
      icon: <Ico kind="mire" />,
      name: 'Strata Core',
      from: '0.5.157',
      to: '0.5.160',
    },
    {
      icon: <Ico kind="plugin" plugin="air" />,
      name: 'Air',
      from: '1.4.2',
      to: '1.5.0',
    },
    {
      icon: <Ico kind="plugin" plugin="livecut" />,
      name: 'LiveCut',
      from: '2.0.1',
    },
    {
      icon: <Ico kind="plugin" plugin="graphics" />,
      name: 'Graphics',
      from: '0.9.4',
      archive: true,
    },
  ];
  return (
    <>
      <PageHero
        icon={<CloudDownload size={26} />}
        title="Mises à jour"
        actions={
          <button type="button" className="st-btn primary">
            Tout mettre à jour (2)
          </button>
        }
      />
      <section className="st-card">
        <div className="ux-scroll">
          <table className="ux-table">
            <tbody>
              {rows.map((r) => (
                <tr key={r.name}>
                  <td>
                    <div className="ux-name">
                      {r.name === 'Strata Core' ? (
                        <span className="ux-ico">
                          <Server size={14} />
                        </span>
                      ) : (
                        r.icon
                      )}
                      <b>{r.name}</b>
                    </div>
                  </td>
                  <td className="ux-mono">
                    {r.from}
                    {r.to && ` → ${r.to}`}
                  </td>
                  <td>
                    {r.to ? <span className="st-badge accent">Disponible</span> : r.archive ? <span className="ux-none">Installé depuis une archive</span> : <span className="ux-none">À jour</span>}
                  </td>
                  <td className="act">
                    {r.to ? (
                      <button type="button" className="st-btn small">
                        Mettre à jour
                      </button>
                    ) : r.archive ? (
                      <button type="button" className="st-btn small">
                        <Upload size={13} /> Archive
                      </button>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      <Card icon={<RefreshCw size={16} />} title="Vérification">
        <FieldGrid>
          <Setting<boolean> k="maj.auto" meta={m('maj', '', 'Installer seul la nuit')} label="Installer seul la nuit">
            {(v, set) => <Switch checked={v} onChange={set} />}
          </Setting>
          <Setting<string> k="maj.channel" meta={m('maj', '', 'Canal')} label="Canal">
            {(v, set) => (
              <Segmented
                value={v}
                options={[
                  { value: 'stable', label: 'Stable' },
                  { value: 'beta', label: 'Bêta' },
                ]}
                onChange={set}
              />
            )}
          </Setting>
        </FieldGrid>
      </Card>
      <Fold title="Avancé">
        <div className="ux-kv">
          <span>Dépôt GitHub</span>
          <span>DamienP2/Strata-Core</span>
          <span>Clé GitHub</span>
          <span>—</span>
          <span>Noyau</span>
          <span>6.18.44 · à jour</span>
        </div>
      </Fold>
    </>
  );
}

export function Sauvegardes() {
  return (
    <>
      <PageHero
        icon={<Archive size={26} />}
        title="Sauvegardes"
        actions={
          <button type="button" className="st-btn primary">
            <Plus size={14} /> Sauvegarder maintenant
          </button>
        }
      />
      <section className="st-card">
        <table className="ux-table">
          <tbody>
            {[
              ['19/12/2026 03:00', 'Automatique', '18 Mo'],
              ['18/12/2026 03:00', 'Automatique', '18 Mo'],
              ['16/12/2026 17:42', 'Admin', '17 Mo'],
            ].map(([a, b, c]) => (
              <tr key={a}>
                <td className="ux-mono">{a}</td>
                <td>{b}</td>
                <td className="ux-mono">{c}</td>
                <td className="act">
                  <More items={[{ label: 'Télécharger', onClick: () => {} }, { label: 'Restaurer', onClick: () => {} }, 'sep', { label: 'Supprimer', danger: true, onClick: () => {} }]} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </>
  );
}

export function Cluster() {
  return (
    <>
      <PageHero
        icon={<Server size={26} />}
        title="Cluster"
        actions={
          <button type="button" className="st-btn primary">
            <Plus size={14} /> Ajouter un serveur
          </button>
        }
      />
      <section className="st-card">
        <table className="ux-table">
          <thead>
            <tr>
              <th>Serveur</th>
              <th>Rôle</th>
              <th className="ux-hide-m">Adresse</th>
              <th>État</th>
            </tr>
          </thead>
          <tbody>
            {[
              ['strata-01', 'Principal', '10.0.0.20', true],
              ['strata-02', 'Secondaire', '10.0.0.21', true],
              ['strata-03', 'Secondaire', '10.0.0.22', false],
            ].map(([a, b, c, ok]) => (
              <tr key={a as string}>
                <td>
                  <b>{a}</b>
                </td>
                <td>{b}</td>
                <td className="ux-mono ux-hide-m">{c}</td>
                <td>
                  <FlowState
                    s={
                      ok
                        ? { tone: 'ok', label: 'Joignable' }
                        : {
                            tone: 'bad',
                            label: 'Injoignable',
                            cause: 'depuis 08:12',
                          }
                    }
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </>
  );
}

export const SYS_PAGES: Partial<Record<PageId, () => ReactNode>> = {
  serveur: () => <Serveur />,
  reseau: () => <Reseau />,
  synchro: () => <Synchro />,
  cartes: () => <Cartes />,
  stockage: () => <Stockage />,
  gpu: () => <Gpu />,
  profils: () => <Profils />,
  fonctions: () => <Fonctions />,
  ia: () => <Ia />,
  capacites: () => <Capacites />,
  maj: () => <Maj />,
  sauvegardes: () => <Sauvegardes />,
  cluster: () => <Cluster />,
};
