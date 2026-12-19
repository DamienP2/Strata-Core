// Maquette « audit UX » : la coque (barre du haut, menu, cloche, Enregistrer) et les petits morceaux
// communs à toutes les pages (icône du type, état d'un flux, filtres en pastilles, réglage, repli).
// Copie propre à cette maquette (ne touche pas core-shell.tsx).
import { Fragment, useEffect, useState, type ComponentType, type ReactNode } from 'react';
import {
  Archive,
  ArrowRight,
  Bell,
  BrainCircuit,
  ChevronRight,
  Clapperboard,
  Clock,
  CloudDownload,
  EthernetPort,
  FileCog,
  Gauge,
  Globe,
  Gpu as GpuIcon,
  HardDrive,
  KeyRound,
  LayoutDashboard,
  LayoutGrid,
  LogIn,
  LogOut,
  Mail,
  Menu,
  Moon,
  MoreHorizontal,
  Newspaper,
  RotateCcw,
  Save,
  ScrollText,
  Server,
  Settings as SettingsIcon,
  Sun,
  ToggleRight,
  UserRound,
  Users,
  Waypoints,
  X,
} from 'lucide-react';
import { Field, Modal, NavItem, NavSection, SidePage, TopBar, UserMenu, confirmDialog, openContextMenu, setTheme, type MenuEntry } from '@strata/ui';
import { appIcon } from '../src/icons';
import { FLOW_ICON } from '../src/settings/FlowHead';
import {
  ALERTS,
  PAGE_LABEL,
  PLUGINS,
  discardAll,
  go,
  pendingOf,
  pluginOf,
  saveAll,
  showV,
  useAdded,
  useCfg,
  useNav,
  useSetting,
  type Alert,
  type Kind,
  type Meta,
  type PageId,
  type State,
} from './ux-mock';

// ---------- Petits morceaux ----------
const KIND_ICON: Record<Exclude<Kind, 'plugin'>, ComponentType<{ size?: number }>> = {
  '2110': FLOW_ICON.st2110,
  sdi: FLOW_ICON.sdi,
  ndi: FLOW_ICON.ndi,
  ip: FLOW_ICON.ip,
  mire: FLOW_ICON.mire,
};

/** L'icône du type (à la place des initiales C1, DQ…), le logo du plugin pour un plugin. */
export function Ico({ kind, plugin }: { kind: Kind; plugin?: string }) {
  if (kind === 'plugin' || plugin) {
    const I = appIcon(pluginOf(plugin)?.icon ?? '');
    return (
      <span className="ux-ico" title={pluginOf(plugin)?.name}>
        <I size={16} />
      </span>
    );
  }
  const I = KIND_ICON[kind];
  return (
    <span className="ux-ico" title={kindTitle(kind)}>
      <I size={14} />
    </span>
  );
}
const kindTitle = (k: Kind) =>
  ({
    '2110': 'ST 2110',
    sdi: 'SDI',
    ndi: 'NDI',
    ip: 'IP',
    mire: 'Mire',
    plugin: 'Plugin',
  })[k];

/** La pastille d'état, son mot, sa cause : le même composant partout. */
export function FlowState({ s, big }: { s: State; big?: boolean }) {
  return (
    <div className={`ux-state${big ? ' big' : ''}`}>
      <span>
        <span className={`st-dot${s.tone === 'off' ? '' : ` ${s.tone}`}`} />
        {s.label}
      </span>
      {s.cause && <small>{s.cause}</small>}
    </div>
  );
}

/** Un aperçu (une image dessinée), ou le noir. */
export function Pic({ bg, small }: { bg?: string; small?: boolean }) {
  if (!bg) return small ? <span className="core-so-nopic" /> : <div className="core-input-pic">—</div>;
  return <div className="core-input-pic" style={{ background: bg }} />;
}

/** Les filtres d'une liste : des pastilles en haut, avec leur nombre. */
export function Pills<T extends string>({ items, value, onChange }: { items: { id: T; label: string; n?: number }[]; value: T; onChange: (v: T) => void }) {
  return (
    <div className="ux-pills" role="group">
      {items.map((i) => (
        <button key={i.id} type="button" className={`core-chip${i.id === value ? ' on' : ''}`} aria-pressed={i.id === value} onClick={() => onChange(i.id)}>
          {i.label}
          {i.n !== undefined && <small>{i.n}</small>}
        </button>
      ))}
    </div>
  );
}

