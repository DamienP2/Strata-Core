// Le nom lisible d'une page du Core d'après son adresse (« Plugins › Air », « Flux › ST 2110 ») :
// pour la présence (qui est où) et le journal des actions (d'où part une action).
import { t } from '@strata/ui';

const FLOWS: Record<string, () => string> = { st2110: () => 'ST 2110', sdi: () => 'SDI', ndi: () => 'NDI', ip: () => 'IP', mire: () => t('Test patterns'), sorties: () => t('Outputs'), gestion: () => t('Flow management'), routage: () => t('Routing'), tous: () => t('All'), plugins: () => t('Plugins') };
const APP_SECTIONS: Record<string, string> = { droits: 'Rights', acces: 'Access', stockage: 'Storage', outputs: 'Flows', flux: 'Flows' };
const JOURNAL_TABS: Record<string, string> = { direct: 'Live', actions: 'Actions', alertes: 'Alerts' };

/** Les pages des réglages : leur adresse (après /reglages/) → leur nom. */
const SETTINGS: Record<string, () => string[]> = {
  serveur: () => [t('Overview')],
  regies: () => [t('Control rooms')],
  mos: () => ['MOS'],
  'serveurs-stockage': () => [t('Storage servers')],
  bibliotheque: () => [t('Plugins'), t('Library')],
  sdi: () => [t('Flows'), 'SDI', t('Settings')],
  reseau: () => [t('Network')],
  st2110: () => [t('Flows'), 'ST 2110', t('Settings')],
  ndi: () => [t('Flows'), 'NDI', t('Settings')],
  gpu: () => ['GPU'],
  horloge: () => [t('Synchro')],
  'envoi-alertes': () => [t('Alert sending')],
  alertes: () => [t('Alert sending')],
  snmp: () => ['SNMP'],
  utilisateurs: () => [t('People'), t('Users')],
  groupes: () => [t('People'), t('Groups')],
  annuaire: () => [t('Directory')],
  adresses: () => [t('Server'), t('Name and addresses')],
  https: () => [t('Server'), 'HTTPS'],
  serveurs: () => [t('Servers')],
  fonctions: () => [t('Features')],
  ia: () => [t('AI')],
  'mises-a-jour': () => [t('Updates')],
  sauvegardes: () => [t('Backups')],
  stockage: () => [t('Storage')],
  disques: () => [t('Storage')],
};

/** « Plugins › Air », « Flux › ST 2110 » ; `apps` : le nom de chaque plugin. Rien de connu : l'adresse. */
export function pageLabel(path: string, apps: Record<string, string> = {}): string {
  return pageParts(path, apps).join(' › ');
}

export function pageParts(path: string, apps: Record<string, string> = {}): string[] {
  if (!path) return [];
  if (path === '/') return [t('Cockpit')];
  const rest = path.replace(/^\/reglages\/?/, '');
  if (rest === path) return [path];
  const [head, a, b, c] = rest.split('/');
  if (head === 'applis' && a) return [t('Plugins'), apps[a] ?? a, ...(b && APP_SECTIONS[b] ? [t(APP_SECTIONS[b])] : [])];
  if (head === 'flux') return [t('Flows'), ...(a ? [FLOWS[a]?.() ?? a] : []), ...(b ? [flowTab(b)] : []), ...(c ? [FLOWS[c === '2110' ? 'st2110' : c]?.() ?? c] : [])];
  if (head === 'journal') return [t('Journal'), ...(a && JOURNAL_TABS[a] ? [t(JOURNAL_TABS[a])] : [])];
  if (head === 'profils') return [t('Profiles')];
  const known = SETTINGS[head];
  return known ? known() : [rest || t('Settings')];
}

function flowTab(id: string): string {
  const names: Record<string, string> = { senders: 'Senders', receivers: 'Receivers', in: 'In', out: 'Out', sources: t('Sources'), destinations: t('Destinations'), entrees: t('Inputs'), sorties: t('Outputs'), reglages: t('Settings') };
  return names[id] ?? id;
}
