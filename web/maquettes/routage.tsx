// Maquette : le routage source → destination, fait seulement dans Flux › Gestion des flux.
// - Un seul menu de source (`SourceSelect`), partout le même : les sources par type (2110, SDI, NDI,
//   IP, Mires, Plugins), chacune avec son logo, son nom, sa pastille (en marche / absente) et, discret,
//   le nombre de destinations qui la reçoivent ; « — » : aucune ; une recherche quand la liste est
//   longue. La source d'une destination n'est montrée que par ce menu : plus de pastille avec croix.
// - Sorties : chaque sortie du serveur a son menu de source (les canaux des plugins y sont des sources).
// - Plugins : chaque entrée d'un plugin a son menu de source.
// - Entrées : qui les reçoit, en lecture (un clic mène à la ligne) ; « + » l'envoie vers une
//   destination, prise ou non.
// - Remplacer la source d'une destination déjà alimentée le demande d'abord.
// - La fenêtre d'un flux et les réglages d'un plugin ne montrent plus que la source, en lecture,
//   qui mène à Gestion des flux.
// Rien ne part avant « Enregistrer » en haut. Faite avec les vrais composants et le vrai CSS du Core ;
// données fausses, sans serveur. Construite par docs/maquettes/build-routage.mjs : docs/maquettes/routage.html.
import { Fragment, StrictMode, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { createRoot } from 'react-dom/client';
import {
  Archive, ArrowLeftRight, ArrowRight, ArrowUpRight, BellRing, BrainCircuit, Check, ChevronDown, ChevronRight, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort, FileCog, FlaskConical,
  Gauge, Globe, Gpu as GpuIcon, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, MonitorPlay, MonitorUp, Moon, Network, Newspaper, Plus, RotateCcw, Save, ScrollText, Search,
  Server as ServersIcon, ServerCog, Settings as SettingsIcon, Share2, Sun, ToggleRight, Users, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import { DialogHost, Dropdown, Modal, NavItem, NavSection, ServerClock, SidePage, Switch, TopBar, addTranslations, confirmDialog, installEscape, installTooltips, setLang, setTheme, t } from '@strata/ui';
import { fr } from '../src/fr';
import { appIcon } from '../src/icons';
import { Band, BandModal, BandState, Bands, Lane } from '../src/settings/FlowBand';
import { FlowLine } from '../src/settings/FlowCard';
import { FLOW_ICON, FLOW_ORDER, flowLabel } from '../src/settings/FlowHead';
import { PageHero } from '../src/settings/PageHero';
import { SourceLogo } from '../src/settings/SourceIdentity';

addTranslations('fr', fr);
setLang('fr');
setTheme('dark');
installTooltips();
installEscape();

// ---------- Les données ----------
type Kind = '2110' | 'sdi' | 'ndi' | 'ip' | 'mire' | 'plugin';
const KIND_LABEL: Record<Kind, string> = { '2110': '2110', sdi: 'SDI', ndi: 'NDI', ip: 'IP', mire: 'Mires', plugin: 'Plugins' };
const KIND_ORDER: Kind[] = ['2110', 'sdi', 'ndi', 'ip', 'mire', 'plugin'];

const svgLogo = (bg: string, fg: string, text: string) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="${bg}"/><text x="32" y="41" font-family="Arial,sans-serif" font-size="24" font-weight="700" fill="${fg}" text-anchor="middle">${text}</text></svg>`)}`;

const PLUGINS = [
  { id: 'air', name: 'Air', icon: 'recplay' },
  { id: 'livecut', name: 'LiveCut', icon: 'scissors' },
  { id: 'graphics', name: 'Graphics', icon: 'layers' },
  { id: 'call', name: 'Call', icon: 'phone' },
];
const plugin = (id: string) => PLUGINS.find((p) => p.id === id)!;

/** Une source : une entrée du serveur, une mire, ou un canal d'un plugin. `pic` : son image (dessinée). */
interface Src {
  key: string;
  label: string;
  kind: Kind;
  on: boolean;
  logo?: string;
  plugin?: string;
  format?: string;
  detail?: string;
  pic?: string;
}
const scene = (a: string, b: string) => `radial-gradient(70% 90% at 30% 35%, ${a}, transparent 70%), linear-gradient(160deg, ${b}, #0b0d10)`;
const SOURCES: Src[] = [
  { key: '2110/cam1', label: 'CAM 1', kind: '2110', on: true, format: '1080i50', detail: 'Sony HDC-5500', pic: scene('#c9a27a', '#3b4a5a') },
  { key: '2110/cam2', label: 'CAM 2', kind: '2110', on: true, format: '1080i50', detail: 'Sony HDC-5500', pic: scene('#b48c6a', '#2f3e52') },
  { key: '2110/cam3', label: 'CAM 3', kind: '2110', on: false, detail: 'Sony HDC-5500' },
  { key: '2110/studio-b', label: 'Studio B', kind: '2110', on: true, format: '1080i50', logo: svgLogo('#1d3557', '#fff', 'SB'), pic: scene('#6f8fb3', '#22324a') },
  { key: 'sdi/1', label: 'Plateau large', kind: 'sdi', on: true, format: '1080i50', detail: 'SDI In 1', pic: scene('#d1b48c', '#4a3b2a') },
  { key: 'sdi/2', label: 'Duplex', kind: 'sdi', on: true, format: '1080i50', detail: 'SDI In 2', pic: scene('#8aa0b8', '#263445') },
  { key: 'sdi/3', label: 'SDI In 3', kind: 'sdi', on: false },
  { key: 'ndi/ptz', label: 'PTZ Plateau', kind: 'ndi', on: true, format: '1080p50', detail: 'PTZ-01 (Plateau)', pic: scene('#9fb59a', '#2a3a2c') },
  { key: 'ndi/invite', label: 'Ordinateur invité', kind: 'ndi', on: false, detail: 'LAPTOP-07 (Zoom)' },
  { key: 'ip/srt', label: 'Correspondant Lyon', kind: 'ip', on: true, format: '1080p25', detail: 'SRT', logo: svgLogo('#e63946', '#fff', 'LY'), pic: scene('#c08a7a', '#3a2626') },
  { key: 'ip/rtmp', label: 'RTMP Régions', kind: 'ip', on: false, detail: 'RTMP' },
  { key: 'pattern/bars', label: 'Barres', kind: 'mire', on: true, format: '1080i50', pic: 'linear-gradient(90deg,#c0c0c0 0 14%,#c0c000 0 28%,#00c0c0 0 42%,#00c000 0 57%,#c000c0 0 71%,#c00000 0 85%,#0000c0 0)' },
  { key: 'pattern/black', label: 'Noir', kind: 'mire', on: true, format: '1080i50', pic: '#000' },
  { key: 'app/air/p1', label: 'Air · Player 1', kind: 'plugin', plugin: 'air', on: true, pic: scene('#7a8fa8', '#1e2733') },
  { key: 'app/air/p2', label: 'Air · Player 2', kind: 'plugin', plugin: 'air', on: true, pic: scene('#8fa87a', '#1f2a1a') },
  { key: 'app/livecut/pgm', label: 'LiveCut · PGM', kind: 'plugin', plugin: 'livecut', on: true, pic: scene('#c9a27a', '#3b4a5a') },
  { key: 'app/graphics/a', label: 'Graphics · PGM A', kind: 'plugin', plugin: 'graphics', on: true, pic: scene('#5a7bd1', '#141c33') },
  { key: 'app/graphics/b', label: 'Graphics · PGM B', kind: 'plugin', plugin: 'graphics', on: false },
  { key: 'app/call/1', label: 'Call · Call 1', kind: 'plugin', plugin: 'call', on: true, pic: scene('#a87a9f', '#2a1a28') },
];
const srcOf = (k: string) => SOURCES.find((s) => s.key === k);
const srcName = (k: string) => (k ? (srcOf(k)?.label ?? k) : '—');

/** Une destination : une sortie du serveur, ou une entrée d'un plugin. */
interface Dest {
  id: string;
  name: string;
  side: 'out' | 'plug';
  kind?: Exclude<Kind, 'mire' | 'plugin'>;
  plugin?: string;
  tag?: string;
  detail?: string;
  /** Son plugin s'en sert. */
  busy?: boolean;
}
const DESTS: Dest[] = [
  { id: 'sdi:o1', name: 'SDI Out 1', side: 'out', kind: 'sdi', detail: 'DeckLink 8K Pro · 1' },
  { id: 'sdi:o2', name: 'SDI Out 2', side: 'out', kind: 'sdi', detail: 'DeckLink 8K Pro · 2' },
  { id: 'sdi:o3', name: 'SDI Out 3', side: 'out', kind: 'sdi', detail: 'DeckLink 8K Pro · 3' },
  { id: 'sdi:o4', name: 'SDI Out 4', side: 'out', kind: 'sdi', detail: 'DeckLink 8K Pro · 4' },
  { id: '2110:pgm', name: 'PGM', side: 'out', kind: '2110', detail: '239.10.1.1' },
  { id: '2110:ret', name: 'Retour plateau', side: 'out', kind: '2110', detail: '239.10.1.2' },
  { id: '2110:aux', name: 'Aux 1', side: 'out', kind: '2110', detail: '239.10.1.3' },
  { id: 'ndi:hab', name: 'Habillage', side: 'out', kind: 'ndi', detail: 'STRATA-01 (Habillage)' },
  { id: 'ndi:ret', name: 'Retour', side: 'out', kind: 'ndi', detail: 'STRATA-01 (Retour)' },
  { id: 'ip:srt', name: 'Diffusion', side: 'out', kind: 'ip', tag: 'SRT', detail: 'srt://diff.example.net:9000' },
  { id: 'ip:yt', name: 'YouTube', side: 'out', kind: 'ip', tag: 'RTMP', detail: 'rtmp://a.rtmp.youtube.com/live2' },
  { id: 'in:air/r1', name: 'Rec 1', side: 'plug', plugin: 'air', busy: true },
  { id: 'in:air/r2', name: 'Rec 2', side: 'plug', plugin: 'air' },
  { id: 'in:livecut/c1', name: 'Cam 1', side: 'plug', plugin: 'livecut', busy: true },
  { id: 'in:livecut/c2', name: 'Cam 2', side: 'plug', plugin: 'livecut', busy: true },
  { id: 'in:livecut/c3', name: 'Cam 3', side: 'plug', plugin: 'livecut' },
  { id: 'in:livecut/c4', name: 'Cam 4', side: 'plug', plugin: 'livecut' },
  { id: 'in:graphics/i1', name: 'Entrée 1', side: 'plug', plugin: 'graphics' },
  { id: 'in:graphics/i2', name: 'Entrée 2', side: 'plug', plugin: 'graphics' },
  { id: 'in:call/1', name: 'Retour Call 1', side: 'plug', plugin: 'call' },
  { id: 'in:call/2', name: 'Retour Call 2', side: 'plug', plugin: 'call' },
];
const destOf = (id: string) => DESTS.find((d) => d.id === id)!;
/** « LiveCut · Cam 1 » pour une entrée d'un plugin. */
const destName = (d: Dest) => (d.plugin ? `${plugin(d.plugin).name} · ${d.name}` : d.name);
/** Les sorties des canaux des plugins (lecture, Réglages d'un plugin). */
const channelsOf = (p: string) => SOURCES.filter((s) => s.plugin === p);

type Routes = Record<string, string>;
const SAVED: Routes = {
  'sdi:o1': '2110/cam1',
  'sdi:o2': 'app/air/p1',
  'sdi:o3': '',
  'sdi:o4': 'pattern/bars',
  '2110:pgm': 'app/livecut/pgm',
  '2110:ret': '2110/cam2',
  '2110:aux': '',
  'ndi:hab': 'app/graphics/a',
  'ndi:ret': '',
  'ip:srt': 'app/livecut/pgm',
  'ip:yt': '',
  'in:air/r1': 'sdi/1',
  'in:air/r2': '',
  'in:livecut/c1': '2110/cam1',
  'in:livecut/c2': '2110/cam2',
  'in:livecut/c3': 'ndi/ptz',
  'in:livecut/c4': 'ip/srt',
  'in:graphics/i1': 'sdi/2',
  'in:graphics/i2': '',
  'in:call/1': 'app/livecut/pgm',
  'in:call/2': '',
};
/** Les destinations qui reçoivent une source. */
const usersOf = (r: Routes, key: string) => DESTS.filter((d) => r[d.id] === key);

// ---------- Les petits morceaux ----------
/** Le logo d'une source : le sien (ou ses initiales), celui du plugin pour un canal. */
function Ident({ s, size = 18 }: { s?: Src; size?: number }) {
  if (s?.plugin) {
    const Icon = appIcon(plugin(s.plugin).icon);
    return (
      <span className="core-room-logo mq-ident" style={{ width: size, height: size }}>
        <Icon size={size} />
      </span>
    );
  }
  return <SourceLogo s={s ? { label: s.label, logo: s.logo } : undefined} size={size} />;
}

const Dot = ({ on }: { on: boolean }) => <span className={`st-dot${on ? ' ok' : ''}`} data-tip={on ? 'En marche' : 'Absente'} />;

/** L'image d'une source (ou rien). */
function Pic({ s, small }: { s?: Src; small?: boolean }) {
  if (!s?.pic || !s.on) return small ? <span className="core-so-nopic" /> : <div className="core-input-pic mq-pic">—</div>;
  return <div className="core-input-pic mq-pic" style={{ background: s.pic }} />;
}

/** Un choix d'une liste. */
interface Opt {
  value: string;
  label: string;
  group?: string;
  ident?: ReactNode;
  /** Sa pastille : en marche (true), absente (false), aucune (undefined). */
  on?: boolean;
  /** Repère à droite : les destinations qui la reçoivent (source), ce qu'elle reçoit (destination). */
  right?: ReactNode;
  tip?: string;
  muted?: boolean;
}

/** La liste dessinée, avec sa recherche (au-delà de 8 choix) : la même pour les sources et les
 * destinations. `button` : le contenu du bouton. */
function Picker({ value, options, onPick, button, className, title, placeholder = 'Source', disabled }: {
  value: string;
  options: Opt[];
  onPick: (v: string) => void;
  button: ReactNode;
  className?: string;
  title?: string;
  placeholder?: string;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const [hover, setHover] = useState(0);
  const [place, setPlace] = useState<{ left: number; top?: number; bottom?: number; minWidth: number } | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const searchable = options.length > 8;
  const show = () => {
    const r = btn.current?.getBoundingClientRect();
    if (!r) return;
    const up = innerHeight - r.bottom < 400 && r.top > innerHeight - r.bottom;
    setPlace({ left: r.left, minWidth: Math.max(300, r.width), ...(up ? { bottom: innerHeight - r.top + 4 } : { top: r.bottom + 4 }) });
    setQ('');
    setHover(Math.max(0, options.findIndex((o) => o.value === value)));
    setOpen(true);
  };
  useLayoutEffect(() => {
    if (!open || !list.current || !place) return;
    const r = list.current.getBoundingClientRect();
    if (r.right > innerWidth - 8) list.current.style.left = `${Math.max(8, innerWidth - 8 - r.width)}px`;
    list.current.querySelector('.st-dd-opt.on')?.scrollIntoView({ block: 'nearest' });
  }, [open, place]);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => {
      const n = e.target as Node;
      if (!list.current?.contains(n) && !btn.current?.contains(n)) setOpen(false);
    };
    const resize = () => setOpen(false);
    document.addEventListener('pointerdown', away, true);
    addEventListener('resize', resize);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      removeEventListener('resize', resize);
    };
  }, [open]);
  const words = q.trim().toLowerCase();
  const shown = options.filter((o) => !words || `${o.label} ${o.group ?? ''}`.toLowerCase().includes(words));
  const pick = (o?: Opt) => {
    if (!o) return;
    setOpen(false);
    btn.current?.focus();
    if (o.value !== value) onPick(o.value);
  };
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      btn.current?.focus();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      setHover((h) => Math.min(shown.length - 1, h + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setHover((h) => Math.max(0, h - 1));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      pick(shown[hover]);
    }
  };
  let last: string | undefined;
  return (
    <>
      <button
        ref={btn}
        type="button"
        disabled={disabled}
        title={title}
        aria-label={title}
        className={`st-dd-btn mq-pk${open ? ' open' : ''}${className ? ` ${className}` : ''}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={(e) => {
          if (!open && (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ')) {
            e.preventDefault();
            show();
          } else if (open) onKey(e);
        }}
      >
        {button}
        <ChevronDown size={12} />
      </button>
      {open &&
        place &&
        createPortal(
          <div ref={list} className="st-dd-list core-so-list mq-pk-list" role="listbox" style={place} onKeyDown={onKey}>
            {searchable && (
              <label className="core-so-q">
                <Search size={14} />
                <input
                  autoFocus
                  placeholder={placeholder}
                  value={q}
                  onChange={(e) => {
                    setQ(e.target.value);
                    setHover(0);
                  }}
                />
              </label>
            )}
            <div className="core-so-opts">
              {shown.length ? (
                shown.map((o, i) => {
                  const head = o.group !== last && o.group ? o.group : null;
                  last = o.group;
                  const on = o.value === value;
                  return (
                    <Fragment key={o.value || '-'}>
                      {head && <div className="st-dd-group">{head}</div>}
                      <div
                        role="option"
                        aria-selected={on}
                        className={`st-dd-opt mq-pk-opt${on ? ' on' : ''}${i === hover ? ' hover' : ''}${o.muted ? ' mq-muted' : ''}`}
                        onPointerEnter={() => setHover(i)}
                        onClick={() => pick(o)}
                      >
                        {o.ident !== undefined && <span className="mq-pk-ident">{o.ident}</span>}
                        <span className="st-dd-text">{o.label}</span>
                        {o.on !== undefined && <Dot on={o.on} />}
                        <span className="mq-pk-right" data-tip={o.tip}>
                          {o.right}
                        </span>
                        <span className="st-dd-check">{on && <Check size={13} />}</span>
                      </div>
                    </Fragment>
                  );
                })
              ) : (
                <div className="core-so-none">—</div>
              )}
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}

/** Le menu de source d'une destination, le seul endroit où elle se choisit : la source montrée
 * dedans (logo, nom, pastille), changée ou retirée (« — ») par lui. */
function SourceSelect({ d, routes, value, onPick }: { d: Dest; routes: Routes; value: string; onPick: (v: string) => void }) {
  const s = srcOf(value);
  const opts: Opt[] = [
    { value: '', label: '—', muted: true },
    ...KIND_ORDER.flatMap((k) =>
      SOURCES.filter((x) => x.kind === k && !(d.plugin && x.plugin === d.plugin)).map((x): Opt => {
        const users = usersOf(routes, x.key).filter((u) => u.id !== d.id);
        return {
          value: x.key,
          label: x.label,
          group: KIND_LABEL[k],
          ident: <Ident s={x} />,
          on: x.on,
          muted: !x.on,
          right: users.length ? (
            <span className="mq-use">
              <Share2 size={11} />
              {users.length}
            </span>
          ) : undefined,
          tip: users.length ? users.map(destName).join(', ') : undefined,
        };
      }),
    ),
  ];
  return (
    <Picker
      value={value}
      options={opts}
      onPick={onPick}
      className={`mq-ss${s ? '' : ' free'}`}
      title={s ? undefined : 'Source'}
      button={
        s ? (
          <>
            <Ident s={s} />
            <span className="st-dd-label">{s.label}</span>
            <Dot on={s.on} />
          </>
        ) : (
          <span className="st-dd-label">—</span>
        )
      }
    />
  );
}

/** La source d'une destination, en lecture : son logo, son nom, sa pastille ; un clic mène à sa
 * ligne dans Gestion des flux. */
function SourceTag({ k, onGo, box }: { k: string; onGo: () => void; box?: boolean }) {
  const s = srcOf(k);
  return (
    <a
      href="#"
      className={box ? 'fx-lock fx-holder mq-tag' : 'core-so-plug mq-tag'}
      data-tip={t('Flow management')}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onGo();
      }}
    >
      {s ? (
        <>
          <Ident s={s} size={box ? 20 : 16} />
          <span className="mq-ell">{s.label}</span>
          <Dot on={s.on} />
        </>
      ) : (
        <span className="mq-free">—</span>
      )}
      <ArrowUpRight size={13} className="mq-go" />
    </a>
  );
}

// ---------- Gestion des flux ----------
type Side = 'in' | 'out' | 'plug';
type Sel = { side: Side; kind: string };
const IN_KINDS = ['all', '2110', 'sdi', 'ndi', 'ip', 'mire'];
const OUT_KINDS = ['all', '2110', 'sdi', 'ndi', 'ip'];
const PLUG_KINDS = ['all', ...PLUGINS.map((p) => p.id)];
const tabLabel = (side: Side, k: string) => (k === 'all' ? t('All') : side === 'plug' ? plugin(k).name : KIND_LABEL[k as Kind]);

interface Ops {
  routes: Routes;
  saved: Routes;
  /** Change la source de `d` : remplacer une source le demande d'abord. */
  route: (d: Dest, key: string) => void;
  go: (id: string) => void;
  flash: string | null;
}

const rowClass = (o: Ops, id: string) => [o.routes[id] !== o.saved[id] ? 'core-dirty' : '', o.flash === id ? 'mq-flash' : ''].filter(Boolean).join(' ') || undefined;

function OutputsTable({ o, kind }: { o: Ops; kind: string }) {
  const rows = DESTS.filter((d) => d.side === 'out' && (kind === 'all' || d.kind === kind));
  return (
    <section className="st-card">
      <div className="core-so-scroll">
        <table className="core-so-table">
          <thead>
            <tr>
              <th className="pic" />
              <th>{t('Output')}</th>
              <th className="st">{t('State')}</th>
              <th className="use">{t('Source')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((d) => {
              const k = o.routes[d.id];
              const sending = !!k && !!srcOf(k)?.on;
              return (
                <tr key={d.id} id={`row-${d.id}`} className={rowClass(o, d.id)}>
                  <td className="pic">
                    <Pic s={sending ? srcOf(k) : undefined} small />
                  </td>
                  <td>
                    <div className="core-so-name">
                      <b>
                        {d.name}
                        {kind === 'all' && <span className="core-so-tag">{KIND_LABEL[d.kind!]}</span>}
                        {d.tag && <span className="core-so-tag">{d.tag}</span>}
                      </b>
                      <small>{d.detail}</small>
                    </div>
                  </td>
                  <td className="st">
                    <span className={`core-so-state${sending ? '' : ' off'}`}>
                      <span className={`st-dot${sending ? ' ok' : ''}`} />
                      {sending ? t('Sends') : t('Stopped')}
                    </span>
                  </td>
                  <td className="use">
                    <SourceSelect d={d} routes={o.routes} value={k} onPick={(v) => o.route(d, v)} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

function PluginInputsTable({ o, kind }: { o: Ops; kind: string }) {
  const rows = DESTS.filter((d) => d.side === 'plug' && (kind === 'all' || d.plugin === kind));
  return (
    <section className="st-card">
      <div className="core-so-scroll">
        <table className="core-so-table">
          <thead>
            <tr>
              <th>{t('Input')}</th>
              <th className="st">{t('State')}</th>
              <th className="use">{t('Source')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((d) => {
              const p = plugin(d.plugin!);
              const Icon = appIcon(p.icon);
              return (
                <tr key={d.id} id={`row-${d.id}`} className={rowClass(o, d.id)}>
                  <td>
                    <div className="mq-pin">
                      <span className="core-room-logo">
                        <Icon size={20} />
                      </span>
                      <div className="core-so-name">
                        <b>{d.name}</b>
                        <small>{p.name}</small>
                      </div>
                    </div>
                  </td>
                  <td className="st">
                    {d.busy ? (
                      <span className="core-so-state">
                        <span className="st-dot ok" />
                        Utilisée
                      </span>
                    ) : (
                      <span className="mq-free">—</span>
                    )}
                  </td>
                  <td className="use">
                    <SourceSelect d={d} routes={o.routes} value={o.routes[d.id]} onPick={(v) => o.route(d, v)} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** Les destinations, pour « + » d'une entrée : chacune avec ce qu'elle reçoit (prise : à remplacer). */
function SendTo({ s, o }: { s: Src; o: Ops }) {
  const groups: [string, Dest[]][] = [
    ...(['sdi', '2110', 'ndi', 'ip'] as const).map((k): [string, Dest[]] => [KIND_LABEL[k], DESTS.filter((d) => d.side === 'out' && d.kind === k)]),
    ['Plugins', DESTS.filter((d) => d.side === 'plug')],
  ];
  const opts: Opt[] = groups.flatMap(([g, list]) =>
    list
      .filter((d) => o.routes[d.id] !== s.key)
      .map((d): Opt => {
        const cur = srcOf(o.routes[d.id]);
        return {
          value: d.id,
          label: destName(d),
          group: g,
          right: cur ? (
            <span className="mq-cur">
              <Ident s={cur} size={14} />
              {cur.label}
            </span>
          ) : undefined,
        };
      }),
  );
  return <Picker value="" options={opts} onPick={(id) => o.route(destOf(id), s.key)} className="core-gf-add mq-add" title="Envoyer vers" placeholder="Destination" button={<Plus size={13} />} />;
}

function InputsTable({ o, kind }: { o: Ops; kind: string }) {
  const rows = SOURCES.filter((s) => s.kind !== 'plugin' && (kind === 'all' || s.kind === kind));
  return (
    <section className="st-card">
      <div className="core-so-scroll">
        <table className="core-so-table core-gf-in">
          <thead>
            <tr>
              <th className="pic" />
              <th>{t('Input')}</th>
              <th className="st">{t('State')}</th>
              <th className="use">{t('Use')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((s) => {
              const users = usersOf(o.routes, s.key);
              return (
                <tr key={s.key}>
                  <td className="pic">
                    <Pic s={s} small />
                  </td>
                  <td>
                    <div className="mq-pin">
                      <Ident s={s} size={20} />
                      <div className="core-so-name">
                        <b>
                          {s.label}
                          {kind === 'all' && <span className="core-so-tag">{KIND_LABEL[s.kind]}</span>}
                        </b>
                        {s.detail && <small>{s.detail}</small>}
                      </div>
                    </div>
                  </td>
                  <td className="st">
                    <span className={`core-so-state${s.on ? '' : ' off'}`}>
                      <span className={`st-dot${s.on ? ' ok' : ''}`} />
                      {s.on ? (s.format ?? t('Received')) : t('No signal')}
                    </span>
                  </td>
                  <td className="use">
                    <div className="core-gf-use">
                      {users.map((d) => (
                        <span key={d.id} className={`core-gf-chip${o.routes[d.id] !== o.saved[d.id] ? ' mq-chip-dirty' : ''}`}>
                          <a
                            href="#"
                            onClick={(e) => {
                              e.preventDefault();
                              o.go(d.id);
                            }}
                          >
                            {d.plugin ? (
                              <span className="core-room-logo">
                                {(() => {
                                  const I = appIcon(plugin(d.plugin).icon);
                                  return <I size={14} />;
                                })()}
                              </span>
                            ) : (
                              <MonitorUp size={12} />
                            )}
                            {destName(d)}
                            {d.kind && <small>{KIND_LABEL[d.kind]}</small>}
                          </a>
                        </span>
                      ))}
                      {!users.length && <span className="core-gf-none">—</span>}
                      <SendTo s={s} o={o} />
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

function ManagePage({ o, sel, setSel }: { o: Ops; sel: Sel; setSel: (s: Sel) => void }) {
  const kinds = sel.side === 'in' ? IN_KINDS : sel.side === 'out' ? OUT_KINDS : PLUG_KINDS;
  const changed = (side: 'out' | 'plug') => DESTS.filter((d) => d.side === side && o.routes[d.id] !== o.saved[d.id]).length;
  const count = (k: string) =>
    sel.side === 'in'
      ? SOURCES.filter((s) => s.kind !== 'plugin' && (k === 'all' || s.kind === k)).length
      : DESTS.filter((d) => d.side === sel.side && (k === 'all' || (sel.side === 'out' ? d.kind === k : d.plugin === k))).length;
  return (
    <>
      <PageHero
        icon={<ArrowLeftRight size={26} />}
        title={t('Flow management')}
        tabs={[
          { id: 'in', label: t('Inputs'), count: SOURCES.filter((s) => s.kind !== 'plugin').length },
          { id: 'out', label: t('Outputs'), count: DESTS.filter((d) => d.side === 'out').length, pending: changed('out') || undefined },
          { id: 'plug', label: t('Plugins'), count: DESTS.filter((d) => d.side === 'plug').length, pending: changed('plug') || undefined },
        ]}
        value={sel.side}
        onTab={(v) => setSel({ side: v as Side, kind: 'all' })}
      />
      {sel.side === 'in' && <InputsTable o={o} kind={sel.kind} />}
      {sel.side === 'out' && <OutputsTable o={o} kind={sel.kind} />}
      {sel.side === 'plug' && <PluginInputsTable o={o} kind={sel.kind} />}
      <nav className="core-bottom-tabs" aria-label={t('Type')}>
        {kinds.map((k) => (
          <button key={k} type="button" className={sel.kind === k ? 'on' : undefined} aria-pressed={sel.kind === k} onClick={() => setSel({ ...sel, kind: k })}>
            {tabLabel(sel.side, k)}
            <small>{count(k)}</small>
          </button>
        ))}
      </nav>
    </>
  );
}

// ---------- La fenêtre d'un flux (Flux › SDI › Out) ----------
function SdiPage({ o, open, setOpen }: { o: Ops; open: string | null; setOpen: (id: string | null) => void }) {
  const outs = DESTS.filter((d) => d.kind === 'sdi');
  const [on, setOn] = useState<Record<string, boolean>>({ 'sdi:o1': true, 'sdi:o2': true, 'sdi:o3': false, 'sdi:o4': true });
  const cur = open ? destOf(open) : null;
  const state = (d: Dest) => {
    const s = srcOf(o.routes[d.id]);
    return on[d.id] && s?.on ? { tone: 'ok' as const, text: t('Sends') } : { text: t('Stopped') };
  };
  return (
    <>
      <PageHero icon={<MonitorPlay size={26} />} title="SDI" tabs={[{ id: 'in', label: 'In' }, { id: 'out', label: 'Out' }]} value="out" onTab={() => {}} />
      <Bands>
        {outs.map((d) => {
          const st = state(d);
          return (
            <Band
              key={d.id}
              pic={<Pic s={st.tone ? srcOf(o.routes[d.id]) : undefined} />}
              name={d.name}
              from={d.detail}
              tone={st.tone}
              state={st.text}
              use={<SourceTag k={o.routes[d.id]} onGo={() => o.go(d.id)} />}
              lanes={<Lane title="Vidéo" what="1080i50 · 10 bits" />}
              on={!!on[d.id]}
              sw={<Switch checked={!!on[d.id]} onChange={(v) => setOn({ ...on, [d.id]: v })} />}
              onOpen={() => setOpen(d.id)}
            />
          );
        })}
      </Bands>
      {cur && (
        <BandModal
          name={cur.name}
          tone={state(cur).tone}
          state={state(cur).text}
          sw={<Switch checked={!!on[cur.id]} onChange={(v) => setOn({ ...on, [cur.id]: v })} />}
          media={<Pic s={state(cur).tone ? srcOf(o.routes[cur.id]) : undefined} />}
          onClose={() => setOpen(null)}
        >
          <div className="fx-feed">
            <span className="k">{t('Fed by')}</span>
            <SourceTag box k={o.routes[cur.id]} onGo={() => o.go(cur.id)} />
          </div>
          <FlowLine label="Format">1080i50 · 10 bits</FlowLine>
          <FlowLine label="Carte">{cur.detail}</FlowLine>
          <FlowLine label="Référence">
            <BandState tone="ok">Black burst</BandState>
          </FlowLine>
        </BandModal>
      )}
    </>
  );
}

// ---------- Les réglages d'un plugin (Réglages › le plugin › Flux) ----------
function PluginPage({ o, id }: { o: Ops; id: string }) {
  const p = plugin(id);
  const Icon = appIcon(p.icon);
  const ins = DESTS.filter((d) => d.plugin === id);
  const chans = channelsOf(id);
  return (
    <>
      <PageHero
        app
        icon={<Icon size={40} />}
        title={p.name}
        side={<Switch checked onChange={() => {}} />}
        tabs={[
          { id: 'gen', label: 'Général' },
          { id: 'flux', label: 'Flux' },
          { id: 'acc', label: 'Accès' },
        ]}
        value="flux"
        onTab={() => {}}
      />
      {ins.length > 0 && (
        <>
          <h3 className="ctl-h">{t('Inputs')}</h3>
          <section className="st-card">
            <table className="core-ao-table">
              <thead>
                <tr>
                  <th>{t('Input')}</th>
                  <th>{t('Source')}</th>
                </tr>
              </thead>
              <tbody>
                {ins.map((d) => (
                  <tr key={d.id} className={o.routes[d.id] !== o.saved[d.id] ? 'core-dirty' : undefined}>
                    <td className="core-ao-ch">{d.name}</td>
                    <td>
                      <SourceTag k={o.routes[d.id]} onGo={() => o.go(d.id)} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        </>
      )}
      {chans.length > 0 && (
        <>
          <h3 className="ctl-h">{t('Outputs')}</h3>
          <section className="st-card">
            <table className="core-ao-table">
              <thead>
                <tr>
                  <th>{t('Channel')}</th>
                  <th>{t('Output')}</th>
                </tr>
              </thead>
              <tbody>
                {chans.map((c) => {
                  const outs = usersOf(o.routes, c.key).filter((d) => d.side === 'out');
                  return (
                    <tr key={c.key}>
                      <td className="core-ao-ch">{c.label.split(' · ')[1]}</td>
                      <td>
                        <span className="mq-outs">
                          {outs.map((d) => (
                            <a
                              key={d.id}
                              href="#"
                              className="core-so-plug mq-tag"
                              data-tip={t('Flow management')}
                              onClick={(e) => {
                                e.preventDefault();
                                o.go(d.id);
                              }}
                            >
                              <MonitorUp size={13} />
                              {d.name}
                              <span className="core-ao-kind">{KIND_LABEL[d.kind!]}</span>
                              <ArrowUpRight size={13} className="mq-go" />
                            </a>
                          ))}
                          {!outs.length && <span className="mq-free">—</span>}
                        </span>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </section>
        </>
      )}
    </>
  );
}

// ---------- Le récapitulatif ----------
interface Line {
  id: string;
  path: string[];
  field: string;
  from: string;
  to: string;
}

function Recap({ lines, busy, onDrop, onSave, onClose }: { lines: Line[]; busy: boolean; onDrop: (id: string) => void; onSave: () => void; onClose: () => void }) {
  const n = lines.length;
  return (
    <Modal
      wide
      title={
        <>
          {t('Changes')} <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && onSave()}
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
              <button type="button" className="st-icon-btn ghost core-recap-x" data-tip="Retirer" aria-label="Retirer" onClick={() => onDrop(l.id)}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

// ---------- Le menu ----------
type View = { page: 'manage' } | { page: 'sdi' } | { page: 'plugin'; id: string };

function Nav({ view, setView, pending }: { view: View; setView: (v: View) => void; pending: number }) {
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} pending={pending || undefined} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} on={k === 'sdi' && view.page === 'sdi'} onClick={() => k === 'sdi' && setView({ page: 'sdi' })} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} on={view.page === 'manage'} pending={pending || undefined} onClick={() => setView({ page: 'manage' })} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {PLUGINS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} on={view.page === 'plugin' && view.id === a.id} onClick={() => setView({ page: 'plugin', id: a.id })} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

// ---------- L'appli ----------
const VIEWS = [
  { value: 'manage', label: t('Flow management') },
  { value: 'sdi', label: "Fenêtre d'un flux" },
  { value: 'plugin', label: "Réglages d'un plugin" },
];

function App() {
  const [view, setView] = useState<View>(() => (location.hash === '#fenetre' ? { page: 'sdi' } : location.hash === '#plugin' ? { page: 'plugin', id: 'livecut' } : { page: 'manage' }));
  const [sel, setSel] = useState<Sel>({ side: 'out', kind: 'all' });
  const [saved, setSaved] = useState<Routes>(SAVED);
  const [routes, setRoutes] = useState<Routes>(SAVED);
  const [open, setOpen] = useState<string | null>(view.page === 'sdi' ? 'sdi:o1' : null);
  const [flash, setFlash] = useState<string | null>(null);
  const [recap, setRecap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [dark, setDark] = useState(true);

  const lines: Line[] = DESTS.filter((d) => routes[d.id] !== saved[d.id]).map((d) => ({
    id: d.id,
    path: [t('Flow management'), d.side === 'out' ? t('Outputs') : t('Plugins')],
    field: destName(d),
    from: srcName(saved[d.id]),
    to: srcName(routes[d.id]),
  }));
  const n = lines.length;

  useEffect(() => {
    history.replaceState(null, '', view.page === 'sdi' ? '#fenetre' : view.page === 'plugin' ? '#plugin' : '#gestion');
  }, [view]);
  useEffect(() => {
    if (!n && !busy) setRecap(false);
  }, [n, busy]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's') {
        e.preventDefault();
        if (n) setRecap(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [n]);
  // Venu d'un lien : la ligne visée, au milieu, un instant éclairée.
  useEffect(() => {
    if (!flash) return;
    document.getElementById(`row-${flash}`)?.scrollIntoView({ block: 'center' });
    const id = setTimeout(() => setFlash(null), 1600);
    return () => clearTimeout(id);
  }, [flash]);

  /** Remplacer la source d'une destination déjà alimentée : demandé d'abord. */
  const route = async (d: Dest, key: string) => {
    const was = routes[d.id];
    if (was && key && was !== key) {
      const ok = await confirmDialog({
        title: `${destName(d)} reçoit déjà ${srcName(was)}`,
        message: `Remplacer par ${srcName(key)} ?`,
        confirm: 'Remplacer',
        cancel: t('Cancel'),
      });
      if (!ok) return;
    }
    setRoutes((r) => ({ ...r, [d.id]: key }));
  };
  const go = (id: string) => {
    const d = destOf(id);
    setOpen(null);
    setView({ page: 'manage' });
    setSel(d.side === 'out' ? { side: 'out', kind: d.kind! } : { side: 'plug', kind: d.plugin! });
    setFlash(id);
  };
  const discard = () => void confirmDialog({ title: `Annuler ${n} changement${n > 1 ? 's' : ''} ?`, confirm: 'Tout annuler', cancel: 'Garder', danger: true }).then((y) => y && setRoutes(saved));
  const save = () => {
    setBusy(true);
    setTimeout(() => {
      setSaved(routes);
      setBusy(false);
    }, 800);
  };
  const o: Ops = { routes, saved, route: (d, k) => void route(d, k), go, flash };
  const pickView = (v: string) => {
    if (v === 'sdi') setOpen('sdi:o1');
    setView(v === 'sdi' ? { page: 'sdi' } : v === 'plugin' ? { page: 'plugin', id: 'livecut' } : { page: 'manage' });
  };

  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette">
              <FlaskConical size={13} />
              <Dropdown value={view.page} options={VIEWS} onChange={pickView} />
            </span>
            {n > 0 && (
              <span className="core-save">
                <button type="button" className="st-btn" onClick={discard}>
                  <RotateCcw size={14} /> <span className="mq-wide">{t('Cancel')}</span>
                </button>
                <button type="button" className="st-btn core-save-go" onClick={() => setRecap(true)}>
                  <Save size={14} /> <span className="mq-wide">{t('Save')}</span> ({n})
                </button>
              </span>
            )}
            <span className="mq-wide">
              <ServerClock name="strata-01" tz="Europe/Paris" />
            </span>
            <button
              type="button"
              className="st-help"
              title={t('Theme')}
              onClick={() => {
                setTheme(dark ? 'light' : 'dark');
                setDark(!dark);
              }}
            >
              {dark ? <Moon size={17} /> : <Sun size={17} />}
            </button>
            <button type="button" className="st-help mq-wide" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav view={view} setView={(v) => (v.page === 'sdi' ? pickView('sdi') : setView(v))} pending={n} />}>
          {view.page === 'manage' && <ManagePage o={o} sel={sel} setSel={setSel} />}
          {view.page === 'sdi' && <SdiPage o={o} open={open} setOpen={setOpen} />}
          {view.page === 'plugin' && <PluginPage key={view.id} o={o} id={view.id} />}
        </SidePage>
      </div>
      {recap && n > 0 && <Recap lines={lines} busy={busy} onDrop={(id) => setRoutes((r) => ({ ...r, [id]: saved[id] }))} onSave={save} onClose={() => setRecap(false)} />}
      <DialogHost />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
