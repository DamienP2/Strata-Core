// Maquette : la page de choix des composants du Core. Une section par famille, 3 ou 4 variantes chacune,
// montrées en situation et dans leurs états ; une variante se choisit d'un clic, le récapitulatif en haut
// se copie. Jetons de l'audit UI (§7) dans composants.css ; cadre du Core (barre du haut, menu) fait
// avec les vrais composants de @strata/ui. Construite par docs/maquettes/build-composants.mjs en un seul
// fichier : docs/maquettes/composants.html.
import { StrictMode, createContext, useContext, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import {
  ArrowLeftRight, AudioLines, Cable, Check, ChevronDown, ChevronRight, CircleAlert, CircleCheck, CircleHelp, Clock, Copy, Globe, LayoutDashboard, Link2, Menu,
  Minus, Moon, MoreHorizontal, Pencil, Plus, Radio, Rainbow, Save, Settings, Sun, Trash2, TriangleAlert, VideoOff, Waves, X,
} from 'lucide-react';
import '@strata/ui/styles.css';
import '../src/core.css';
import './composants.css';
import { NavItem, NavSection, ServerClock, TopBar, addTranslations, installEscape, setLang, setTheme } from '@strata/ui';
import { fr } from '../src/fr';

addTranslations('fr', fr);
setLang('fr');
installEscape();

type L = 'a' | 'b' | 'c' | 'd';
const LETTERS: L[] = ['a', 'b', 'c', 'd'];

const FAMS = [
  { id: 'entete', title: 'En-tête de page', short: 'En-tête' },
  { id: 'boutons', title: 'Boutons', short: 'Boutons' },
  { id: 'champs', title: 'Champs de texte', short: 'Champs' },
  { id: 'listes', title: 'Listes déroulantes', short: 'Listes' },
  { id: 'cases', title: 'Cases à cocher', short: 'Cases' },
  { id: 'radios', title: 'Boutons radio', short: 'Radios' },
  { id: 'inter', title: 'Interrupteurs', short: 'Interrupteurs' },
  { id: 'seg', title: 'Sélecteur segmenté', short: 'Segmenté' },
  { id: 'etats', title: 'États', short: 'États' },
  { id: 'tags', title: 'Étiquettes', short: 'Étiquettes' },
  { id: 'curseurs', title: 'Curseurs', short: 'Curseurs' },
  { id: 'jauges', title: 'Jauges et chiffres clés', short: 'Jauges' },
  { id: 'cartes', title: 'Cartes et sections', short: 'Cartes' },
  { id: 'lignes', title: 'Lignes de tableau', short: 'Lignes' },
  { id: 'fenetres', title: 'Fenêtres', short: 'Fenêtres' },
  { id: 'toasts', title: 'Toasts et bannières', short: 'Toasts' },
  { id: 'menus', title: 'Infobulles et menus', short: 'Menus' },
] as const;

// ---------- Les choix, gardés dans le navigateur ----------
const KEY = 'strata.maquette.composants';
type Picks = Record<string, L>;
function load(): Picks {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    if (!v || typeof v !== 'object') return {};
    return Object.fromEntries(Object.entries(v).filter(([, x]) => LETTERS.includes(x as L))) as Picks;
  } catch {
    return {};
  }
}
function save(p: Picks) {
  try {
    localStorage.setItem(KEY, JSON.stringify(p));
  } catch {
    /* navigation privée */
  }
}
const Pick = createContext<{ picks: Picks; pick: (fam: string, v: L) => void }>({ picks: {}, pick: () => {} });

// ---------- La page ----------
function Opt({ fam, v, name, children }: { fam: string; v: L; name: string; children: ReactNode }) {
  const { picks, pick } = useContext(Pick);
  const on = picks[fam] === v;
  return (
    <div
      className={`mq-opt${on ? ' on' : ''}`}
      role="radio"
      aria-checked={on}
      tabIndex={0}
      onClick={() => pick(fam, v)}
      onKeyDown={(e) => {
        if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
          e.preventDefault();
          pick(fam, v);
        }
      }}
    >
      <div className="mq-opt-h">
        <span className="mq-letter">{v.toUpperCase()}</span>
        <span className="mq-opt-name">{name}</span>
        <span className="mq-check">
          <Check size={13} strokeWidth={3} />
        </span>
      </div>
      <div className="mq-opt-b">{children}</div>
    </div>
  );
}

function Fam({ n, id, min, names, render }: { n: number; id: string; min?: number; names: string[]; render: (v: L) => ReactNode }) {
  const f = FAMS.find((x) => x.id === id)!;
  return (
    <section className="mq-fam" id={`f-${id}`}>
      <h2>
        <small>{String(n).padStart(2, '0')}</small>
        {f.title}
      </h2>
      <div className="mq-opts" role="radiogroup" aria-label={f.title} style={{ '--min': `${min ?? 560}px` } as CSSProperties}>
        {names.map((name, i) => (
          <Opt key={name} fam={id} v={LETTERS[i]} name={name}>
            {render(LETTERS[i])}
          </Opt>
        ))}
      </div>
    </section>
  );
}

/** Un exemple et sa légende (l'état montré). */
function S({ c, grow, children }: { c: string; grow?: boolean; children: ReactNode }) {
  return (
    <div className={grow ? 'mq-spec grow' : 'mq-spec'}>
      {children}
      <span className="mq-cap">{c}</span>
    </div>
  );
}

