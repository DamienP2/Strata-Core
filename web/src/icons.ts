// Les icônes des applis Strata : le logo que le plugin apporte (son `logo.svg`), sinon d'après le nom
// donné par sa fiche, un logo du Core (src/logos) ou une icône lucide ; une appli inconnue : une fenêtre.
import { createElement, type ComponentType } from 'react';
import { AppWindow, Archive, Clapperboard } from 'lucide-react';
import call from './logos/call.svg';
import graphics from './logos/graphics.svg';
import livecut from './logos/livecut.svg';
import media from './logos/media.svg';
import multiview from './logos/multiview.svg';
import network from './logos/network.svg';
import newsroom from './logos/newsroom.svg';
import probe from './logos/probe.svg';
import recplay from './logos/recplay.svg';
import restream from './logos/restream.svg';
import sound from './logos/sound.svg';
import intercom from './logos/intercom.svg';

type Icon = ComponentType<{ size?: number }>;

/** Un logo en icône : dans une pastille (tuile, lanceur, fiche) il la remplit, voir `.core-logo`. */
const logo = (src: string): Icon =>
  function Logo({ size = 18 }) {
    const s = Math.max(size, 18);
    return createElement('img', { className: 'core-logo', src, width: s, height: s, alt: '' });
  };

const ICONS: Record<string, Icon> = {
  scissors: logo(livecut),
  layers: logo(graphics),
  'layout-grid': logo(multiview),
  network: logo(network),
  film: logo(media),
  phone: logo(call),
  newspaper: logo(newsroom),
  activity: logo(probe),
  radio: logo(restream),
  recplay: logo(recplay),
  'audio-lines': logo(sound),
  headset: logo(intercom),
  clapperboard: Clapperboard,
  archive: Archive,
};

/** Le nom d'un plugin tel que le Core l'affiche : sans « Strata » (le plugin, lui, le garde). */
export const plainName = (name: string): string => name.replace(/^Strata\s+/i, '') || name;

// Le logo qu'un plugin apporte (son `logo.svg`, envoyé en adresse `data:`), gardé pour ne pas le
// recréer à chaque rendu.
const brought = new Map<string, Icon>();

export const appIcon = (name: string): Icon => {
  if (!name.startsWith('data:image/')) return ICONS[name] ?? AppWindow;
  let i = brought.get(name);
  if (!i) brought.set(name, (i = logo(name)));
  return i;
};
