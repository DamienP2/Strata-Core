// Dans la fenêtre d'un flux : l'aperçu en direct (MJPEG, `?live=1`) au lieu d'une image par seconde.
import { createContext } from 'react';

export const LivePreview = createContext(false);