/** Un réglage en attente : le Field du Core (repère ambre, « avant : … ↺ »), éclairé quand une alerte y mène. */
export function Setting<T extends string | number | boolean>({ k, meta, label, children }: { k: string; meta: Meta; label: ReactNode; children: (v: T, set: (v: T) => void) => ReactNode }) {
  const { v, set, changed } = useSetting<T>(k, meta);
  const hl = useNav((s) => s.hl);
  const nonce = useNav((s) => s.nonce);
  const lit = hl === k;
  useEffect(() => {
    if (lit) document.getElementById(`f-${k}`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  }, [lit, nonce, k]);
  return (
    <div id={`f-${k}`} key={lit ? nonce : 0} className={`ux-f${lit ? ' ux-hl' : ''}`}>
      <Field label={label} group changed={changed}>
        {children(v, set)}
      </Field>
    </div>
  );
}

/** Ce qui est technique : replié. */
export function Fold({ title, n, children, open }: { title: string; n?: number; children: ReactNode; open?: boolean }) {
  return (
    <details className="core-fold" open={open}>
      <summary>
        {title}
        {n !== undefined && <span className="ux-fold-n">{n}</span>}
      </summary>
      <div className="core-fold-body">{children}</div>
    </details>
  );
}

/** Le menu « ⋯ » d'une ligne (toujours à droite, après l'interrupteur). */
export function More({ items }: { items: MenuEntry[] }) {
  return (
    <button type="button" className="st-icon-btn ghost small" aria-label="Plus" onClick={(e) => openContextMenu(e, items)}>
      <MoreHorizontal size={15} />
    </button>
  );
}

/** Un lien interne discret. */
export function Lnk({ to, children }: { to: Parameters<typeof go>[0]; children: ReactNode }) {
  return (
    <a
      className="ux-link"
      href="#"
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        go(to);
      }}
    >
      {children}
    </a>
  );
}

// ---------- Le menu ----------
type Entry = {
  id: PageId;
  icon: ComponentType<{ size?: number }>;
  label?: string;
};
const SECTIONS: { title?: string; items: Entry[] }[] = [
  { items: [{ id: 'overview', icon: LayoutDashboard }] },
  {
    title: 'Exploitation',
    items: [
      { id: 'routage', icon: Waypoints },
      { id: 'entrees', icon: LogIn },
      { id: 'sorties', icon: LogOut },
      { id: 'regies', icon: Clapperboard },
      { id: 'mos', icon: Newspaper },
    ],
  },
  {
    title: 'Plugins',
    items: [
      { id: 'bibliotheque', icon: LayoutGrid },
      ...PLUGINS.map((p) => ({
        id: `plugin/${p.id}` as PageId,
        icon: appIcon(p.icon),
      })),
    ],
  },
  {
    title: 'Surveillance',
    items: [
      { id: 'alertes', icon: Bell },
      { id: 'journal', icon: ScrollText },
      { id: 'notifications', icon: Mail },
    ],
  },
  {
    title: 'Accès',
    items: [
      { id: 'utilisateurs', icon: UserRound },
      { id: 'groupes', icon: Users },
      { id: 'annuaire', icon: KeyRound },
    ],
  },
  {
    title: 'Système',
    items: [
      { id: 'serveur', icon: Globe },
      { id: 'reseau', icon: EthernetPort },
      { id: 'synchro', icon: Clock },
      { id: 'cartes', icon: FLOW_ICON.sdi },
      { id: 'stockage', icon: HardDrive },
      { id: 'gpu', icon: GpuIcon },
      { id: 'profils', icon: FileCog },
      { id: 'fonctions', icon: ToggleRight },
      { id: 'ia', icon: BrainCircuit },
      { id: 'capacites', icon: Gauge },
      { id: 'maj', icon: CloudDownload },
      { id: 'sauvegardes', icon: Archive },
      { id: 'cluster', icon: Server },
    ],
  },
];

const STATUS: Partial<Record<PageId, 'warn' | 'bad'>> = {
  alertes: 'bad',
  stockage: 'bad',
  sorties: 'warn',
  entrees: 'warn',
  reseau: 'warn',
};

