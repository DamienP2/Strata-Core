// Les réglages que les pages du Core changent en attente (store.ts) : pour chacun, comment lire son
// document sur le serveur (la base des changements et des conflits) et comment l'écrire. L'ordre
// d'enregistrement suit `order` : ce dont un autre dépend passe d'abord (les flux avant le libellé
// de leur source, les groupes avant les comptes).
import { setTimezone, t, toast } from '@strata/ui';
import { api, movedTo, revOf } from '../api';
import { friendly } from '../errors';
import { refreshSources } from '../settings/SourceIdentity';
import { loadHw } from '../settings/hardware/store';
import { readStations, writeStations, type Snap } from '../settings/stations/data';
import type { StationsDoc } from '../settings/stations/model';
import { nameOf as studioName, readStudios, writeStudios, type Snap as StudiosSnap } from '../settings/studios/data';
import type { StudiosDoc } from '../settings/studios/model';
import { readGroupRights, writeGroupRights, type GroupRights } from '../settings/groupRights';
import { linesOf, type Line } from './describe';
import type { Edit } from '../edits';
import { gateDoc, type GatesView } from '../settings/gateDoc';

const sources = () => void refreshSources();
import { same } from '../edits';

type Doc = Record<string, unknown>;

export interface Read {
  doc: Doc;
  /** La révision lue, renvoyée en écrivant (le serveur refuse si un autre a écrit entre-temps). */
  rev?: number | string;
  /** Ce que l'écriture doit savoir en plus (un compte de l'annuaire…). */
  ctx?: unknown;
}

export interface KindDef {
  order: number;
  read: (key: string) => Promise<Read>;
  write: (key: string, doc: Doc, read: Read) => Promise<unknown>;
  /** Supprimer l'objet (un changement `$delete`). */
  remove?: (key: string) => Promise<unknown>;
  /** Après l'écriture (l'heure de l'interface, une nouvelle adresse). */
  after?: (doc: Doc) => void;
  /** Ses lignes dans le récapitulatif, quand celles d'un document ordinaire ne disent rien. */
  lines?: (edits: Edit[], docs: unknown[], tr: (s: string) => string) => Line[];
}

const enc = encodeURIComponent;
const pick = (v: Doc, keys: string[]): Doc => Object.fromEntries(keys.map((k) => [k, v[k]]));

/** Un document lu tel quel à `path` (ou sous `at`), écrit à `put` (`wrap` : sous cette clé). */
function doc(path: string, opts: { at?: string; put?: string; method?: string; wrap?: string; rev?: string; order: number }): KindDef {
  return {
    order: opts.order,
    read: async () => {
      const v = await api<Doc>('GET', path);
      return { doc: (opts.at ? v[opts.at] : v) as Doc, rev: revOf(opts.rev ?? path) };
    },
    write: (_k, d, r) => api(opts.method ?? 'PUT', opts.put ?? path, opts.wrap ? { [opts.wrap]: d } : d, { rev: typeof r.rev === 'number' ? r.rev : undefined }),
  };
}

const gone = (): never => {
  throw new Error('it no longer exists');
};

/** Une liste lue à `path` (sous `at`), l'objet `key` (par son `id`). */
async function one(path: string, at: string, key: string): Promise<{ v: Doc; rev?: number }> {
  const r = await api<Doc>('GET', path);
  const v = (r[at] as Doc[]).find((x) => x.id === key);
  if (!v) throw new Error('it no longer exists');
  return { v, rev: revOf(path) };
}

