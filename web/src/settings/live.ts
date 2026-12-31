// Dans la fenêtre d'un flux : l'aperçu en direct (MJPEG, `?live=1`) au lieu d'une image par seconde.
// `quick` : dans une page qui en montre beaucoup, de petites images demandées l'une après l'autre (un navigateur n'ouvre que
// quelques connexions à la fois : autant de MJPEG bloqueraient le reste).
import { createContext } from 'react';

export const LivePreview = createContext<boolean | 'quick'>(false);
