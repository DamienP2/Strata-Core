// Les composants d'image et de son communs aux applis : vumètre, étiquette posée sur une image,
// chiffre clé, timecode, volume d'écoute, heure du serveur, ligne de source. Un seul dessin par
// fonction : une appli qui en a besoin le prend ici, elle ne le redessine pas.
import { useEffect, useRef, type CSSProperties, type ReactNode } from 'react';
import { Clock, Headphones, Volume2, VolumeX } from 'lucide-react';

// --- Vumètre -------------------------------------------------------------------------------

/** La place d'un niveau (dBFS) sur l'échelle des vumètres (0 à 1) : plus fine en haut, comme
 * une échelle de crête (−60 à −40 : un quart, −40 à −20 : un bon tiers, −20 à 0 : le reste). */
export const dbPos = (db: number) => {
  if (!Number.isFinite(db) || db <= -60) return 0;
  if (db >= 0) return 1;
  if (db >= -20) return 0.6 + ((db + 20) / 20) * 0.4;
  if (db >= -40) return 0.25 + ((db + 40) / 20) * 0.35;
  return ((db + 60) / 20) * 0.25;
};
/** Les graduations de l'échelle (dBFS). */
export const VU_SCALE = [0, -3, -6, -9, -12, -18, -24, -30, -40, -50, -60];
/** Les couleurs d'une barre : vert jusqu'à −9, orange jusqu'à −1, rouge au-dessus. */
export const VU_LED = (() => {
  const a = (dbPos(-9) * 100).toFixed(1);
  const r = (dbPos(-1) * 100).toFixed(1);
  return `linear-gradient(to top, #1fcf6e 0%, #2fd27a ${a}%, #ffb020 ${a}%, #ffb020 ${r}%, #ff4458 ${r}%)`;
})();

export interface VuLevel {
  /** Crête (dBFS). */
  peak: number;
  /** Niveau moyen (dBFS), marqué d'un trait. */
  rms?: number;
}

export interface VuProps {
  /** Un niveau par canal : la crête seule, ou crête et moyenne. */
  levels: (number | VuLevel)[];
  /** `full` : avec l'échelle ; `compact` : les barres seules (mêmes couleurs, mêmes seuils). */
  size?: 'full' | 'compact';
  /** Plus grand (instrument en pleine page). */
  big?: boolean;
  /** Posé sur une image : fond translucide. */
  overlay?: boolean;
  /** La crête chiffrée et le témoin de saturation au-dessus de chaque barre. */
  numbers?: boolean;
  /** Le nom de chaque canal sous sa barre (sinon rien ; `true` : 1, 2, 3…). */
  names?: string[] | boolean;
  /** Les canaux écoutés seuls (à partir de 1), avec un bouton d'écoute par canal. */
  solo?: number[];
  onSolo?: (channel: number) => void;
  soloTitle?: (channel: number, on: boolean) => string;
  /** Les canaux muets (à partir de 1) : leur barre est cerclée. */
  silent?: number[];
  /** Une zone repérée sur les barres (dBFS, du bas au haut) : là où le niveau est attendu. */
  zone?: [number, number];
  className?: string;
  label?: string;
}

const lv = (x: number | VuLevel): VuLevel => (typeof x === 'number' ? { peak: x } : x);
const num = (v: number, digits: number) => (v <= -60 ? '−∞' : v.toFixed(digits).replace('-', '−'));

/**
 * Le vumètre des applis Strata : barres à segments, échelle en dBFS de 0 à −60 (−18 mis en
 * avant), crête tenue deux secondes. Les niveaux viennent de l'appli (mesurés par le serveur) ;
 * pour un son lu dans le navigateur, voir `VuLive`.
 */