export const KINDS: Record<string, KindDef> = {
  // Le matériel : cartes, réseau, flux ST 2110 et NDI, horloge (un seul document).
  hardware: {
    order: 10,
    // Relu aussitôt : les pages montrent ce qui vient d'être écrit.
    after: () => {
      sources();
      void loadHw();
    },
    read: async () => {
      const s = await api<{ config: Doc; revision?: string }>('GET', '/api/hardware');
      return { doc: s.config, rev: s.revision };
    },
    write: async (_k, d, r) => {
      const saved = await api<{ clockApplied?: { ok: boolean; message?: string | null }[] | null }>('PUT', `/api/hardware${r.rev ? `?rev=${enc(String(r.rev))}` : ''}`, d);
      const failed = saved.clockApplied?.find((s) => !s.ok);
      if (failed) toast(t('The server time could not be set up: {why}', { why: friendly(failed.message ?? '') }), 'error');
    },
  },
  // Les flux réseau (sources et destinations IP, YouTube).
  streams: {
    order: 11,
    after: sources,
    read: async () => ({ doc: cleanStreams(await api<Doc>('GET', '/api/streams')), rev: revOf('/api/streams') }),
    write: (_k, d) => api('PUT', '/api/streams', cleanStreams(d)),
  },
  // Les mires.
  patterns: {
    order: 12,
    after: sources,
    read: async () => {
      const v = await api<{ generators: Doc[] }>('GET', '/api/patterns');
      return { doc: { generators: v.generators.map(({ status: _s, source: _f, ...g }) => g) } };
    },
    write: (_k, d) => api('PUT', '/api/patterns', d),
  },
  // Une source reçue sans réglage à elle (NDI) : supprimée, elle n'est plus reçue et perd son libellé
  // et son logo (un changement `$delete`).
  source: {
    order: 19,
    read: async (key) => {
      const r = await api<{ sources: { key: string; enabled: boolean }[] }>('GET', '/api/sources?all=1');
      return { doc: { enabled: !!r.sources.find((x) => x.key === key)?.enabled } };
    },
    write: async () => undefined,
    remove: async (key) => {
      await api('PUT', '/api/sources/enabled', { key, enabled: false });
      await api('PUT', '/api/sources/meta', { key, label: '', logo: '' });
      sources();
    },
  },
  // Le libellé et le logo d'une source (après ses flux : une source nouvelle existe alors).
  'source.meta': {
    order: 20,
    after: sources,
    read: async (key) => {
      const r = await api<{ sources: { key: string; label: string; name: string; logo?: string }[] }>('GET', '/api/sources?all=1');
      const s = r.sources.find((x) => x.key === key);
      return { doc: { label: s && s.label !== s.name ? s.label : '', logo: s?.logo ?? '' } };
    },
    write: (key, d) => api('PUT', '/api/sources/meta', { key, label: String(d.label ?? '').trim(), logo: d.logo ?? '' }),
  },
  // Ses limites (décodage, taille, cadence, NDI réduit).
  'source.limits': {
    order: 21,
    after: sources,
    read: async (key) => {
      const r = await api<{ sources: { key: string; limits: Doc }[] }>('GET', '/api/sources/usage');
      return { doc: { decode: '', threads: 0, maxHeight: 0, maxFps: 0, bandwidth: '', ...(r.sources.find((x) => x.key === key)?.limits ?? {}) } };
    },
    write: (key, d) => api('PUT', '/api/sources/limits', { key, limits: d }),
  },
  // Les personnes : un groupe (nom, groupes de l'annuaire, membres), puis un compte.
  group: {
    order: 30,
    read: async (key) => {
      const g = await one('/api/groups', 'groups', key);
      const users = await api<{ users: { id: string; groups: string[] }[] }>('GET', '/api/users');
      return { doc: { name: g.v.name, directory: g.v.directory, members: users.users.filter((u) => u.groups.includes(key)).map((u) => u.id).sort() }, rev: g.rev };
    },
    write: async (key, d, r) => {
      const was = r.doc;
      if (d.name !== was.name || !same(d.directory, was.directory)) await api('PATCH', `/api/groups/${enc(key)}`, { name: String(d.name).trim(), directory: d.directory }, { rev: r.rev as number });
      const now = (d.members as string[]) ?? [];
      const before = (was.members as string[]) ?? [];
      const add = now.filter((x) => !before.includes(x));
      const remove = before.filter((x) => !now.includes(x));
      if (add.length || remove.length) await api('PUT', `/api/groups/${enc(key)}/members`, { add, remove });
    },
    remove: (key) => api('DELETE', `/api/groups/${enc(key)}`),
  },
  // Ce qu'un groupe peut faire dans chaque plugin : l'accès et les droits (après le groupe lui-même).
  'group.rights': {
    order: 30.5,
    read: async (key) => ({ doc: (await readGroupRights(key)) as unknown as Doc }),
    write: (key, d, r) => writeGroupRights(key, d as unknown as GroupRights, r.doc as unknown as GroupRights),
  },
  user: {
    order: 31,
    read: async (key) => {
      const u = await one('/api/users', 'users', key);
      return { doc: { displayName: u.v.displayName, admin: u.v.admin, disabled: u.v.disabled, groups: [...(u.v.groups as string[])].sort() }, rev: u.rev, ctx: { sso: u.v.sso } };
    },
    // Les groupes d'un compte de l'annuaire viennent de l'annuaire, à chaque connexion.
    write: (key, d, r) => api('PATCH', `/api/users/${enc(key)}`, (r.ctx as { sso: boolean }).sso ? pick(d, ['displayName', 'admin', 'disabled']) : d, { rev: r.rev as number }),
    remove: (key) => api('DELETE', `/api/users/${enc(key)}`),
  },
  directory: doc('/api/sso', { at: 'sso', order: 32 }),
  profile: {
    order: 40,
    read: async (key) => {
      const p = await one('/api/profiles', 'profiles', key);
      return { doc: p.v, rev: p.rev };
    },
    write: (key, d, r) => api('PUT', `/api/profiles/${enc(key)}`, d, { rev: r.rev as number }),
    remove: (key) => api('DELETE', `/api/profiles/${enc(key)}`),
  },
  // Les GPU : la répartition, le rôle de chaque carte, la file d'attente.
  gpu: {
    order: 50,
    read: async () => ({ doc: gpuDoc(await api<Doc>('GET', '/api/hardware/gpus')) }),
    write: (_k, d, r) => {
      const was = (r.doc.roles ?? {}) as Doc;
      const roles = Object.fromEntries(Object.entries((d.roles ?? {}) as Doc).filter(([k, v]) => v !== was[k]));
      return api('PUT', '/api/hardware/gpus/settings', { mode: d.mode, reserve: d.reserve, perCard: d.perCard, roles });
    },
  },
  disks: doc('/api/disks', { at: 'storage', put: '/api/disks/spaces', wrap: 'storage', order: 51 }),
  'backups.copy': doc('/api/backups', { at: 'copy', put: '/api/backups/copy', order: 52 }),
  alerts: doc('/api/health/alerts', { at: 'settings', order: 60 }),
  snmp: doc('/api/health/snmp', { at: 'settings', order: 61 }),
  // MOS : l'appareil du Core et, pour chaque plugin, son mode et son appareil dédié.
  mos: {
    order: 62,
    read: async () => {
      const v = await api<{ settings: Doc; apps: { id: string; mode: string; settings: Doc }[] }>('GET', '/api/mos');
      return { doc: { settings: v.settings, apps: Object.fromEntries(v.apps.map((a) => [a.id, { mode: a.mode, settings: a.settings }])) } };
    },
    write: async (_k, d, r) => {
      const was = (r.doc.apps ?? {}) as Doc;
      const apps = Object.fromEntries(Object.entries((d.apps ?? {}) as Doc).filter(([id, a]) => !same(a, was[id])));
      const v = await api<{ status: { error?: string | null }; apps: { status: { error?: string | null } }[] }>('PUT', '/api/mos', { settings: d.settings, apps });
      const e = v.status.error ?? v.apps.find((a) => a.status.error)?.status.error;
      if (e) throw new Error(e);
    },
  },
  // Les serveurs de fichiers d'un plugin (Réglages › le plugin › Fichiers) : où il lit, où il envoie.
  'app.files': {
    order: 62,
    read: async (key) => {
      const v = await api<{ conf: { sends: string[]; reads?: string[] } }>('GET', `/api/apps/${enc(key)}/conf`);
      return { doc: { reads: [...(v.conf.reads ?? v.conf.sends)].sort(), sends: [...v.conf.sends].sort() }, rev: revOf(`/api/apps/${enc(key)}/conf`), ctx: v.conf };
    },
    write: (key, d, r) => api('PUT', `/api/apps/${enc(key)}/conf`, { ...(r.ctx as Doc), reads: d.reads, sends: d.sends }, { rev: typeof r.rev === 'number' ? r.rev : undefined }),
  },
  // Les réglages propres d'un plugin montrés dans une page du Core (MOS : `place`), clé → valeur.
  'app.values': {
    order: 63,
    read: async (key) => ({ doc: appValues(await api<AppDoc>('GET', `/api/apps/${enc(key)}/settings`)) }),
    write: (key, d, r) => api('PUT', `/api/apps/${enc(key)}/settings`, { values: Object.fromEntries(Object.entries(d).filter(([k, v]) => !same(v, r.doc[k]))) }),
  },
  // Les postes, leurs régies et leurs accès (settings/stations).
  stations: {
    order: 64,
    read: async () => {
      const { doc, ctx } = await readStations();
      return { doc: doc as unknown as Doc, ctx };
    },
    write: (_k, d, r) => writeStations(d as unknown as StationsDoc, r.doc as unknown as StationsDoc, r.ctx as Snap),
  },
  // Un relais de la DMZ (settings/Gate).
  gate: {
    order: 9,
    read: async (key) => ({ doc: gateDoc((await api<GatesView>('GET', '/api/gates')).gates.find((g) => g.id === key) ?? gone()) as unknown as Doc }),
    write: (key, d) => api('PUT', `/api/gates/${enc(key)}`, d),
  },
  // Les studios (settings/studios) : leurs caméras, leurs appareils ; les liens du Routage ensuite.
  studios: {
    order: 63,
    read: async () => {
      const { doc, ctx } = await readStudios();
      return { doc: doc as unknown as Doc, ctx };
    },
    write: (_k, d, r) => writeStudios(d as unknown as StudiosDoc, r.doc as unknown as StudiosDoc, r.ctx as StudiosSnap),
    after: sources,
    // Une source, une sortie, un poste : leur nom, pas leur clé.
    lines: (edits, docs, tr) =>
      linesOf(
        edits.map((e) => {
          const last = e.path[e.path.length - 1];
          const secret = last === 'password' || last === 'key';
          const said = (v: unknown) => (secret ? v && '••••••' : studioName(v));
          const path = e.path.map((x) => (typeof x === 'string' && /^[di]:/.test(x) ? { id: String(studioName(x)) } : x));
          return { ...e, path, base: said(e.base), value: said(e.value) };
        }),
        docs,
        tr,
      ),
  },
  'updates.daily': {
    order: 70,
    read: async () => ({ doc: { daily: (await api<{ daily: boolean }>('GET', '/api/updates')).daily } }),
    write: (_k, d) => api('PUT', '/api/updates/settings', { daily: d.daily }),
  },
  'updates.schedule': {
    order: 71,
    read: async () => ({ doc: (await api<{ schedule: Doc }>('GET', '/api/updates/system')).schedule }),
    write: (_k, d) => api('PUT', '/api/updates/system/schedule', d),
  },
  'server.addresses': {
    order: 80,
    read: async () => {
      const v = await api<Doc>('GET', '/api/server');
      return { doc: pick(v, ['name', 'dnsName', 'timezone']), rev: revOf('/api/server') };
    },
    write: (_k, d, r) => api('PUT', '/api/server', d, { rev: r.rev as number }),
    after: (d) => setTimezone(String(d.timezone)),
  },
  // Les adresses d'une interface (Système › Réseau) : après le reste, la liaison peut changer. Le
  // serveur les défait seul au bout de 2 min sans confirmation quand on le joint par elle.
  ip: {
    order: 98,
    read: async (key) => {
      const v = await api<{ interfaces: { name: string; mode: 'static' | 'dhcp'; addresses: string[]; gateway?: string | null; dns: string[]; mtu?: number | null }[] }>('GET', '/api/hardware/ip');
      const i = v.interfaces.find((x) => x.name === key);
      return { doc: i ? { mode: i.mode, addresses: i.addresses, gateway: i.gateway ?? '', dns: i.dns, mtu: i.mtu ?? null } : { mode: 'system', addresses: [], gateway: '', dns: [], mtu: null } };
    },
    write: async (key, d) => {
      const r = await api<{ guard: boolean; movedTo?: string | null }>('PUT', `/api/hardware/ip/${enc(key)}`, {
        mode: d.mode,
        addresses: d.addresses ?? [],
        gateway: String(d.gateway ?? '').trim() || null,
        dns: d.dns ?? [],
        mtu: d.mtu ?? null,
      });
      if (r.movedTo) movedTo(`${location.protocol}//${r.movedTo}${location.port ? `:${location.port}` : ''}/reglages/reseau`);
      else if (r.guard) toast(t('Applied: confirm it within 2 minutes, or the previous settings come back'));
    },
    after: () => void loadHw(),
  },
  // Le HTTPS en dernier : l'adresse de la page peut changer.
  'server.https': {
    order: 99,
    read: async () => {
      const v = await api<{ mode: string; port: number }>('GET', '/api/https');
      return { doc: { mode: v.mode, port: String(v.port) }, rev: revOf('/api/https') };
    },
    write: async (_k, d, r) => {
      const next = await api<{ mode: string; listening: { port?: number | null }; http?: number | null }>('PUT', '/api/https', { mode: d.mode, port: Number(d.port) }, { rev: r.rev as number });
      // Le HTTP renvoie maintenant vers le HTTPS : la page y va aussi (et l'inverse).
      const p = next.listening.port;
      if (p && location.protocol === 'http:' && !['localhost', '127.0.0.1'].includes(location.hostname)) {
        setTimeout(() => (location.href = `https://${location.hostname}${p === 443 ? '' : `:${p}`}${location.pathname}`), 300);
      } else if (!p && location.protocol === 'https:' && next.mode !== 'proxy' && next.http) {
        setTimeout(() => (location.href = `http://${location.hostname}${next.http === 80 ? '' : `:${next.http}`}${location.pathname}`), 300);
      }
    },
  },
};

