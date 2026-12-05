// Les icônes des applis Strata, d'après le nom donné par leur fiche ; une appli inconnue : une fenêtre.
import type { ComponentType } from 'react';
import { Activity, AppWindow, Archive, Clapperboard, Film, Layers, LayoutGrid, Network, Newspaper, Phone, Radio, Scissors } from 'lucide-react';

const ICONS: Record<string, ComponentType<{ size?: number }>> = { scissors: Scissors, layers: Layers, 'layout-grid': LayoutGrid, network: Network, film: Film, phone: Phone, clapperboard: Clapperboard, newspaper: Newspaper, archive: Archive, activity: Activity, radio: Radio };

/** Le nom d'un plugin tel que le Core l'affiche : sans « Strata » (le plugin, lui, le garde). */
export const plainName = (name: string): string => name.replace(/^Strata\s+/i, '') || name;

export const appIcon = (name: string): ComponentType<{ size?: number }> => ICONS[name] ?? AppWindow;
