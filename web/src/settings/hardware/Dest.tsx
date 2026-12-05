// Une destination du Core (sortie SDI, destination NDI, flux ST 2110 envoyé) : même présentation partout.
// Elle sert à une appli (qui la lance quand elle l'a dans ses Accès) ou envoie une source choisie
// ici. Réservée par les Accès d'une appli : le choix est grisé, seule l'appli la pilote.
import { plainName } from '../../icons';
import type { ReactNode } from 'react';
import { AppWindow, Lock, Tv } from 'lucide-react';
import { Badge, Dropdown, Segmented, t } from '@strata/ui';

export type DestMode = 'app' | 'source';

export interface Holder {
  id: string;
  name: string;
}

export interface SourceChoice {
  flow: string;
  label: string;
  kind: string;
  output?: string;
}

export function sourceOptions(sources: SourceChoice[]) {
  return sources.map((x) => ({ value: x.flow, label: x.kind === 'pattern' ? `${t('Test pattern')} · ${x.label}` : x.label }));
}

/** Le nom de ce qui part : une source du serveur, ou le programme d'une appli. */
export function sentName(flow: string, sources: SourceChoice[], held: Holder[]): string {
  const s = sources.find((x) => x.flow === flow);
  if (s) return s.label;
  return held[0] ? t('The programme of {app}', { app: plainName(held[0].name) }) : flow;
}

export function heldNames(held: Holder[]) {
  return held.map((h) => plainName(h.name)).join(', ');
}

/** Le choix Une appli | Une source ; grisé avec un cadenas quand une appli l'a réservée. */
export function ModeChoice({ mode, held, onChange }: { mode: DestMode; held: Holder[]; onChange: (m: DestMode) => void }) {
  const locked = held.length > 0;
  return (
    <div className={locked ? 'core-dst-mode locked' : 'core-dst-mode'}>
      <Segmented<DestMode>
        value={locked ? 'app' : mode}
        onChange={onChange}
        options={[
          { value: 'app', label: t('An app') },
          { value: 'source', label: t('A source'), disabled: locked, title: locked ? t('Reserved for {app}', { app: heldNames(held) }) : undefined },
        ]}
      />
      {locked && (
        <Badge tone="accent">
          <Lock size={11} /> {t('Reserved for {app}', { app: heldNames(held) })}
        </Badge>
      )}
    </div>
  );
}

/** Les deux usages en grandes cases, pour la fenêtre de création. */
export function ModeCards({ mode, held, onChange }: { mode: DestMode; held: Holder[]; onChange: (m: DestMode) => void }) {
  const locked = held.length > 0;
  const card = (m: DestMode, icon: ReactNode, title: string, text: string) => (
    <button type="button" className={(locked ? 'app' : mode) === m ? 'core-dst-card on' : 'core-dst-card'} disabled={locked && m === 'source'} aria-pressed={(locked ? 'app' : mode) === m} onClick={() => onChange(m)}>
      <span className="core-dst-card-icon">{icon}</span>
      <strong>{title}</strong>
      <span className="st-muted">{text}</span>
    </button>
  );
  return (
    <>
      <div className="core-dst-cards">
        {card('app', <AppWindow size={18} />, t('For an app'), t('An app that has it in its Access starts and stops it.'))}
        {card('source', <Tv size={18} />, t('A chosen source'), t('Sends a source of the server, all the time.'))}
      </div>
      {locked && (
        <p className="core-dst-lock">
          <Lock size={12} /> {t('Reserved for {app} in its Access: only the app starts and stops it.', { app: heldNames(held) })}
        </p>
      )}
    </>
  );
}

/** L'usage d'une destination dans sa carte : pour une appli ou une source choisie, et laquelle. */
export function DestUse({ mode, held, onMode, source, sources, onSource }: { mode: DestMode; held: Holder[]; onMode: (m: DestMode) => void; source: string; sources: SourceChoice[]; onSource: (flow: string) => void }) {
  const locked = held.length > 0;
  return (
    <div className="core-flow-use">
      <ModeChoice mode={mode} held={held} onChange={onMode} />
      {locked ? (
        <span className={source ? 'core-dst-what' : 'core-dst-what st-muted'}>{source ? sentName(source, sources, held) : t('Nothing until {app} starts it', { app: heldNames(held) })}</span>
      ) : mode === 'source' ? (
        <Dropdown value={source} placeholder={t('Choose a source')} options={sourceOptions(sources)} onChange={onSource} className="core-dst-src" />
      ) : null}
    </div>
  );
}