// ---------- Petits composants ----------
type BtnKind = 'primary' | 'sec' | 'ghost' | 'danger' | 'save' | 'icon' | 'confirm';
function Btn({ k = 'sec', st = '', sm, icon, children, label, onClick }: { k?: BtnKind; st?: string; sm?: boolean; icon?: ReactNode; children?: ReactNode; label?: string; onClick?: () => void }) {
  return (
    <button type="button" className={`k-btn ${k}${sm ? ' sm' : ''}${st && st !== 'dis' ? ` ${st}` : ''}`} disabled={st === 'dis'} aria-label={label} onClick={onClick}>
      {icon}
      {children}
    </button>
  );
}
function IconBtn({ icon, tip, st = '', sm, ghost, keycap, showTip }: { icon: ReactNode; tip: string; st?: string; sm?: boolean; ghost?: boolean; keycap?: string; showTip?: boolean }) {
  const [hover, setHover] = useState(false);
  return (
    <span style={{ position: 'relative', display: 'inline-flex' }} onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}>
      <button type="button" className={`k-btn icon${ghost ? ' ghost' : ''}${sm ? ' sm' : ''}${st && st !== 'dis' ? ` ${st}` : ''}`} disabled={st === 'dis'} aria-label={tip}>
        {icon}
      </button>
      {(showTip || (hover && st !== 'dis')) && (
        <span className="k-tip" role="tooltip">
          {tip}
          {keycap && <span className="k-key">{keycap}</span>}
        </span>
      )}
    </span>
  );
}

function Tabs({ pos, items, value, onChange }: { pos: 'top' | 'bottom'; items: { id: string; label: string; n?: number }[]; value: string; onChange: (id: string) => void }) {
  return (
    <div className={`k-tabs ${pos}`} role="tablist">
      {items.map((x) => (
        <button key={x.id} type="button" role="tab" aria-selected={x.id === value} className={x.id === value ? 'on' : ''} onClick={() => onChange(x.id)}>
          {x.label}
          {x.n !== undefined && <small>{x.n}</small>}
        </button>
      ))}
    </div>
  );
}

function Fld({ label, value, mono, unit, st = '', err, dis }: { label: string; value: string; mono?: boolean; unit?: string; st?: string; err?: string; dis?: boolean }) {
  return (
    <label className="k-field">
      <span className="k-label">{label}</span>
      <span className={`k-input${st ? ` ${st}` : ''}${err ? ' err' : ''}${dis ? ' dis' : ''}`}>
        <input defaultValue={value} className={mono ? 'mono' : undefined} disabled={dis} aria-invalid={!!err} />
        {unit && <span className="unit">{unit}</span>}
        {err && <CircleAlert size={14} className="bad" />}
      </span>
      {err && <span className="k-msg">{err}</span>}
    </label>
  );
}

function Sw({ on, onChange, st = '', dis, label }: { on: boolean; onChange?: (v: boolean) => void; st?: string; dis?: boolean; label: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      className={`k-sw${on ? ' on' : ''}${st ? ` ${st}` : ''}`}
      disabled={dis}
      onClick={(e) => {
        e.stopPropagation();
        onChange?.(!on);
      }}
    />
  );
}
function LiveSw({ on: first, label, st }: { on: boolean; label: string; st?: string }) {
  const [on, set] = useState(first);
  return <Sw on={on} onChange={set} label={label} st={st} />;
}

type Tone = 'ok' | 'warn' | 'err' | 'pending' | 'off';
const Status = ({ tone, children }: { tone: Tone; children: ReactNode }) => <span className={`k-st ${tone}`}>{children}</span>;

function Thumb({ hue, audio, off }: { hue?: number; audio?: boolean; off?: boolean }) {
  if (off) {
    return (
      <span className="k-thumb off">
        <VideoOff size={14} />
      </span>
    );
  }
  if (audio) {
    return (
      <span className="k-thumb">
        <AudioLines size={16} />
      </span>
    );
  }
  return <span className="k-thumb" style={{ background: `linear-gradient(135deg, hsl(${hue} 45% 16%), hsl(${(hue ?? 0) + 50} 45% 34%) 60%, hsl(${(hue ?? 0) + 90} 55% 52%))` }} />;
}

/** Fermer un menu au clic ailleurs. */
function useOutside(open: boolean, close: () => void) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const h = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) close();
    };
    document.addEventListener('mousedown', h);
    return () => document.removeEventListener('mousedown', h);
  }, [open, close]);
  return ref;
}

// ---------- 1. En-tête de page ----------
const FLOW_NAV = [
  { icon: Waves, label: '2110', on: true },
  { icon: Cable, label: 'SDI' },
  { icon: Radio, label: 'NDI' },
  { icon: Globe, label: 'IP' },
  { icon: Rainbow, label: 'Mires' },
  { icon: ArrowLeftRight, label: 'Gestion des flux' },
];
const RX = [
  { name: 'CAM 1', addr: '239.10.1.1:20000', fmt: '1080i50', tone: 'ok' as Tone, st: 'En marche', on: true },
  { name: 'CAM 2', addr: '239.10.1.2:20000', fmt: '1080i50', tone: 'ok' as Tone, st: 'En marche', on: true },
  { name: 'MICROS', addr: '239.10.6.1:5004', fmt: '16 canaux', tone: 'warn' as Tone, st: 'Paquets perdus', on: true },
  { name: 'CAM 4', addr: '239.10.1.4:20000', fmt: '1080i50', tone: 'off' as Tone, st: 'Arrêté', on: false },
];

