// Exploitation › Postes : lire et écrire (le réglage `stations`, changes/kinds.ts). Les noms des régies
// vont aussi aux plugins qui en ont (un champ `sets` d'une section `newsroom/rooms` : une sortie par
// régie pour Sound, un conducteur pour Newsroom), ici et sur les serveurs reliés.
import { t } from '@strata/ui';
import { api } from '../../api';
import { plainName } from '../../icons';
import type { SettingsDoc } from '../AppSettings';
import type { Graph } from '../routing/model';
import { allFlows, allPorts, bodyOf, docOf, setsAfter, type AppLite, type StationsDoc, type StationsState } from './model';

export interface Snap {
  state: StationsState;
  apps: AppLite[];
  graph: Graph;
}

/** Les plugins de la page, par nom. */
export const appsOf = (l: AppLite[]): AppLite[] => l.map((a) => ({ ...a, name: plainName(a.name) })).sort((a, b) => a.name.localeCompare(b.name));

export function snapDoc(s: Snap) {
  return docOf(s.state, s.apps, allPorts(s.graph, s.apps, allFlows(s.graph, s.apps)));
}

export async function readStations(): Promise<{ doc: StationsDoc; ctx: Snap }> {
  const [state, apps, graph] = await Promise.all([api<StationsState>('GET', '/api/stations'), api<{ apps: AppLite[] }>('GET', '/api/apps'), api<Graph>('GET', '/api/flows/graph')]);
  const ctx = { state, apps: appsOf(apps.apps), graph };
  return { doc: snapDoc(ctx), ctx };
}

type Sets = { name: string; items?: string[] }[];

/** Donne aux plugins les régies de la page (chacun garde ses choix). */
async function pushRooms(next: StationsDoc, studios: string[]) {
  const mos = await api<{ settingsOf?: string[] }>('GET', '/api/mos');
  const docs = await Promise.all((mos.settingsOf ?? []).map(async (id) => ['', id, await api<SettingsDoc>('GET', `/api/apps/${id}/settings`).catch(() => null)] as const));
  const far = await api<{ servers: { server: { id: string }; docs?: Record<string, SettingsDoc> }[] }>('GET', '/api/cluster/rooms').catch(() => ({ servers: [] }));
  const all = [...docs, ...far.servers.flatMap((x) => Object.entries(x.docs ?? {}).map(([id, d]) => [x.server.id, id, d] as const))];
  for (const [server, app, d] of all) {
    const fields = (d?.sections ?? []).filter((x) => x.place === 'newsroom/rooms').flatMap((x) => x.cards.flatMap((c) => c.fields.filter((f) => f.type === 'sets')));
    const values: Record<string, unknown> = {};
    for (const f of fields) {
      const was = (Array.isArray(f.value) ? f.value : []) as Sets;
      // Un studio n'est pas une régie de Sound ou de Newsroom, sauf s'il y est déjà.
      const v = setsAfter(was, { ...next, rooms: next.rooms.filter((r) => !studios.includes(r.id) || was.some((x) => x.name === r.id)) });
      if (JSON.stringify(v) !== JSON.stringify(was.map((r) => ({ name: r.name, items: r.items ?? [] })))) values[f.key] = v;
    }
    if (!Object.keys(values).length) continue;
    await api('PUT', server ? `/api/cluster/members/${encodeURIComponent(server)}/apps/${encodeURIComponent(app)}/settings` : `/api/apps/${app}/settings`, { values });
  }
}

export async function writeStations(next: StationsDoc, base: StationsDoc, s: Snap) {
  const body = bodyOf(next, base, s.state, s.apps);
  if (!body) throw new Error(t('Each control room needs its own name'));
  if (JSON.stringify(next.rooms) !== JSON.stringify(base.rooms)) await pushRooms(next, s.state.studios ?? []);
  await api('PUT', '/api/stations', body);
}