export type GpuDoc = { mode: 'balance' | 'first'; reserve: number; perCard: number; roles: Record<string, string> };

/** Les réglages des GPU tels que la page les montre (un rôle par carte). */
export function gpuDoc(v: Doc): Doc {
  const gpus = (v.gpus as { pci: string; role: string }[] | undefined) ?? [];
  return { mode: v.mode, reserve: v.reserve, perCard: v.perCard, roles: Object.fromEntries(gpus.map((g) => [g.pci, g.role])) };
}

type AppDoc = { sections: { cards: { fields: { key: string; value: unknown; space?: string }[] }[] }[] };

/** Les valeurs des champs d'un document de réglages d'un plugin (clé → valeur). */
export function appValues(v: AppDoc): Doc {
  return Object.fromEntries(v.sections.flatMap((s) => (s.cards ?? []).flatMap((c) => c.fields.filter((f) => !f.space).map((f) => [f.key, f.value]))));
}

/** Les flux réseau tels qu'on les envoie (sans leur état). */
export function cleanStreams(v: Doc): Doc {
  type O = Record<string, unknown>;
  const ins = (v.inputs as O[]) ?? [];
  const outs = (v.outputs as O[]) ?? [];
  return {
    inputs: ins.map((x) => pick(x, ['id', 'name', 'url', 'enabled', 'format', 'relay', 'relayPort', 'opts', 'gate'])),
    // Ce qui l'alimente n'est pas là : le serveur le garde (`/api/destinations/feed`).
    outputs: outs.map((x) => pick(x, ['id', 'name', 'enabled', 'format', 'videoKbps', 'audioKbps', 'encoder', 'codec', 'url', 'key', 'opts', 'path', 'background'])),
    youtube: v.youtube ?? null,
  };
}