function Nav({ page, onPick }: { page: PageId; onPick: () => void }) {
  const cfg = useCfg();
  const added = useAdded();
  const n = (id: PageId) => pendingOf(cfg, id).length + added.list.filter((x) => !added.saved.includes(x) && x.page === id).length;
  return (
    <>
      {SECTIONS.map((s, i) => {
        const total = s.items.reduce((a, e) => a + n(e.id), 0);
        return (
          <div key={i}>
            {s.title && <NavSection title={s.title} pending={total || undefined} />}
            {s.items.map((e) => (
              <NavItem
                key={e.id}
                icon={e.icon}
                label={PAGE_LABEL[e.id]}
                on={e.id === page}
                pending={n(e.id) || undefined}
                count={e.id === 'maj' ? 2 : e.id === 'alertes' ? ALERTS.length : undefined}
                status={STATUS[e.id]}
                onClick={() => {
                  go(e.id);
                  onPick();
                }}
              />
            ))}
          </div>
        );
      })}
    </>
  );
}

// ---------- La barre du haut ----------
function Gauges() {
  const one = (label: string, pct: number, text: string, unit?: string) => (
    <span className="core-gauge">
      <span className="core-gauge-l">{label}</span>
      <span className={`core-gauge-bar${pct >= 90 ? ' bad' : pct >= 70 ? ' warn' : ''}`}>
        <i style={{ width: `${pct}%` }} />
      </span>
      <span className="core-gauge-v">
        {text}
        {unit && <span className="ux-none"> {unit}</span>}
      </span>
    </span>
  );
  return (
    <button type="button" className="core-gauges" onClick={() => go('overview')}>
      {one('CPU', 34, '34 %')}
      {one('RAM', 41, '41 %')}
      {one('GPU', 22, '22 %')}
      {one('Réseau', 31, '↓3,1 ↑2,4', 'Gb/s')}
    </button>
  );
}

/** Le timecode seul (sans le nom de la machine). */
function Timecode() {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let raf = 0;
    const tick = () => {
      setNow(Date.now());
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);
  const d = new Date(now);
  const p = (x: number) => String(x).padStart(2, '0');
  return (
    <span className="st-clock ux-clock" title="Timecode (PTP)">
      <Clock size={13} /> <b>{`${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}:${p(Math.floor(d.getMilliseconds() / 40))}`}</b>
    </span>
  );
}

export function AlertRow({ a, onGo }: { a: Alert; onGo?: () => void }) {
  return (
    <div
      className="ux-alert click"
      role="link"
      tabIndex={0}
      onClick={() => {
        go(a.fix);
        onGo?.();
      }}
    >
      <span className={`st-dot ${a.tone}`} />
      <div style={{ minWidth: 0 }}>
        <b>{a.what}</b>
        <small>
          {a.where} · {a.since}
        </small>
      </div>
      <button type="button" className="st-btn small">
        Régler <ArrowRight size={13} />
      </button>
    </div>
  );
}

