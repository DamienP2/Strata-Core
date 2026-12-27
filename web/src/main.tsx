// L'interface du Core : la connexion (et le premier administrateur), puis le cockpit.
import { PendingButtons } from './changes/Pending';
import { StrictMode, Suspense, lazy, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { ArrowRight, Bell, CloudDownload, LoaderCircle, Moon, RotateCw, Settings as SettingsIcon, Sun, Unplug } from 'lucide-react';
import '@strata/ui/styles.css';
import './core.css';
import {
  Cockpit, ContextMenuHost, DialogHost, Launcher, Login, NavToggle, ServerClock, Toasts, TopBar, UserMenu,
  addTranslations, formatNumber, formatTime, installEscape, installTooltips, instanceKey, nameTab, openAppTab, setLang, setTheme, setTimezone, t, toast, useLang, useTheme,
  type CockpitData, type CockpitInstance, type Lang, type ThemePref,
} from '@strata/ui';
import { api, ApiError, expectRestart, movedUrl, useApp, type AuthState, type PublicUser, type Restart, type Unavailable } from './api';
import { fr } from './fr';
import { appIcon, plainName } from './icons';
import { navigate, useRoute } from './router';
import { alertLink } from './settings/nav';
import { pollError } from './errors';
import { useRepeat } from './poll';
import { Presence, TAB, usePresenceBeat } from './presence';
// Les réglages (administrateurs seulement) : chargés à part, en les ouvrant.
const Settings = lazy(() => import('./settings/Settings').then((m) => ({ default: m.Settings })));

addTranslations('fr', fr);
installTooltips();
installEscape();
nameTab('cockpit');

interface CockpitWire extends Omit<CockpitData, 'apps'> {
  apps: { id: string; name: string; icon: string }[];
  /** L'appli qui sert d'accueil (Dashboard), quand elle répond : la page du Core y mène. */
  home?: string | null;
}

/** `?cockpit` : le cockpit du Core lui-même, même quand une appli sert d'accueil. */
const ownCockpit = new URLSearchParams(location.search).has('cockpit');

/** Relit l'état de la connexion, et applique les choix de l'utilisateur (langue, thème, fuseau). */
async function loadAuth() {
  const auth = await api<AuthState>('GET', '/api/auth/state');
  useApp.setState({ auth, connected: true });
  setTimezone(auth.timezone);
  if (auth.user) {
    if (auth.user.lang) setLang(auth.user.lang);
    if (auth.user.theme) setTheme(auth.user.theme);
  }
}

const message = (e: unknown) => t((e as Error).message);

/** Garde un choix de l'utilisateur sur le serveur. */
async function savePrefs(prefs: { lang?: Lang; theme?: ThemePref }) {
  try {
    const user = await api<PublicUser>('PUT', '/api/me/prefs', prefs);
    const a = useApp.getState().auth;
    if (a) useApp.setState({ auth: { ...a, user } });
  } catch (e) {
    toast(message(e), 'error');
  }
}

/** L'écart entre l'horloge du serveur et celle du navigateur (ms), mesuré à chaque battement. */
let serverOffset = 0;
const serverNow = () => Date.now() + serverOffset;

/** Pose les révisions reçues. Celles des accès ou du serveur changent : la personne connectée,
 *  le nom et le fuseau du serveur (en haut) sont relus, sans recharger la page. */
function setRevs(revs: Record<string, number>) {
  const before = useApp.getState().revs;
  const changed = Object.keys(revs).some((k) => revs[k] !== before[k]);
  if (!changed) return;
  const next = { ...before, ...revs };
  useApp.setState({ revs: next, accessRev: next.access ?? 0 });
  const moved = (d: string) => before[d] !== undefined && before[d] !== next[d];
  if (moved('access') || moved('server') || moved('users')) void loadAuth().catch(() => {});
}

/** Ce qu'il faut relancer (le bandeau), relu quand le serveur le dit. */
async function readRestart() {
  try {
    const h = await api<{ restart?: Restart }>('GET', '/api/health');
    useApp.setState({ restart: h.restart ?? null });
  } catch {
    /* le battement réessaiera */
  }
}

/** Le temps réel : `/api/events` pousse chaque révision changée (le battement reste en secours). */
function useEvents(signedIn: boolean) {
  useEffect(() => {
    if (!signedIn || typeof EventSource === 'undefined') return;
    // L'onglet tient sa présence tant que ce flux est ouvert.
    const es = new EventSource(`/api/events?tab=${encodeURIComponent(TAB)}`, { withCredentials: true });
    es.addEventListener('revs', (e) => {
      try {
        const v = JSON.parse((e as MessageEvent).data) as { revs: Record<string, number>; restart?: Restart };
        setRevs(v.revs);
        useApp.setState({ restart: v.restart ?? null });
      } catch {
        /* message illisible */
      }
    });
    es.onmessage = (e) => {
      try {
        const v = JSON.parse(e.data) as { domain: string; rev: number };
        setRevs({ [v.domain]: v.rev });
        if (v.domain === 'restart') void readRestart();
      } catch {
        /* message illisible */
      }
    };
    return () => es.close();
  }, [signedIn]);
}

/** La liaison : /api/health toutes les 5 s (2 s quand l'écran est bloqué). Une mise à jour ou un
 *  redémarrage en cours, ou deux appels sans réponse : l'écran se bloque ; le Core revenu, la page
 *  se recharge. */
function useHeartbeat() {
  useEffect(() => {
    let fails = 0;
    let timer = 0;
    let stop = false;
    // Un battement à la fois : bloqué pendant l'un d'eux, c'est lui qui programme le suivant.
    let busy = false;
    const beat = async () => {
      busy = true;
      const down = useApp.getState().down;
      try {
        // Un serveur figé ne répond pas sans échouer : 4 s au plus.
        const t0 = Date.now();
        const res = await fetch('/api/health', { credentials: 'same-origin', signal: AbortSignal.timeout(4000) });
        if (!res.ok) throw new Error(res.statusText);
        const h = (await res.json()) as { updating?: boolean; restarting?: boolean; safeMode?: boolean; unavailable?: Unavailable[]; now?: number; revs?: Record<string, number>; restart?: Restart };
        // Les révisions (en secours du flux /api/events) : une page relit ce qui a changé.
        if (h.revs) setRevs(h.revs);
        useApp.setState({ restart: h.restart ?? null });
        // L'écart avec l'horloge du serveur (l'aller-retour compté pour moitié).
        if (h.now) serverOffset = h.now - (t0 + Date.now()) / 2;
        useApp.setState({ unavailable: h.unavailable ?? [], safeMode: !!h.safeMode });
        fails = 0;
        if (h.updating) useApp.setState({ down: 'update', connected: true });
        else if (h.restarting) useApp.setState({ down: down === 'update' ? 'update' : 'restart', connected: true });
        else if (down === 'moved' ? movedLost : down && (down === 'lost' || sawDown)) {
          // L'adresse a changé : l'écran garde son lien tant que l'ancienne adresse répond ; seule
          // l'ancienne adresse revenue après une coupure (changement non confirmé) recharge la page.
          location.reload();
          return;
        } else useApp.setState({ connected: true });
        if (useApp.getState().down) sawDown = true;
      } catch {
        fails++;
        if (down === 'moved') movedLost = true;
        if (down || fails >= 2) {
          sawDown = true;
          useApp.setState({ down: down === 'update' || down === 'restart' || down === 'moved' ? down : 'lost', connected: false });
        }
      }
      busy = false;
      if (!stop) timer = window.setTimeout(() => void beat(), useApp.getState().down || fails > 0 ? 2000 : 5000);
    };
    // Le Core a dit (ou on lui a demandé) qu'il allait redémarrer : vu une fois bloqué, son retour
    // sans mise à jour ni redémarrage recharge la page.
    let sawDown = false;
    // Adresse changée (`moved`) : l'ancienne adresse a cessé de répondre au moins une fois.
    let movedLost = false;
    const unsub = useApp.subscribe((s, prev) => {
      if (s.down && !prev.down && !busy) {
        window.clearTimeout(timer);
        timer = window.setTimeout(() => void beat(), 2000);
      }
    });
    timer = window.setTimeout(() => void beat(), 300);
    return () => {
      stop = true;
      unsub();
      window.clearTimeout(timer);
    };
  }, []);
}

/** Ce qui ne marche pas faute d'une bibliothèque : le Core tourne sans, on dit ce qui manque. */
interface GaugeData {
  cpu: number | null;
  mem: number | null;
  gpu: number | null;
  rx: number;
  tx: number;
  cap: number;
  problems: number;
}

/** Les jauges de la barre du haut (administrateurs) : CPU, RAM, GPU s'il y en a un, débit média ; la cloche des alertes. */
function Gauges() {
  useLang((s) => s.lang);
  const [g, setG] = useState<GaugeData | null>(null);
  useRepeat('gauges', 2000, async (alive) => {
    const v = await api<GaugeData>('GET', '/api/health/gauges');
    if (alive()) setG(v);
  });
  if (!g) return null;
  const gb = (v: number) => formatNumber(v / 1e9, v < 1e10 ? 2 : 1);
  const bw = g.cap > 0 ? (Math.max(g.rx, g.tx) * 100) / g.cap : null;
  const one = (label: string, pct: number | null, text: string, title?: string) => {
    const p = Math.max(0, Math.min(100, pct ?? 0));
    return (
      <span className="core-gauge" title={title}>
        <span className="core-gauge-l">{label}</span>
        <span className={`core-gauge-bar${p >= 90 ? ' bad' : p >= 70 ? ' warn' : ''}`}>
          <i style={{ width: `${p}%` }} />
        </span>
        <span className="core-gauge-v">{text}</span>
      </span>
    );
  };
  const pct = (v: number | null) => (v == null ? '—' : `${Math.round(v)}%`);
  return (
    <>
      <button type="button" className="core-gauges" onClick={() => navigate('/reglages/serveur')}>
        {one('CPU', g.cpu, pct(g.cpu))}
        {one('RAM', g.mem, pct(g.mem))}
        {g.gpu != null && one('GPU', g.gpu, pct(g.gpu))}
        {one(t('Network'), bw, `↓${gb(g.rx)} ↑${gb(g.tx)} Gb/s`, `${t('Media throughput')} (Gb/s)`)}
      </button>
      <AlertBell problems={g.problems} />
    </>
  );
}

interface ActiveAlert {
  key: string;
  level: 'error' | 'warn';
  since: number;
  text: string;
}

/** La cloche : les alertes en cours, chacune menant au réglage en cause ; « Tout voir » : Alertes. */
function AlertBell({ problems }: { problems: number }) {
  const [open, setOpen] = useState(false);
  const [list, setList] = useState<ActiveAlert[] | null>(null);
  useEffect(() => {
    if (!open) return;
    let alive = true;
    const read = () =>
      api<{ active: ActiveAlert[] }>('GET', '/api/health/alerts')
        .then((r) => alive && setList(r.active))
        .catch(() => {});
    void read();
    const id = setInterval(read, 5000);
    const away = (e: Event) => {
      const el = e.target as HTMLElement;
      if (!el.closest('.core-bellp') && !el.closest('.core-bell')) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', esc);
    return () => {
      alive = false;
      clearInterval(id);
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('keydown', esc);
    };
  }, [open]);
  const go = (to: string) => {
    setOpen(false);
    navigate(to);
  };
  return (
    <>
      <button type="button" className={`st-help core-bell${open ? ' on' : ''}`} data-tip={t('Ongoing alerts')} aria-label={t('Ongoing alerts')} aria-expanded={open} onClick={() => setOpen(!open)}>
        <Bell size={17} />
        {problems > 0 && <span className="core-bell-dot" />}
      </button>
      {open && (
        <div className="core-bellp" role="dialog" aria-label={t('Ongoing alerts')}>
          <header>
            <span>{t('Ongoing alerts')}</span>
            {list && list.length > 0 && <span className="st-badge">{list.length}</span>}
            <span className="st-spacer" />
            <button type="button" className="st-btn ghost small" onClick={() => go('/reglages/journal/alertes')}>
              {t('See all')}
            </button>
          </header>
          {list && list.length === 0 && <div className="core-bellp-none">{t('Nothing to report')}</div>}
          {list?.map((a) => {
            const to = alertLink(a.key);
            return (
              <div key={a.key} className={`core-bellp-a${to ? ' click' : ''}`} role={to ? 'link' : undefined} tabIndex={to ? 0 : undefined} onClick={() => to && go(to)} onKeyDown={(e) => e.key === 'Enter' && to && go(to)}>
                <span className={`st-dot ${a.level === 'error' ? 'bad' : 'warn'}`} />
                <span className="core-bellp-t">
                  <b>{a.text}</b>
                  <small>{formatTime(a.since)}</small>
                </span>
                {to && (
                  <span className="st-btn small">
                    {t('Adjust')} <ArrowRight size={13} />
                  </span>
                )}
              </div>
            );
          })}
        </div>
      )}
    </>
  );
}

function Degraded() {
  useLang((s) => s.lang);
  const { unavailable, safeMode } = useApp();
  if (!unavailable.length && !safeMode) return null;
  const what: Record<string, string> = {
    mxl: t('MXL does not load: the pictures are not shared with the apps, and the network streams and the SDI outputs written by the apps are not available.'),
    mtl: t('MTL does not load: the ST 2110 flows are neither received nor sent by the Core.'),
    ffmpeg: t('ffmpeg is missing: the network streams (SRT, RTMP, HLS…) are not available.'),
  };
  return (
    <div className="core-degraded">
      {safeMode && (
        <div className="core-degraded-line">
          <strong>{t('Safe mode: the Core stopped several times at start, so it runs without MXL and MTL.')}</strong>
          <button
            type="button"
            className="st-btn small"
            onClick={() => void api('POST', '/api/server/restart').then(() => expectRestart('restart'), (e) => toast(message(e), 'error'))}
          >
            {t('Restart normally')}
          </button>
        </div>
      )}
      {unavailable.map((u) => (
        <div key={u.lib} className="core-degraded-line">
          <span>{what[u.features] ?? `${u.lib}: ${t('not available')}`}</span>
          <span className="st-muted st-mono">{u.why}</span>
        </div>
      ))}
    </div>
  );
}

/** Un réglage attend un redémarrage (du Core, ou d'applis) : dit jusqu'à ce qu'il soit fait. */
function RestartNeeded({ names }: { names: Record<string, string> }) {
  useLang((s) => s.lang);
  const restart = useApp((s) => s.restart);
  const [busy, setBusy] = useState(false);
  if (!restart) return null;
  const core = restart === 'core';
  const go = async () => {
    setBusy(true);
    try {
      if (core) {
        await api('POST', '/api/server/restart');
        expectRestart('restart');
      } else {
        for (const id of restart) await api('POST', `/api/apps/${encodeURIComponent(id)}/restart`);
        await readRestart();
      }
    } catch (e) {
      toast(message(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="core-degraded">
      <div className="core-degraded-line">
        <strong>{core ? t('Restart the Core to apply the changes.') : t('Restart to apply the changes: {apps}', { apps: restart.map((id) => names[id] ?? id).join(', ') })}</strong>
        <button type="button" className="st-btn small" disabled={busy} onClick={() => void go()}>
          {busy ? <LoaderCircle size={14} className="st-spin" /> : <RotateCw size={14} />} {busy ? t('Restarting…') : t('Restart')}
        </button>
      </div>
    </div>
  );
}

/** L'écran bloqué : mise à jour, redémarrage, ou serveur injoignable. */
function DownOverlay() {
  useLang((s) => s.lang);
  const down = useApp((s) => s.down);
  const [since, setSince] = useState(0);
  useEffect(() => {
    if (!down) return;
    const start = Date.now();
    setSince(0);
    const id = setInterval(() => setSince(Math.floor((Date.now() - start) / 1000)), 1000);
    return () => clearInterval(id);
  }, [down]);
  if (!down) return null;
  const Icon = down === 'update' ? CloudDownload : down === 'restart' ? RotateCw : Unplug;
  const title =
    down === 'update'
      ? t('The server is being updated')
      : down === 'restart'
        ? t('The server is restarting')
        : down === 'moved'
          ? t('The address of the server changes')
          : t('The server does not answer');
  const text =
    down === 'moved'
      ? t('Open the new address and confirm the change within 2 minutes; otherwise the previous address comes back and this page reloads by itself.')
      : down === 'lost'
        ? t('Trying again every 2 seconds. This page reloads by itself as soon as the server answers.')
        : t('Please wait: the Core restarts. This page reloads by itself as soon as it answers.');
  const elapsed = `${Math.floor(since / 60)}:${String(since % 60).padStart(2, '0')}`;
  return (
    <div className="core-down" role="alertdialog" aria-modal="true" aria-label={title}>
      <div className={`core-down-box ${down}`}>
        <span className="core-down-icon">
          <Icon size={26} />
        </span>
        <h2>{title}</h2>
        <p>{text}</p>
        {down === 'moved' && movedUrl && (
          <p>
            <a className="st-btn primary" href={movedUrl}>
              {movedUrl}
            </a>
          </p>
        )}
        <p className="core-down-wait">
          <LoaderCircle size={15} className="st-spin" /> {t('For {time}', { time: elapsed })}
        </p>
      </div>
    </div>
  );
}

/** Le cockpit, relu toutes les 15 s ; la page n'est redessinée que s'il a changé. */
function useCockpit(signedIn: boolean) {
  const [data, setData] = useState<(CockpitData & { home?: string | null }) | null>(null);
  const last = useRef('');
  // Relu quand les accès ou les applis changent (aussitôt), et toutes les 15 s (leur état).
  const rev = useApp((s) => `${s.revs.access ?? 0}-${s.revs.apps ?? 0}-${s.revs.servers ?? 0}`);
  useRepeat(signedIn && `cockpit-${rev}`, 15000, (alive) =>
    api<CockpitWire>('GET', '/api/cockpit')
      .then((w) => {
        const text = JSON.stringify(w);
        if (!alive() || text === last.current) return;
        last.current = text;
        setData({ ...w, apps: w.apps.map((a) => ({ id: a.id, name: plainName(a.name), icon: appIcon(a.icon) })) });
      })
      .catch((e) => alive() && pollError(e)),
  );
  return data;
}

const open = (i: CockpitInstance) => openAppTab(i.url, instanceKey(i));

/** Les réglages d'un serveur : ceux-ci ici, ceux d'un membre dans son propre onglet. */
function openServer(data: CockpitData, id: string) {
  const s = data.servers.find((x) => x.id === id) as (CockpitData['servers'][number] & { url?: string }) | undefined;
  if (!s || s.master) navigate('/reglages/serveur');
  else if (s.url) window.open(`${s.url.replace(/\/$/, '')}/reglages/serveur`, `strata-settings-${id}`);
}

/** `?next=` : où aller une fois connecté (le serveur vérifie aussi celui du SSO). */
const nextParam = new URLSearchParams(location.search).get('next');

/**
 * Où revenir après la connexion : une page du cockpit, ou une appli de ce serveur (le relais y
 * envoie quand on ouvre une appli sans être connecté). Autre chose : nulle part.
 */
function returnTo(): { local: string } | { app: string } | null {
  if (!nextParam) return null;
  try {
    const u = new URL(nextParam, location.origin);
    if (u.origin === location.origin) return { local: u.pathname + u.search };
    // Une appli : un sous-domaine du cockpit, ou la même adresse sur un autre port (accès par
    // adresse IP, sans DNS).
    const ours = (u.hostname.endsWith(`.${location.hostname}`) && !u.hostname.slice(0, -location.hostname.length - 1).includes('.')) || (u.hostname === location.hostname && u.port !== location.port);
    if (ours && (u.protocol === 'https:' || u.protocol === 'http:') && !u.username && !u.password) return { app: u.href };
  } catch {
    /* adresse illisible */
  }
  return null;
}

function App() {
  useLang((s) => s.lang);
  const theme = useTheme((s) => s.theme);
  const auth = useApp((s) => s.auth);
  const path = useRoute((s) => s.path);
  const user = auth?.user ?? null;
  const data = useCockpit(!!user);
  useHeartbeat();
  useEvents(!!user);
  usePresenceBeat(!!user, path);
  const [back, setBack] = useState(returnTo);
  // Connecté avec un `?next=` : vers l'appli (cet onglet devient le sien) ou la page demandée.
  useEffect(() => {
    if (!user || !back) return;
    if ('app' in back) {
      location.replace(back.app);
      return;
    }
    // Une adresse du serveur (le maître qui connecte un membre) : chargée telle quelle.
    if (back.local.startsWith('/api/')) {
      location.replace(back.local);
      return;
    }
    setBack(null);
    history.replaceState(null, '', location.pathname);
    navigate(back.local, true);
  }, [user, back]);
  // Les réglages : administrateurs seulement ; toute autre adresse revient au cockpit.
  useEffect(() => {
    if (!user || back) return;
    if (user.admin && path === '/reglages') navigate('/reglages/serveur', true);
    else if (path !== '/' && !(user.admin && path.startsWith('/reglages/'))) navigate('/', true);
  }, [user, path, back]);

  // Membre d'un cockpit : le cockpit est celui du maître, la connexion aussi (sauf `?local=1`, ou
  // un maître qui ne répond pas : les comptes locaux de secours).
  const cluster = auth?.cluster;
  const viaMaster = !!cluster?.masterUp && !new URLSearchParams(location.search).has('local');
  useEffect(() => {
    if (!cluster || !viaMaster) return;
    if (!user && !auth?.needsSetup) location.replace(`/api/cluster/login?next=${encodeURIComponent(back && 'app' in back ? back.app : location.pathname)}`);
    else if (user && path === '/' && !back) location.replace(cluster.masterUrl);
  }, [cluster, viaMaster, user, path, back, auth?.needsSetup]);

  // L'accueil du serveur est une appli (Dashboard) : la page du Core y mène, connecté ou non.
  const home = ownCockpit || cluster || nextParam || path !== '/' ? null : user ? data?.home : auth?.home;
  useEffect(() => {
    if (home) location.replace(home);
  }, [home]);

  if (!auth) return null;
  if (home) return null;
  if (user && back && 'app' in back) return null;
  if (cluster && viaMaster && (!user || path === '/')) return null;
  if (!user)
    return (
      <Login
        module="Core"
        serverName={auth.serverName}
        setup={auth.needsSetup}
        sso={cluster ? cluster.masterName : auth.sso}
        ssoHref={
          cluster
            ? `/api/cluster/login?next=${encodeURIComponent(back && 'app' in back ? back.app : location.pathname)}`
            : `/api/auth/sso/start?next=${encodeURIComponent(back && 'app' in back ? back.app : location.pathname)}`
        }
        cliHint="sudo strata-core user add admin"
        onLogin={async (username, password) => {
          await api('POST', '/api/auth/login', { username, password });
          await loadAuth();
        }}
        onSetup={async (username, password, displayName) => {
          await api('POST', '/api/auth/setup', { username, password, displayName });
          await loadAuth();
        }}
      />
    );

  const empty: CockpitData = { apps: [], servers: [], instances: [], admin: user.admin };
  const inSettings = user.admin && path.startsWith('/reglages/');
  const dark = theme === 'dark' || (theme === 'system' && matchMedia('(prefers-color-scheme: dark)').matches);
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        start={
          <>
            <NavToggle />
            <Launcher data={data ?? empty} onOpen={open} onCockpit={() => navigate('/')} />
          </>
        }
        end={
          <>
            {user.admin && <PendingButtons apps={Object.fromEntries((data?.apps ?? []).map((a) => [a.id, a.name]))} />}
            {user.admin && <Gauges />}
            <ServerClock name={auth.serverName} now={serverNow} tz={auth.timezone} title={t('Server time')} />
            <button
              type="button"
              className="st-help core-hide-sm"
              data-tip={t('Theme')}
              aria-label={t('Theme')}
              onClick={() => {
                const next = dark ? 'light' : 'dark';
                setTheme(next);
                void savePrefs({ theme: next });
              }}
            >
              {dark ? <Sun size={17} /> : <Moon size={17} />}
            </button>
            <Presence path={path} apps={Object.fromEntries((data?.apps ?? []).map((a) => [a.id, a.name]))} />
            {user.admin && (
              <button type="button" className={`st-help ${inSettings ? 'on' : ''}`} data-tip={t('Server settings')} aria-label={t('Server settings')} onClick={() => navigate(inSettings ? '/' : '/reglages/serveur')}>
                <SettingsIcon size={17} />
              </button>
            )}
            <UserMenu
              name={user.displayName}
              role={user.admin ? t('Server administrator') : user.groupNames.join(' · ') || t('User')}
              named
              onLang={(lang) => void savePrefs({ lang })}
              onTheme={(theme) => void savePrefs({ theme })}
              onSignOut={() => void api('POST', '/api/auth/logout').finally(() => void loadAuth())}
            />
          </>
        }
      />
      {user.admin && <Degraded />}
      {user.admin && <RestartNeeded names={Object.fromEntries((data?.apps ?? []).map((a) => [a.id, a.name]))} />}
      <div className="st-content">
        {inSettings ? (
          <Suspense fallback={null}>
            <Settings path={path.slice('/reglages/'.length)} />
          </Suspense>
        ) : (
          data && <Cockpit data={data} onOpen={open} onServer={user.admin ? (id) => openServer(data, id) : undefined} />
        )}
      </div>
      <ContextMenuHost />
      <DialogHost />
      <Toasts />
    </div>
  );
}

// Une appli renvoie ici pour se déconnecter (`<cockpit>?logout=1`) : la session se ferme.
async function start() {
  const url = new URL(location.href);
  if (url.searchParams.get('logout') === '1') {
    url.searchParams.delete('logout');
    history.replaceState(null, '', url.pathname + url.search + url.hash);
    await api('POST', '/api/auth/logout').catch(() => {});
  }
  await loadAuth();
}

start().catch((e) => {
  useApp.setState({ auth: { needsSetup: false, user: null, serverName: '', timezone: 'Europe/Paris', version: '', sso: null, localAccounts: 'all' }, connected: false });
  if (e instanceof ApiError) toast(message(e), 'error');
});

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
    <DownOverlay />
  </StrictMode>,
);
