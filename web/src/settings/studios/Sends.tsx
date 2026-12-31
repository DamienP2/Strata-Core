// Où part un canal du studio (PGM, CLEAN, un écran, l'oreillette) : les destinations du serveur. Fait à l'enregistrement,
// comme le reste de la page.
import { ChevronDown } from 'lucide-react';
import { Field, openContextMenu, t } from '@strata/ui';
import { DST_KINDS, KIND_LABEL, kindsOf, type DestNode } from '../routing/model';
import { chanPort } from './model';
import type { Tab } from './parts';

/** `one` : une seule destination (un écran). */
export function SendTo({ tab, ch, label, one }: { tab: Tab; ch: string; label: string; one?: boolean }) {
  const { s, edit, g, app, saved, all } = tab;
  const port = chanPort(app, s.id, ch);
  const own = Object.entries(s.sends).filter(([to, from]) => from === port && to.startsWith('d:')).map(([to]) => to);
  const dests = g.nodes.filter((n): n is DestNode => n.type === 'destination');
  const name = (to: string) => dests.find((d) => d.id === to)?.label ?? to.replace(/^d:/, '');
  // Prise par autre chose : elle se libère d'abord dans le Routage.
  const mine = new Set(all.flatMap((x) => Object.keys(x.sends)));
  const busy = (d: DestNode) => !own.includes(d.id) && (mine.has(d.id) || all.some((x) => x.output === d.id) || g.links.some((l) => l.to === d.id && !Object.keys(s.sends).includes(d.id)));
  const flip = (to: string) =>
    edit((x) => {
      const on = x.sends[to] === port;
      if (one) for (const k of own) delete x.sends[k];
      if (on) delete x.sends[to];
      else x.sends[to] = port;
    });
  const sound = ch === 'oreillette' || ch.startsWith('retour-');
  const menu = (e: React.MouseEvent) => {
    const l = dests.filter((d) => sound || !d.audioOnly);
    openContextMenu(e, kindsOf(l, DST_KINDS).flatMap((k) => l.filter((d) => d.kind === k).map((d) => ({ label: d.label, side: own.includes(d.id) ? t('Chosen') : (KIND_LABEL[k] ?? k), disabled: busy(d), onClick: () => flip(d.id) }))));
  };
  return (
    <Field label={label} group>
      <button type="button" className="sx-to" disabled={!saved || !dests.length} title={saved ? undefined : t('Save the studio first')} onClick={menu}>
        <span>{own.map(name).join(', ') || (dests.length ? t('No destination') : t('No output on this server'))}</span>
        <ChevronDown size={14} />
      </button>
    </Field>
  );
}
