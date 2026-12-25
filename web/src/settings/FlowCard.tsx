// Ce que reprennent les bandeaux et les fenêtres des pages Flux (FlowBand.tsx, SourceWindow.tsx) :
// une ligne d'information (`FlowLine`) et les plugins par leur icône (`Plugins`).
import { useEffect, useState, type ReactNode } from 'react';
import { t } from '@strata/ui';
import { api } from '../api';
import { appIcon, plainName } from '../icons';
import { useRevs } from '../resource';

/** Une ligne d'information : un intitulé discret, puis la valeur. `stack` : la valeur
 * sous l'intitulé (colonne étroite). */
export function FlowLine({ label, children, stack }: { label: string; children: ReactNode; stack?: boolean }) {
  return (
    <div className={stack ? 'core-fline stack' : 'core-fline'}>
      <span>{label}</span>
      <span>{children}</span>
    </div>
  );
}

// Les plugins installés (leur icône), lus une fois pour toutes les cartes, et relus quand ils changent.
let apps: Map<string, { name: string; icon: string }> | null = null;
let appsRead: { rev: string; done: boolean; wait: Promise<void> } | null = null;

function readApps(rev: string) {
  const mine: NonNullable<typeof appsRead> = { rev, done: false, wait: Promise.resolve() };
  mine.wait = api<{ apps: { id: string; name: string; icon: string }[] }>('GET', '/api/apps')
    .then((r) => {
      if (appsRead !== mine) return;
      apps = new Map(r.apps.map((a) => [a.id, { name: a.name, icon: a.icon }]));
      mine.done = true;
    })
    .catch(() => {
      if (appsRead === mine) appsRead = null;
    });
  appsRead = mine;
  return mine;
}

function useAppsIcons() {
  const [, tick] = useState(0);
  const rev = useRevs('apps');
  useEffect(() => {
    const read = appsRead?.rev === rev ? appsRead : readApps(rev);
    if (read.done) return;
    let gone = false;
    void read.wait.then(() => !gone && tick((n) => n + 1));
    return () => {
      gone = true;
    };
  }, [rev]);
  return apps;
}

/** Des plugins par leur identifiant (et le nom donné, s'il y en a un) : leur icône et leur nom. */
export function Plugins({ list, none }: { list: { id: string; name?: string | null }[]; none?: ReactNode }) {
  const known = useAppsIcons();
  const seen = new Set<string>();
  const items = list.filter((x) => !seen.has(x.id || x.name || '') && seen.add(x.id || x.name || ''));
  if (!items.length) return <span className="core-fc-none">{none ?? t('No plugin')}</span>;
  return (
    <span className="core-fc-plugins">
      {items.map((x) => {
        // Sans identifiant : retrouvé par son nom.
        const a = known?.get(x.id) ?? (x.name ? [...(known?.values() ?? [])].find((v) => plainName(v.name) === plainName(x.name!)) : undefined);
        const Icon = appIcon(a?.icon ?? '');
        return (
          <span key={x.id || x.name} className="core-fc-plugin">
            <span className="core-room-logo">
              <Icon size={14} />
            </span>
            {plainName(x.name || a?.name || x.id)}
          </span>
        );
      })}
    </span>
  );
}
