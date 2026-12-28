// Ce que dit le serveur des relais de la DMZ (`GET /api/gates`).

/** Ce qui se règle (le changement en attente `gate`, un par Gate). */
export interface GateDoc {
  name: string;
  host: string;
  domain: string;
  spare: boolean;
  apps: string[];
  sources: boolean;
}

export interface GateLine {
  id: string;
  app?: string;
  name: string;
  kind: string;
  /** Secondes Unix. */
  since: number;
  kbps: number;
  ms: number;
}

export interface GateView extends GateDoc {
  id: string;
  paused: boolean;
  connected: boolean;
  error: string | null;
  version: string | null;
  rttMs: number | null;
  rxKbps: number;
  txKbps: number;
  webs: { id: string; host: string; cert: string; until?: number | null; error?: string | null }[] | null;
  ports: { id: string; udp: boolean; port: number; error?: string | null }[] | null;
  lines: GateLine[];
  now: number;
}

export interface GatesView {
  gates: GateView[];
  apps: { id: string; name: string; icon?: string; text: string }[];
  latest: string | null;
  firewall: { turn: number; from: number; to: number; rtmp: number; link: number };
}

export const gateDoc = (g: GateView): GateDoc => ({ name: g.name, host: g.host, domain: g.domain, spare: g.spare, apps: [...g.apps].sort(), sources: g.sources });