function BellPanel({ onClose }: { onClose: () => void }) {
  useEffect(() => {
    const away = (e: Event) => {
      const t = e.target as HTMLElement;
      if (!t.closest('.ux-bell') && !t.closest('.core-bell')) onClose();
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [onClose]);
  return (
    <div className="ux-bell" role="dialog" aria-label="Alertes en cours">
      <header>
        <Bell size={15} /> Alertes en cours <span className="st-badge">{ALERTS.length}</span>
        <span className="st-spacer" />
        <button
          type="button"
          className="st-btn ghost small"
          onClick={() => {
            go('alertes');
            onClose();
          }}
        >
          Tout voir
        </button>
      </header>
      {ALERTS.map((a) => (
        <AlertRow key={a.id} a={a} onGo={onClose} />
      ))}
    </div>
  );
}

// ---------- Enregistrer (n) ----------
function useLines() {
  const cfg = useCfg();
  const added = useAdded();
  const keys = pendingOf(cfg);
  return [
    ...keys.map((k) => {
      const m = cfg.meta[k];
      const show = m?.show ?? showV;
      return {
        id: k,
        path: [PAGE_LABEL[m?.page ?? 'overview'], ...(m?.path ? [m.path] : [])],
        field: m?.field ?? k,
        from: show(cfg.saved[k]),
        to: show(cfg.vals[k]),
        drop: () => useCfg.setState((s) => ({ vals: { ...s.vals, [k]: s.saved[k] } })),
      };
    }),
    ...added.list
      .filter((x) => !added.saved.includes(x))
      .map((x) => ({
        id: x.key,
        path: [PAGE_LABEL[x.page], x.path],
        field: x.label,
        from: '—',
        to: 'Nouveau',
        drop: () => useAdded.setState((a) => ({ list: a.list.filter((y) => y !== x) })),
      })),
  ];
}

function Recap({ onClose }: { onClose: () => void }) {
  const lines = useLines();
  const [busy, setBusy] = useState(false);
  const n = lines.length;
  useEffect(() => {
    if (!n && !busy) onClose();
  }, [n, busy, onClose]);
  const save = () => {
    setBusy(true);
    setTimeout(() => {
      saveAll();
      setBusy(false);
      onClose();
    }, 700);
  };
  return (
    <Modal
      wide
      title={
        <>
          Changements <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && save()}
      footer={
        <button type="submit" className="st-btn primary" disabled={busy}>
          <Save size={14} /> Enregistrer {n} changement{n > 1 ? 's' : ''}
        </button>
      }
    >
      <div className="core-recap">
        {lines.map((l) => (
          <div key={l.id} className="core-recap-l">
            <span className="core-recap-path">
              {l.path.map((p, i) => (
                <Fragment key={i}>
                  <span>{p}</span>
                  <ChevronRight size={12} />
                </Fragment>
              ))}
              <b>{l.field}</b>
            </span>
            <span className="core-recap-v">
              <span className="core-recap-old">{l.from}</span>
              <ArrowRight size={13} />
              <span className="core-recap-new">{l.to}</span>
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" aria-label="Retirer" onClick={l.drop}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

function SaveButtons() {
  const n = useLines().length;
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setOpen(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [n]);
  return (
    <>
      {n > 0 && (
        <span className="core-save">
          <button
            type="button"
            className="st-btn"
            onClick={() =>
              void confirmDialog({
                title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`,
                confirm: 'Tout annuler',
                cancel: 'Garder',
                danger: true,
              }).then((y) => y && discardAll())
            }
          >
            <RotateCcw size={14} /> <span className="ux-wide">Annuler</span>
          </button>
          <button type="button" className="st-btn core-save-go" onClick={() => setOpen(true)}>
            <Save size={14} /> <span className="ux-wide">Enregistrer</span> ({n})
          </button>
        </span>
      )}
      {open && <Recap onClose={() => setOpen(false)} />}
    </>
  );
}

// ---------- La coque ----------
export function Shell({ page, children }: { page: PageId; children: ReactNode }) {
  const [dark, setDark] = useState(true);
  const [bell, setBell] = useState(false);
  const [menu, setMenu] = useState(false);
  return (
    <div className={`st-app${menu ? ' ux-nav-open' : ''}`}>
      <TopBar
        module="Core"
        start={
          <button type="button" className="st-help ux-burger" aria-label="Menu" onClick={() => setMenu(!menu)}>
            {menu ? <X size={18} /> : <Menu size={18} />}
          </button>
        }
        end={
          <>
            <SaveButtons />
            <span className="ux-wide">
              <Gauges />
            </span>
            <button type="button" className={`st-help core-bell${bell ? ' on' : ''}`} title="Alertes en cours" onClick={() => setBell(!bell)}>
              <Bell size={17} />
              <span className="core-bell-dot" />
            </button>
            <span className="ux-wide">
              <Timecode />
            </span>
            <button
              type="button"
              className="st-help ux-wide"
              title="Thème"
              onClick={() => {
                setTheme(dark ? 'light' : 'dark');
                setDark(!dark);
              }}
            >
              {dark ? <Sun size={17} /> : <Moon size={17} />}
            </button>
            <button type="button" className="st-help on" title="Réglages du serveur">
              <SettingsIcon size={17} />
            </button>
            <span className="ux-wide">
              <UserMenu name="Admin" role="Administrateur du serveur" named onLang={() => {}} onTheme={() => {}} onSignOut={() => {}} />
            </span>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav page={page} onPick={() => setMenu(false)} />}>
          {children}
        </SidePage>
        {menu && <div className="ux-nav-back" onClick={() => setMenu(false)} />}
      </div>
      {bell && <BellPanel onClose={() => setBell(false)} />}
    </div>
  );
}
