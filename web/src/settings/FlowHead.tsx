// L'icône de chaque type de flux (2110, SDI, NDI, IP, Mire), la même dans le menu et les listes.
import { Cable, Globe, Radio, Rainbow, Waves } from 'lucide-react';

export type FlowKind = 'st2110' | 'sdi' | 'ndi' | 'ip' | 'mire';

export const FLOW_ICON: Record<FlowKind, typeof Waves> = { st2110: Waves, sdi: Cable, ndi: Radio, ip: Globe, mire: Rainbow };