function Frame({ h, phone }: { h: L; phone?: boolean }) {
  const [tab, setTab] = useState('receivers');
  const [flt, setFlt] = useState('tous');
  const tabs = (
    <Tabs
      pos="top"
      value={tab}
      onChange={setTab}
      items={[
        { id: 'receivers', label: 'Receivers', n: 12 },
        { id: 'senders', label: 'Senders', n: 4 },
        { id: 'reglages', label: 'Réglages' },
      ]}
    />
  );
  const figs = (
    <div className="figs">
      <span className="fig">
        <b>11/12</b>actifs
      </span>
      <span className="fig">
        <b>9,6 Gb/s</b>reçus
      </span>
      <span className="fig">
        <b>0</b>perte
      </span>
    </div>
  );
  const acts = (sm?: boolean) => (
    <div className="acts">
      <span className="hide-narrow">
        <IconBtn icon={<MoreHorizontal size={16} />} tip="Plus d'actions" ghost sm={sm} />
      </span>
      <button type="button" className={`k-btn primary wide-only${sm ? ' sm' : ''}`}>
        <Plus size={14} />
        Nouveau flux
      </button>
      <IconBtnNarrow sm={sm} />
    </div>
  );
  const crumb = (
    <span className="crumb">
      Flux
      <ChevronRight size={14} />
    </span>
  );
  let head: ReactNode;
  if (h === 'a') {
    head = (
      <div className="hA-bar">
        {tabs}
        {figs}
        {acts(true)}
      </div>
    );
  } else if (h === 'b') {
    head = (
      <div className="hB">
        <div className="hB-row">
          <div className="hB-t">
            {crumb}
            <h1>2110</h1>
          </div>
          {figs}
          {acts()}
        </div>
        {tabs}
      </div>
    );
  } else if (h === 'c') {
    head = (
      <div className="hC">
        <div className="hC-t">
          {crumb}
          <h1>2110</h1>
        </div>
        {tabs}
        {figs}
        {acts()}
      </div>
    );
  } else {
    head = (
      <div className="hD">
        <div className="hD-row">
          <div className="hD-t">
            <span className="crumb">Flux</span>
            <div>
              <Waves size={18} />
              <h1>2110</h1>
            </div>
          </div>
          {acts()}
        </div>
        <div className="hD-tiles">
          <div className="hD-tile">
            <span>Actifs</span>
            <b>11/12</b>
          </div>
          <div className="hD-tile">
            <span>Reçus</span>
            <b>9,6 Gb/s</b>
          </div>
          <div className="hD-tile">
            <span>Pertes</span>
            <b>0</b>
          </div>
        </div>
        {tabs}
      </div>
    );
  }
  return (
    <div className={`fr fr-${h}${phone ? ' phone' : ''}`}>
      <TopBar
        module="Core"
        start={
          <button type="button" className="st-help fr-burger" aria-label="Menu">
            <Menu size={17} />
          </button>
        }
        end={
          <>
            <ServerClock name="Core" />
            <button type="button" className="st-help" aria-label="Aide">
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" aria-label="Réglages du serveur">
              <Settings size={17} />
            </button>
          </>
        }
      >
        {h === 'a' && (
          <div className="hA-title">
            {crumb}
            <b>2110</b>
          </div>
        )}
      </TopBar>
      <div className="fr-body">
        <aside className="st-side-nav">
          <div>
            <NavItem icon={LayoutDashboard} label="Vue d'ensemble" onClick={() => {}} />
          </div>
          <div>
            <NavSection title="Flux" />
            {FLOW_NAV.map((x) => (
              <NavItem key={x.label} icon={x.icon} label={x.label} on={x.on} onClick={() => {}} />
            ))}
          </div>
        </aside>
        <div className="fr-main">
          {head}
          <div className="fr-content">
            <div className="fr-table">
              <table className="k-tbl">
                <thead>
                  <tr>
                    <th>Nom</th>
                    <th className="addr">Adresse</th>
                    <th className="fmt">Format</th>
                    <th>État</th>
                    <th className="act" />
                  </tr>
                </thead>
                <tbody>
                  {RX.map((r) => (
                    <tr key={r.name} className={r.on ? '' : 'dim'}>
                      <td className="name">{r.name}</td>
                      <td className="addr mono t2">{r.addr}</td>
                      <td className="fmt">
                        <span className="k-tag">{r.fmt}</span>
                      </td>
                      <td>
                        <Status tone={r.tone}>{r.st}</Status>
                      </td>
                      <td className="act">
                        <div>
                          <LiveSw on={r.on} label={r.name} />
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
          <Tabs
            pos="bottom"
            value={flt}
            onChange={setFlt}
            items={[
              { id: 'tous', label: 'Tous', n: 12 },
              { id: 'actifs', label: 'Actifs', n: 11 },
              { id: 'coupes', label: 'Coupés', n: 1 },
            ]}
          />
        </div>
      </div>
    </div>
  );
}
function IconBtnNarrow({ sm }: { sm?: boolean }) {
  return (
    <button type="button" className={`k-btn primary icon only-narrow${sm ? ' sm' : ''}`} aria-label="Nouveau flux">
      <Plus size={16} />
    </button>
  );
}

function Header({ v }: { v: L }) {
  return (
    <div data-head={v}>
      <Frame h={v} />
      <div className="mq-phone-wrap">
        <Frame h={v} phone />
      </div>
    </div>
  );
}

// ---------- 2. Boutons ----------
const STATES = ['', 'is-hover', 'is-focus', 'dis'];
const STATE_CAP = ['Normal', 'Survol', 'Focus', 'Désactivé'];
function Buttons({ v }: { v: L }) {
  const rows: { k: BtnKind; label: string; icon?: ReactNode }[] = [
    { k: 'primary', label: 'Nouveau flux', icon: <Plus size={14} /> },
    { k: 'sec', label: 'Annuler' },
    { k: 'ghost', label: 'Réinitialiser' },
    { k: 'danger', label: 'Supprimer', icon: <Trash2 size={14} /> },
    { k: 'save', label: 'Enregistrer', icon: <Save size={14} /> },
  ];
  return (
    <div data-btn={v}>
      <div className="mq-scroll">
        <div className="mq-sgrid">
          {STATE_CAP.map((c) => (
            <span key={c} className="mq-cap">
              {c}
            </span>
          ))}
          {rows.map((r) =>
            STATES.map((s) => (
              <Btn key={r.k + s} k={r.k} st={s} icon={r.icon}>
                {r.label}
              </Btn>
            )),
          )}
          {STATES.map((s) => (
            <span key={`i${s}`} style={{ paddingTop: 36 }}>
              <IconBtn icon={<Pencil size={14} />} tip="Modifier" st={s} showTip={s === 'is-hover'} />
            </span>
          ))}
        </div>
      </div>
      <div className="mq-sub">
        <span className="mq-cap" style={{ width: 44 }}>
          28 px
        </span>
        <Btn k="primary" sm icon={<Plus size={13} />}>
          Nouveau flux
        </Btn>
        <Btn k="sec" sm>
          Annuler
        </Btn>
        <Btn k="danger" sm>
          Supprimer
        </Btn>
        <Btn k="save" sm icon={<Save size={13} />}>
          Enregistrer
        </Btn>
        <IconBtn icon={<Pencil size={13} />} tip="Modifier" sm />
      </div>
    </div>
  );
}

// ---------- 3. Champs ----------
function Fields({ v }: { v: L }) {
  return (
    <div data-fld={v} className="mq-fgrid">
      <S c="Normal">
        <Fld label="Nom" value="CAM 1" />
      </S>
      <S c="Survol">
        <Fld label="Nom" value="CAM 1" st="is-hover" />
      </S>
      <S c="Focus">
        <Fld label="Adresse" value="239.10.1.1" mono st="is-focus" />
      </S>
      <S c="Désactivé">
        <Fld label="Port" value="20000" dis />
      </S>
      <S c="Erreur">
        <Fld label="Adresse" value="239.10.1" mono err="Adresse incomplète" />
      </S>
      <S c="Unité">
        <Fld label="Latence" value="200" unit="ms" />
      </S>
    </div>
  );
}

// ---------- 4. Listes déroulantes ----------
const FORMATS = [
  { v: '1080i50', side: '25 i/s' },
  { v: '1080p50', side: '50 i/s' },
  { v: '2160p50', side: '50 i/s' },
];
function MenuItems({ value, onPick, hover }: { value: string; onPick?: (v: string) => void; hover?: string }) {
  return (
    <>
      {FORMATS.map((f) => (
        <button
          key={f.v}
          type="button"
          className={`k-mi${f.v === value ? ' sel' : ''}${f.v === hover ? ' is-hover' : ''}`}
          onClick={(e) => {
            e.stopPropagation();
            onPick?.(f.v);
          }}
        >
          <span className="tick">{f.v === value && <Check size={14} />}</span>
          {f.v}
          <span className="side">{f.side}</span>
        </button>
      ))}
    </>
  );
}
function DD({ value, st = '', dis, open, onClick }: { value: string; st?: string; dis?: boolean; open?: boolean; onClick?: () => void }) {
  return (
    <button type="button" className={`k-dd${st ? ` ${st}` : ''}${open ? ' open' : ''}`} disabled={dis} aria-haspopup="listbox" aria-expanded={!!open} onClick={onClick}>
      <span>{value}</span>
      <ChevronDown size={16} />
    </button>
  );
}
function LiveDD() {
  const [value, setValue] = useState('1080i50');
  const [open, setOpen] = useState(false);
  const ref = useOutside(open, () => setOpen(false));
  return (
    <div className="k-dd-wrap" ref={ref}>
      <DD value={value} open={open} onClick={() => setOpen(!open)} />
      {open && (
        <div className="k-menu" role="listbox">
          <MenuItems
            value={value}
            onPick={(x) => {
              setValue(x);
              setOpen(false);
            }}
          />
        </div>
      )}
    </div>
  );
}
function Dropdowns({ v }: { v: L }) {
  const lab = <span className="k-label">Format</span>;
  return (
    <div data-dd={v} className="mq-fgrid">
      <S c="Normal">
        <div className="k-field">
          {lab}
          <LiveDD />
        </div>
      </S>
      <S c="Survol">
        <div className="k-field">
          {lab}
          <DD value="1080i50" st="is-hover" />
        </div>
      </S>
      <S c="Focus">
        <div className="k-field">
          {lab}
          <DD value="1080i50" st="is-focus" />
        </div>
      </S>
      <S c="Désactivé">
        <div className="k-field">
          {lab}
          <DD value="1080i50" dis />
        </div>
      </S>
      <S c="Ouverte">
        <div className="k-field">
          {lab}
          <div className="k-dd-wrap">
            <DD value="1080p50" open />
            <div className="k-menu static">
              <MenuItems value="1080p50" hover="2160p50" />
            </div>
          </div>
        </div>
      </S>
    </div>
  );
}

// ---------- 5. Cases à cocher ----------
function Cb({ on, mix, st = '', dis, label, onChange }: { on?: boolean; mix?: boolean; st?: string; dis?: boolean; label: string; onChange?: (v: boolean) => void }) {
  return (
    <label className={`k-check${on ? ' on' : ''}${mix ? ' mix' : ''}${st ? ` ${st}` : ''}${dis ? ' dis' : ''}`} onClick={(e) => e.stopPropagation()}>
      <input type="checkbox" checked={!!on} disabled={dis} onChange={(e) => onChange?.(e.target.checked)} />
      <span className="k-box">{mix ? <Minus /> : <Check />}</span>
      {label}
    </label>
  );
}
function LiveCbs() {
  const [s, set] = useState({ Vidéo: true, Audio: true, 'Données ANC': false } as Record<string, boolean>);
  return (
    <div className="k-radios">
      {Object.keys(s).map((k) => (
        <Cb key={k} label={k} on={s[k]} onChange={(x) => set({ ...s, [k]: x })} />
      ))}
    </div>
  );
}
function Checks({ v }: { v: L }) {
  return (
    <div data-cb={v} className="mq-specs">
      <S c="Normal">
        <LiveCbs />
      </S>
      <S c="Survol">
        <Cb label="Audio" st="is-hover" />
      </S>
      <S c="Focus">
        <Cb label="Vidéo" on st="is-focus" />
      </S>
      <S c="Mixte">
        <Cb label="Canaux 1–8" mix />
      </S>
      <S c="Désactivé">
        <div className="k-radios">
          <Cb label="Vidéo" on dis />
          <Cb label="Audio" dis />
        </div>
      </S>
      <S c="Erreur">
        <div className="k-radios">
          <Cb label="Vidéo" />
          <span className="k-msg">Choisir au moins un flux</span>
        </div>
      </S>
    </div>
  );
}

// ---------- 6. Radios ----------
function Rd({ on, st = '', dis, label, onPick }: { on?: boolean; st?: string; dis?: boolean; label: string; onPick?: () => void }) {
  return (
    <label className={`k-check k-radio${on ? ' on' : ''}${st ? ` ${st}` : ''}${dis ? ' dis' : ''}`} onClick={(e) => e.stopPropagation()}>
      <input type="radio" checked={!!on} disabled={dis} onChange={() => onPick?.()} />
      <span className="k-box" />
      {label}
    </label>
  );
}
function LiveRds() {
  const opts = ['SMPTE 2022-7', 'Rouge seul', 'Bleu seul'];
  const [val, set] = useState(opts[0]);
  return (
    <div className="k-radios" role="radiogroup">
      {opts.map((o) => (
        <Rd key={o} label={o} on={o === val} onPick={() => set(o)} />
      ))}
    </div>
  );
}
function Radios({ v }: { v: L }) {
  return (
    <div data-rd={v} className="mq-stack">
      <S c="Normal">
        <LiveRds />
      </S>
      <div className="mq-specs">
        <S c="Survol">
          <div className="k-radios">
            <Rd label="Rouge seul" st="is-hover" />
          </div>
        </S>
        <S c="Focus">
          <div className="k-radios">
            <Rd label="SMPTE 2022-7" on st="is-focus" />
          </div>
        </S>
        <S c="Désactivé">
          <div className="k-radios">
            <Rd label="SMPTE 2022-7" on dis />
            <Rd label="Bleu seul" dis />
          </div>
        </S>
      </div>
    </div>
  );
}

// ---------- 7. Interrupteurs ----------
function Switches({ v }: { v: L }) {
  return (
    <div data-sw={v} className="mq-stack">
      <div>
        {[
          ['CAM 1', true],
          ['CAM 2', false],
          ['NMOS', true],
        ].map(([l, on]) => (
          <div key={l as string} className="k-swrow">
            <span>{l}</span>
            <LiveSw on={on as boolean} label={l as string} />
          </div>
        ))}
      </div>
      <div className="mq-specs">
        <S c="Allumé">
          <Sw on label="Allumé" />
        </S>
        <S c="Éteint">
          <Sw on={false} label="Éteint" />
        </S>
        <S c="Survol">
          <Sw on={false} st="is-hover" label="Survol" />
        </S>
        <S c="Focus">
          <Sw on st="is-focus" label="Focus" />
        </S>
        <S c="Désactivé">
          <div className="mq-sub">
            <Sw on dis label="Désactivé allumé" />
            <Sw on={false} dis label="Désactivé éteint" />
          </div>
        </S>
      </div>
    </div>
  );
}

// ---------- 8. Segmenté ----------
function Seg({ opts, value, onChange, hover, focus, dis }: { opts: string[]; value: string; onChange?: (v: string) => void; hover?: string; focus?: string; dis?: boolean }) {
  return (
    <div className={`k-seg${dis ? ' dis' : ''}`} role="group">
      {opts.map((o) => (
        <button
          key={o}
          type="button"
          disabled={dis}
          aria-pressed={o === value}
          className={[o === value ? 'on' : '', o === hover ? 'is-hover' : '', o === focus ? 'is-focus' : ''].filter(Boolean).join(' ')}
          onClick={(e) => {
            e.stopPropagation();
            onChange?.(o);
          }}
        >
          {o}
        </button>
      ))}
    </div>
  );
}
function LiveSeg({ opts }: { opts: string[] }) {
  const [v, set] = useState(opts[0]);
  return <Seg opts={opts} value={v} onChange={set} />;
}
function Segs({ v }: { v: L }) {
  const F = ['1080i50', '1080p50', '2160p50'];
  return (
    <div data-seg={v} className="mq-stack">
      <div className="mq-specs">
        <div className="k-field">
          <span className="k-label">Format</span>
          <LiveSeg opts={F} />
        </div>
        <div className="k-field">
          <span className="k-label">Ports</span>
          <LiveSeg opts={['Indépendants', 'Par paires']} />
        </div>
      </div>
      <div className="mq-specs">
        <S c="Survol">
          <Seg opts={F} value="1080i50" hover="1080p50" />
        </S>
        <S c="Focus">
          <Seg opts={F} value="1080i50" focus="1080i50" />
        </S>
        <S c="Désactivé">
          <Seg opts={F} value="1080i50" dis />
        </S>
      </div>
    </div>
  );
}

// ---------- 9. États ----------
const TONES: [Tone, string][] = [
  ['ok', 'En marche'],
  ['warn', 'Paquets perdus'],
  ['err', 'Signal perdu'],
  ['pending', 'En attente'],
  ['off', 'Arrêté'],
];
function States({ v }: { v: L }) {
  return (
    <div data-st={v} className="mq-stack">
      <div className="mq-stack" style={{ gap: 8 }}>
        {TONES.map(([t, w]) => (
          <div key={t}>
            <Status tone={t}>{w}</Status>
          </div>
        ))}
      </div>
      <div className="mq-sep" />
      <div className="mq-mini">
        <div>
          <b>CAM 1</b>
          <Status tone="ok">En marche</Status>
        </div>
        <div>
          <b>MICROS</b>
          <Status tone="warn">Paquets perdus</Status>
        </div>
      </div>
    </div>
  );
}

// ---------- 10. Étiquettes ----------
function Tags({ v }: { v: L }) {
  const rows: [string, string[]][] = [
    ['CAM 1', ['1080i50', '2022-7', '8 canaux']],
    ['Mire régie', ['Mire', '1080i50']],
    ['Graphics', ['Plugin', 'v1.2.0']],
  ];
  return (
    <div data-tag={v} className="mq-mini">
      {rows.map(([n, t]) => (
        <div key={n}>
          <b>{n}</b>
          <span className="k-tags">
            {t.map((x) => (
              <span key={x} className="k-tag">
                {x}
              </span>
            ))}
          </span>
        </div>
      ))}
    </div>
  );
}

// ---------- 11. Curseurs ----------
function Slider({ label, min, max, value: first, unit, st, dis, ticks }: { label: string; min: number; max: number; value: number; unit: string; st?: string; dis?: boolean; ticks?: number[] }) {
  const [v, set] = useState(first);
  const p = `${((v - min) / (max - min)) * 100}%`;
  return (
    <div className="k-field" onClick={(e) => e.stopPropagation()}>
      <span className="k-label">{label}</span>
      <div className="k-slider">
        <input type="range" className={`k-range${st ? ` ${st}` : ''}`} min={min} max={max} value={v} disabled={dis} style={{ '--p': p } as CSSProperties} onChange={(e) => set(Number(e.target.value))} aria-label={label} />
        <span className={`k-input${dis ? ' dis' : ''}`}>
          <input
            value={v}
            disabled={dis}
            inputMode="numeric"
            onChange={(e) => {
              const n = Number(e.target.value.replace(',', '.').replace('−', '-'));
              if (Number.isFinite(n)) set(Math.max(min, Math.min(max, n)));
            }}
            aria-label={label}
          />
          <span className="unit">{unit}</span>
        </span>
      </div>
      {ticks && (
        <div className="k-ticks">
          {ticks.map((t) => (
            <span key={t}>{t}</span>
          ))}
        </div>
      )}
    </div>
  );
}
function Sliders({ v }: { v: L }) {
  return (
    <div data-sl={v} className="mq-stack" style={{ gap: 20 }}>
      <Slider label="Niveau" min={-60} max={0} value={-18} unit="dB" ticks={[-60, -45, -30, -15, 0]} />
      <Slider label="Latence" min={0} max={1000} value={200} unit="ms" ticks={[0, 250, 500, 750, 1000]} />
      <div className="mq-specs">
        <S c="Focus" grow>
          <Slider label="Niveau" min={-60} max={0} value={-18} unit="dB" st="is-focus" />
        </S>
        <S c="Désactivé" grow>
          <Slider label="Niveau" min={-60} max={0} value={-18} unit="dB" dis />
        </S>
      </div>
    </div>
  );
}

// ---------- 12. Jauges et chiffres ----------
const lvl = (p: number) => (p >= 90 ? 'err' : p >= 75 ? 'warn' : '');
function Stat({ label, value, unit, pct }: { label: string; value: string; unit?: string; pct?: number }) {
  const r = 18;
  const c = 2 * Math.PI * r;
  return (
    <div className="k-stat">
      {pct !== undefined ? (
        <svg className="k-ring" viewBox="0 0 44 44" aria-hidden="true">
          <circle className="bg" cx="22" cy="22" r={r} />
          <circle className={`fg ${lvl(pct)}`} cx="22" cy="22" r={r} strokeDasharray={`${(pct / 100) * c} ${c}`} transform="rotate(-90 22 22)" />
        </svg>
      ) : (
        <span className="k-ring" />
      )}
      <span className="k-stat-l">{label}</span>
      <span className="k-stat-v">
        {value}
        {unit && <small>{unit}</small>}
      </span>
      {pct !== undefined && (
        <div className={`k-meter ${lvl(pct)}`}>
          <i style={{ width: `${pct}%` }} />
        </div>
      )}
    </div>
  );
}
function Kpis({ v }: { v: L }) {
  return (
    <div data-kpi={v}>
      <div className="k-stats">
        <Stat label="Processeur" value="41" unit="%" pct={41} />
        <Stat label="Mémoire" value="82" unit="%" pct={82} />
        <Stat label="Disque" value="93" unit="%" pct={93} />
        <Stat label="Reçus" value="9,6" unit="Gb/s" />
        <Stat label="Pertes" value="0" />
      </div>
    </div>
  );
}

// ---------- 13. Cartes ----------
function Cards({ v }: { v: L }) {
  return (
    <div data-card={v} className={v === 'c' ? '' : 'mq-cardbg'}>
      <div className="k-card">
        <div className="k-card-h">
          <Clock size={16} />
          <h3>PTP</h3>
          <Status tone="ok">Verrouillé</Status>
          <LiveSw on label="PTP" />
        </div>
        <div className="k-card-b">
          <div className="k-kv">
            <span>Domaine</span>
            <span className="num">127</span>
          </div>
          <div className="k-kv">
            <span>Grand maître</span>
            <span className="mono">00-1D-C1-FF-FE-12-34-56</span>
          </div>
          <div className="k-kv">
            <span>Décalage</span>
            <span className="num">12 ns</span>
          </div>
        </div>
        <div className="k-sect">
          <h4>Réseau</h4>
          <div className="k-kv">
            <span>Interface</span>
            <span className="mono">ens1f0</span>
          </div>
          <div className="k-kv">
            <span>Adresse</span>
            <span className="mono">10.10.4.21</span>
          </div>
        </div>
      </div>
    </div>
  );
}

// ---------- 14. Lignes de tableau ----------
const ROWS = [
  { name: 'CAM 1', addr: '239.10.1.1:20000', tags: ['1080i50', '2022-7'], tone: 'ok' as Tone, st: 'En marche', on: true, cls: 'is-hover', cap: 'Survol', hue: 210 },
  { name: 'CAM 2', addr: '239.10.1.2:20000', tags: ['1080i50'], tone: 'ok' as Tone, st: 'En marche', on: true, cls: 'sel', cap: 'Choisie', hue: 140 },
  { name: 'MICROS', addr: '239.10.6.1:5004', tags: ['16 canaux'], tone: 'warn' as Tone, st: 'Paquets perdus', on: true, cls: '', cap: '', audio: true },
  { name: 'CAM 4', addr: '239.10.1.4:20000', tags: ['1080i50'], tone: 'off' as Tone, st: 'Arrêté', on: false, cls: 'dim', cap: 'Désactivée', off: true },
  { name: 'CAM 5', addr: '239.10.1.5:20000', tags: ['1080p50'], tone: 'pending' as Tone, st: 'En attente', on: true, cls: 'pend', cap: 'Non enregistrée', hue: 20 },
];
function Rows({ v }: { v: L }) {
  return (
    <div data-row={v} className="mq-scroll">
      <table className="k-tbl" style={{ minWidth: 640 }}>
        <thead>
          <tr>
            <th className="thumbc" />
            <th>Nom</th>
            <th className="addr">Adresse</th>
            <th>Format</th>
            <th>État</th>
            <th className="act" />
            <th />
          </tr>
        </thead>
        <tbody>
          {ROWS.map((r) => (
            <tr key={r.name} className={r.cls}>
              <td className="thumbc">
                <Thumb hue={r.hue} audio={r.audio} off={r.off} />
              </td>
              <td>
                <span className="name">{r.name}</span>
                <span className="sub">{r.addr}</span>
              </td>
              <td className="addr mono t2">{r.addr}</td>
              <td>
                <span className="k-tags">
                  {r.tags.map((x) => (
                    <span key={x} className="k-tag">
                      {x}
                    </span>
                  ))}
                </span>
              </td>
              <td>
                <Status tone={r.tone}>{r.st}</Status>
              </td>
              <td className="act">
                <div>
                  <LiveSw on={r.on} label={r.name} />
                  <IconBtn icon={<MoreHorizontal size={16} />} tip="Plus d'actions" ghost sm />
                </div>
              </td>
              <td className="mq-cap" style={{ width: 1 }}>
                {r.cap}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

// ---------- 15. Fenêtres ----------
function Windows({ v }: { v: L }) {
  return (
    <div data-win={v} className="mq-back">
      <div className="k-modal" role="dialog" aria-label="CAM 1">
        <div className="k-modal-h">
          <h3>CAM 1</h3>
          <Status tone="ok">En marche</Status>
          <span style={{ flex: 1 }} />
          <LiveSw on label="CAM 1" />
          <IconBtn icon={<X size={16} />} tip="Fermer" ghost />
        </div>
        <div className="k-modal-b" data-fld="a">
          <Fld label="Nom" value="CAM 1" />
          <div className="row2">
            <Fld label="Adresse" value="239.10.1.1" mono />
            <Fld label="Port" value="20000" />
          </div>
        </div>
        <div className="k-modal-f">
          <Btn k="danger">Supprimer</Btn>
          <span className="sp" />
          <Btn>Annuler</Btn>
          <Btn k="primary">Modifier</Btn>
        </div>
      </div>
      <div className="k-modal confirm" role="dialog" aria-label="Supprimer CAM 1 ?">
        <div className="k-modal-h">
          <h3>Supprimer CAM 1 ?</h3>
          <span style={{ flex: 1 }} />
          <IconBtn icon={<X size={16} />} tip="Fermer" ghost />
        </div>
        <div className="k-modal-b">
          <span className="mono">239.10.1.1:20000</span>
        </div>
        <div className="k-modal-f">
          <span className="sp" />
          <Btn>Annuler</Btn>
          <Btn k="confirm">Supprimer</Btn>
        </div>
      </div>
    </div>
  );
}

// ---------- 16. Toasts et bannières ----------
function Toasts({ v }: { v: L }) {
  const close = <IconBtn icon={<X size={14} />} tip="Fermer" ghost sm />;
  return (
    <div data-toast={v} className="mq-stack">
      <div className="k-toast">
        <CircleCheck size={16} className="ok" />
        <span className="tx">CAM 1 créé</span>
        {close}
      </div>
      <div className="k-toast e">
        <CircleAlert size={16} className="err" />
        <span className="tx">
          Impossible de joindre <span className="mono">10.10.4.21</span>
        </span>
        {close}
      </div>
      <div className="k-toast n">
        <Trash2 size={16} />
        <span className="tx">CAM 3 supprimé</span>
        <button type="button" className="link">
          Annuler
        </button>
      </div>
      <div className="mq-sep" />
      <div className="k-banner">
        <TriangleAlert size={16} />
        <span className="ic">
          <TriangleAlert size={14} />
        </span>
        <span className="tx">{v === 'd' ? <><b>PTP</b>non verrouillé</> : 'PTP non verrouillé'}</span>
        <Btn sm>Relire</Btn>
      </div>
      <div className="k-banner err">
        <CircleAlert size={16} />
        <span className="ic">
          <CircleAlert size={14} />
        </span>
        <span className="tx">{v === 'd' ? <><b>Carte SDI 2</b>absente</> : 'Carte SDI 2 absente'}</span>
      </div>
    </div>
  );
}

// ---------- 17. Infobulles et menus ----------
function MenuBody({ v, hover }: { v: L; hover?: boolean }) {
  const side = (s: string) => (v === 'c' ? <span className="side">{s}</span> : null);
  return (
    <>
      {v === 'c' && <div className="k-mh">CAM 1</div>}
      <button type="button" className={`k-mi${hover ? ' is-hover' : ''}`}>
        <Pencil size={14} />
        Modifier{side('E')}
      </button>
      <button type="button" className="k-mi">
        <Copy size={14} />
        Dupliquer{side('Ctrl D')}
      </button>
      <button type="button" className="k-mi">
        <Link2 size={14} />
        Copier l'adresse
      </button>
      <div className="k-msep" />
      <button type="button" className="k-mi danger">
        <Trash2 size={14} />
        Supprimer{side('Suppr')}
      </button>
    </>
  );
}
function LiveMenu({ v }: { v: L }) {
  const [open, setOpen] = useState(false);
  const ref = useOutside(open, () => setOpen(false));
  return (
    <div className="mq-live" ref={ref}>
      <button type="button" className={`k-btn icon ghost${open ? ' is-hover' : ''}`} aria-label="Plus d'actions" aria-expanded={open} onClick={() => setOpen(!open)}>
        <MoreHorizontal size={16} />
      </button>
      {open && (
        <div className="k-menu" role="menu" onClick={() => setOpen(false)}>
          <MenuBody v={v} />
        </div>
      )}
    </div>
  );
}
function Menus({ v }: { v: L }) {
  return (
    <div data-menu={v} data-tip={v} className="mq-menuspec">
      <S c="Infobulle">
        <div className="mq-tipzone">
          <IconBtn icon={<Pencil size={14} />} tip="Modifier" keycap={v === 'd' ? 'E' : undefined} st="is-hover" showTip />
          <IconBtn icon={<Copy size={14} />} tip="Dupliquer" keycap={v === 'd' ? 'Ctrl D' : undefined} />
          <LiveMenu v={v} />
        </div>
      </S>
      <S c="Menu">
        <div className="k-menu">
          <MenuBody v={v} hover />
        </div>
      </S>
    </div>
  );
}

// ---------- La page entière ----------
function App() {
  const [picks, setPicks] = useState<Picks>(load);
  const [dark, setDark] = useState(() => document.documentElement.dataset.theme !== 'light');
  const [copied, setCopied] = useState(false);
  const pick = (fam: string, v: L) => {
    setPicks((p) => {
      if (p[fam] === v) return p;
      const next = { ...p, [fam]: v };
      save(next);
      return next;
    });
  };
  const recap = FAMS.map((f) => `${f.short} ${picks[f.id]?.toUpperCase() ?? '–'}`).join(' · ');
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(recap);
    } catch {
      const ta = document.createElement('textarea');
      ta.value = recap;
      document.body.appendChild(ta);
      ta.select();
      try {
        document.execCommand('copy');
      } catch {
        /* rien */
      }
      ta.remove();
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  const n = FAMS.filter((f) => picks[f.id]).length;
  return (
    <Pick.Provider value={{ picks, pick }}>
      <div className="mq">
        <header className="mq-bar">
          <h1>Composants</h1>
          <nav className="mq-recap" aria-label="Choix">
            {FAMS.map((f) => (
              <a
                key={f.id}
                href={`#f-${f.id}`}
                className={picks[f.id] ? 'on' : ''}
                onClick={(e) => {
                  e.preventDefault();
                  document.getElementById(`f-${f.id}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
                }}
              >
                {f.short}
                <b>{picks[f.id]?.toUpperCase() ?? '–'}</b>
              </a>
            ))}
          </nav>
          <span className="mq-n">
            {n}/{FAMS.length}
          </span>
          <Btn k="sec" sm icon={copied ? <Check size={13} /> : <Copy size={13} />} onClick={() => void copy()}>
            {copied ? 'Copié' : 'Copier'}
          </Btn>
          <button
            type="button"
            className="k-btn icon ghost sm"
            aria-label={dark ? 'Thème clair' : 'Thème sombre'}
            onClick={() => {
              setTheme(dark ? 'light' : 'dark');
              setDark(!dark);
            }}
          >
            {dark ? <Sun size={15} /> : <Moon size={15} />}
          </button>
        </header>
        <main className="mq-main">
          <Fam n={1} id="entete" min={2000} names={['Titre dans la barre du haut', 'Compact 64 px', 'Titre et onglets sur une ligne', 'Bande et tuiles']} render={(v) => <Header v={v} />} />
          <section className="mq-fam" id="f-onglets">
            <h2>
              Onglets
              <span className="k-tag">Référence</span>
            </h2>
            <RefTabs />
          </section>
          <Fam n={2} id="boutons" min={600} names={['Plein', 'Doux', 'Contour', 'Arrondi']} render={(v) => <Buttons v={v} />} />
          <Fam n={3} id="champs" names={['Contour', 'Plein', 'Souligné', 'Trait fin']} render={(v) => <Fields v={v} />} />
          <Fam n={4} id="listes" names={['Comme un champ', 'Pleine', 'Discrète', 'Chevron séparé']} render={(v) => <Dropdowns v={v} />} />
          <Fam n={5} id="cases" min={420} names={['Accent', 'Neutre', 'Accent léger', 'Grande']} render={(v) => <Checks v={v} />} />
          <Fam n={6} id="radios" min={420} names={['Accent', 'Anneau', 'Neutre', 'Tuiles']} render={(v) => <Radios v={v} />} />
          <Fam n={7} id="inter" min={420} names={['32 × 18', '40 × 22, coche', 'Contour', 'Neutre']} render={(v) => <Switches v={v} />} />
          <Fam n={8} id="seg" min={420} names={['Relief', 'Contour', 'Accent léger', 'Inversé']} render={(v) => <Segs v={v} />} />
          <Fam n={9} id="etats" min={280} names={['Point 8, mot neutre', 'Point 6, mot gris', 'Mot coloré', 'Pastille neutre']} render={(v) => <States v={v} />} />
          <Fam n={10} id="tags" min={280} names={['Carré', 'Pilule', 'Contour', 'Texte']} render={(v) => <Tags v={v} />} />
          <Fam n={11} id="curseurs" names={['Piste 4', 'Fin', 'Neutre', 'Graduée']} render={(v) => <Sliders v={v} />} />
          <Fam n={12} id="jauges" names={['Barre sous le chiffre', 'Liste', 'Tuiles', 'Anneaux']} render={(v) => <Kpis v={v} />} />
          <Fam n={13} id="cartes" min={420} names={['Bordée', 'Sans bordure', 'Section sans carte', 'En-tête teinté']} render={(v) => <Cards v={v} />} />
          <Fam n={14} id="lignes" min={2000} names={['40 px', '56 px, vignette et adresse', '40 px, sans filets', '56 px, vignette']} render={(v) => <Rows v={v} />} />
          <Fam n={15} id="fenetres" names={['Filets', 'Sans filets', 'En-tête et pied teintés', 'Grand titre']} render={(v) => <Windows v={v} />} />
          <Fam n={16} id="toasts" names={['Gris', 'Inversé', 'Teinté', 'Pilule']} render={(v) => <Toasts v={v} />} />
          <Fam n={17} id="menus" names={['Gris', 'Inversé', 'Flèche et raccourcis', 'Sans icônes']} render={(v) => <Menus v={v} />} />
        </main>
      </div>
    </Pick.Provider>
  );
}

function RefTabs() {
  const [t, setT] = useState('receivers');
  const [f, setF] = useState('tous');
  return (
    <div className="mq-ref">
      <Tabs
        pos="top"
        value={t}
        onChange={setT}
        items={[
          { id: 'receivers', label: 'Receivers', n: 12 },
          { id: 'senders', label: 'Senders', n: 4 },
          { id: 'reglages', label: 'Réglages' },
        ]}
      />
      <div className="mq-ref-pad" />
      <Tabs
        pos="bottom"
        value={f}
        onChange={setF}
        items={[
          { id: 'tous', label: 'Tous', n: 12 },
          { id: 'actifs', label: 'Actifs', n: 11 },
          { id: 'coupes', label: 'Coupés', n: 1 },
        ]}
      />
    </div>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