export function Vu({ levels, size = 'full', big, overlay, numbers, names, solo, onSolo, soloTitle, silent, zone, className, label }: VuProps) {
  const hold = useRef<{ v: number; at: number }[]>([]);
  const over = useRef<number[]>([]);
  const now = Date.now();
  const ls = levels.map(lv);
  ls.forEach((l, i) => {
    const h = hold.current[i];
    if (!h || l.peak >= h.v || now - h.at > 2000) hold.current[i] = { v: l.peak, at: now };
    if (l.peak > -0.5) over.current[i] = now;
  });
  const compact = size === 'compact';
  const cls = ['st-vu', compact ? 'compact' : '', big ? 'big' : '', overlay ? 'overlay' : '', numbers ? 'numbers' : '', names ? 'named' : '', onSolo ? 'solo' : '', className ?? ''].filter(Boolean).join(' ');
  return (
    <div className={cls} role={label ? 'group' : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {!compact && <VuScale big={big} />}
      {ls.map((l, i) => {
        const c = i + 1;
        const on = !!solo?.includes(c);
        const dead = !!silent?.includes(c);
        const hv = hold.current[i]?.v ?? -120;
        return (
          <div key={i} className="st-vu-ch">
            {numbers && <span className={`st-vu-pk ${hv > -1 ? 'r' : hv > -9 ? 'a' : ''}`}>{num(hv, big ? 1 : 0)}</span>}
            {numbers && <i className={now - (over.current[i] ?? 0) < 3000 ? 'st-vu-over on' : 'st-vu-over'} title="OVER" />}
            <div className={dead ? 'st-vu-bar dead' : 'st-vu-bar'} title={`${num(l.peak, 1)} dBFS`}>
              <div className="st-vu-led" style={{ background: VU_LED }} />
              <div className="st-vu-cover" style={{ height: `${(1 - dbPos(l.peak)) * 100}%` }} />
              {zone && <div className="st-vu-zone" style={{ bottom: `${dbPos(zone[0]) * 100}%`, height: `${(dbPos(zone[1]) - dbPos(zone[0])) * 100}%` }} />}
              {l.rms != null && <div className="st-vu-rms" style={{ bottom: `${dbPos(l.rms) * 100}%` }} />}
              {!compact && <div className="st-vu-hold" style={{ bottom: `${dbPos(hv) * 100}%` }} />}
              <div className="st-vu-ref" style={{ bottom: `${dbPos(-18) * 100}%` }} />
            </div>
            {names && <span className={on || dead ? 'st-vu-name a' : 'st-vu-name'}>{Array.isArray(names) ? (names[i] ?? c) : c}</span>}
            {onSolo && (
              <button type="button" className={on ? 'st-vu-solo on' : 'st-vu-solo'} aria-pressed={on} title={soloTitle?.(c, on)} aria-label={soloTitle?.(c, on)} onClick={() => onSolo(c)}>
                <Headphones size={10} />
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}

function VuScale({ big }: { big?: boolean }) {
  return (
    <div className="st-vu-scale" aria-hidden="true">
      {VU_SCALE.filter((d) => big || ![-3, -50].includes(d)).map((d) => (
        <span key={d} className={d === -18 ? 'ref' : ''} style={{ bottom: `${dbPos(d) * 100}%` }}>
          {d}
        </span>
      ))}
    </div>
  );
}

/**
 * Le même vumètre pour un son lu dans le navigateur : `read` rend la crête linéaire (0 à 1) de
 * chaque canal, lue trente fois par seconde ; les barres sont posées en place, sans nouveau rendu
 * de React. Montée immédiate, retombée de 20 dB par seconde, crête tenue une seconde et demie.
 */
export function VuLive({ read, names = ['L', 'R'], size = 'full', overlay, className }: { read: (() => ArrayLike<number>) | null; names?: string[]; size?: 'full' | 'compact'; overlay?: boolean; className?: string }) {
  const root = useRef<HTMLDivElement>(null);
  const n = names.length;
  useEffect(() => {
    const el = root.current;
    if (!el || !read) return;
    const covers = [...el.querySelectorAll<HTMLElement>('.st-vu-cover')];
    const holds = [...el.querySelectorAll<HTMLElement>('.st-vu-hold')];
    const level = covers.map(() => -60);
    const hold = covers.map(() => -60);
    const holdAt = covers.map(() => 0);
    const shown = covers.map(() => '');
    let raf = 0;
    let last = performance.now();
    const draw = (now: number) => {
      raf = requestAnimationFrame(draw);
      if (now - last < 32) return;
      const dt = (now - last) / 1000;
      last = now;
      // Pas affiché : rien à dessiner.
      if (!el.clientHeight) return;
      const peaks = read();
      covers.forEach((cover, ch) => {
        const p = peaks[ch] ?? 0;
        const db = p > 0 ? Math.max(-60, 20 * Math.log10(p)) : -60;
        level[ch] = db > level[ch] ? db : Math.max(db, level[ch] - 20 * dt);
        if (level[ch] >= hold[ch] || now - holdAt[ch] > 1500) {
          hold[ch] = level[ch];
          holdAt[ch] = now;
        }
        const state = `${level[ch].toFixed(1)}|${hold[ch].toFixed(1)}`;
        if (state === shown[ch]) return;
        shown[ch] = state;
        cover.style.height = `${(1 - dbPos(level[ch])) * 100}%`;
        const h = holds[ch];
        if (h) {
          h.style.bottom = `${dbPos(hold[ch]) * 100}%`;
          h.style.opacity = hold[ch] > -59 ? '1' : '0';
        }
      });
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [read, n]);
  const compact = size === 'compact';
  return (
    <div ref={root} className={['st-vu', 'live', 'named', compact ? 'compact' : '', overlay ? 'overlay' : '', className ?? ''].filter(Boolean).join(' ')} aria-hidden="true">
      {!compact && <VuScale />}
      {names.map((name, i) => (
        <div key={i} className="st-vu-ch">
          <div className="st-vu-bar">
            <div className="st-vu-led" style={{ background: VU_LED }} />
            <div className="st-vu-cover" style={{ height: '100%' }} />
            {!compact && <div className="st-vu-hold" style={{ bottom: 0, opacity: 0 }} />}
            <div className="st-vu-ref" style={{ bottom: `${dbPos(-18) * 100}%` }} />
          </div>
          <span className="st-vu-name">{name}</span>
        </div>
      ))}
    </div>
  );
}

// --- Étiquette, chiffre clé, timecode ------------------------------------------------------

/** Une information posée sur une image (REC, NOIR, GEL, SILENCE…) : rouge pour l'antenne et
 * l'enregistrement, orange pour une alerte. Ce n'est pas un bouton. */
export function Flag({ tone = 'live', dot, children, className, title }: { tone?: 'live' | 'warn'; dot?: boolean; children: ReactNode; className?: string; title?: string }) {
  return (
    <span className={`st-flag ${tone} ${className ?? ''}`} title={title}>
      {dot && <i />}
      {children}
    </span>
  );
}

/** Un chiffre clé : son libellé en capitales, la valeur, son unité, une ligne de détail. */
export function Kpi({ label, value, unit, detail, tone, small, title }: { label: ReactNode; value: ReactNode; unit?: ReactNode; detail?: ReactNode; tone?: 'ok' | 'warn' | 'bad' | 'live'; small?: boolean; title?: string }) {
  return (
    <div className={`st-kpi ${tone ?? ''} ${small ? 'small' : ''}`} title={title}>
      <label>{label}</label>
      <b>
        {value}
        {unit != null && <small>{unit}</small>}
      </b>
      {detail != null && <span>{detail}</span>}
    </div>
  );
}

/** Le timecode principal d'un lecteur ou d'un programme. */
export function Timecode({ children, className, style, title }: { children: ReactNode; className?: string; style?: CSSProperties; title?: string }) {
  return (
    <span className={`st-tc ${className ?? ''}`} style={style} title={title}>
      {children}
    </span>
  );
}

// --- Volume d'écoute -----------------------------------------------------------------------

/** Le son entendu dans le navigateur : couper d'un clic, régler au curseur (0 à 1). */
export function Volume({ value, onChange, muted, onMuted, muteTitle, unmuteTitle, label, disabled, max = 1 }: { value: number; onChange: (v: number) => void; muted: boolean; onMuted: (m: boolean) => void; muteTitle?: string; unmuteTitle?: string; label?: string; disabled?: boolean; max?: number }) {
  const off = muted || value <= 0;
  return (
    <span className="st-volume">
      <button type="button" className="st-icon-btn ghost" disabled={disabled} aria-pressed={muted} title={muted ? unmuteTitle : muteTitle} aria-label={muted ? unmuteTitle : muteTitle} onClick={() => onMuted(!muted)}>
        {off ? <VolumeX size={16} /> : <Volume2 size={16} />}
      </button>
      <input
        type="range"
        min={0}
        max={max}
        step={0.01}
        value={muted ? 0 : value}
        disabled={disabled}
        aria-label={label}
        title={label}
        onChange={(e) => {
          const v = Number(e.target.value);
          onChange(v);
          if (muted && v > 0) onMuted(false);
        }}
      />
    </span>
  );
}

// --- Heure du serveur ----------------------------------------------------------------------

const clockFmts = new Map<string, Intl.DateTimeFormat>();
function clockFmt(tz: string) {
  let f = clockFmts.get(tz);
  if (!f) {
    const base = { hourCycle: 'h23', hour: '2-digit', minute: '2-digit', second: '2-digit' } as const;
    try {
      f = new Intl.DateTimeFormat('en-GB', { ...base, timeZone: tz || undefined });
    } catch {
      f = new Intl.DateTimeFormat('en-GB', base);
    }
    clockFmts.set(tz, f);
  }
  return f;
}

/**
 * L'heure du serveur dans la barre du haut : le nom du serveur et son heure à l'image près (25 par
 * seconde), dans son fuseau. `now` rend l'heure du serveur en millisecondes (l'appli mesure l'écart
 * avec le navigateur) ; le texte est posé en place à chaque image de l'écran.
 */
export function ServerClock({ name, now, tz, title }: { name: string; now?: () => number; tz?: string; title?: string }) {
  const out = useRef<HTMLElement>(null);
  const read = useRef(now);
  read.current = now;
  const zone = useRef(tz);
  zone.current = tz;
  useEffect(() => {
    let raf = 0;
    let sec = -1;
    let hms = '';
    let last = '';
    let lastZone = '';
    const tick = () => {
      const ms = read.current ? read.current() : Date.now();
      const s = Math.floor(ms / 1000);
      const z = zone.current ?? '';
      if (s !== sec || z !== lastZone) {
        sec = s;
        lastZone = z;
        hms = clockFmt(z).format(new Date(s * 1000));
      }
      const text = `${hms}:${String(Math.floor((ms - s * 1000) / 40)).padStart(2, '0')}`;
      if (text !== last && out.current) out.current.textContent = last = text;
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);
  return (
    <span className="st-clock" title={title}>
      <Clock size={13} /> {name || 'Strata'} <b ref={out} />
    </span>
  );
}

// --- Ligne de source -----------------------------------------------------------------------

/**
 * Une source dans une liste : sa vignette, son logo, son nom, et à droite ce que l'appli y met
 * (un point d'état, la commande d'enregistrement de la Control Room…).
 */
export function SourceRow({ pic, logo, name, detail, end, selected, disabled, onClick, onContextMenu, title, className }: { pic?: ReactNode; logo?: ReactNode; name: ReactNode; detail?: ReactNode; end?: ReactNode; selected?: boolean; disabled?: boolean; onClick?: () => void; onContextMenu?: (e: React.MouseEvent) => void; title?: string; className?: string }) {
  return (
    <div
      className={['st-src', selected ? 'sel' : '', disabled ? 'off' : '', onClick ? 'click' : '', className ?? ''].filter(Boolean).join(' ')}
      title={title}
      role={onClick ? 'button' : undefined}
      tabIndex={onClick && !disabled ? 0 : undefined}
      aria-current={selected || undefined}
      onClick={disabled ? undefined : onClick}
      onContextMenu={onContextMenu}
      onKeyDown={
        onClick && !disabled
          ? (e) => {
              if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
                e.preventDefault();
                onClick();
              }
            }
          : undefined
      }
    >
      {pic !== undefined && <div className="st-src-pic">{pic}</div>}
      <div className="st-src-text">
        <span className="st-src-name">
          {logo}
          <b>{name}</b>
        </span>
        {detail != null && <span className="st-src-detail">{detail}</span>}
      </div>
      {end}
    </div>
  );
}
