// Le menu par tâches (src/settings/nav.ts) : les anciennes adresses, les filtres d'Entrées et de
// Sorties, la fenêtre d'un flux, le lien d'une alerte. `npm test`.
import assert from 'node:assert';
import { alertLink, filterOfKind, flowPath, listPath, netPath, netTabOf, parseList, redirectOf, targetOf, thumbOf } from '../src/settings/nav.ts';
import { routingPath } from '../src/settings/routing/model.ts';

// Entrées et Sorties, et leurs filtres.
assert.deepEqual(parseList('entrees'), { side: 'in', filter: 'all' });
assert.equal(parseList('entrees/mires'), null, 'the test patterns are in the Signal generator');
assert.deepEqual(parseList('sorties/2110'), { side: 'out', filter: '2110' });
assert.equal(parseList('sorties/mires'), null, 'no test pattern among the outputs');
assert.equal(parseList('entrees/x'), null);
assert.equal(parseList('flux/routage'), null);
assert.equal(listPath('in'), '/reglages/entrees');
assert.equal(listPath('out', 'all'), '/reglages/sorties');
assert.equal(listPath('out', 'ndi'), '/reglages/sorties/ndi');
// Le Générateur de signaux : un seul type, pas de filtre dans l'adresse.
assert.deepEqual(parseList('generateur'), { side: 'gen', filter: 'all' });
assert.equal(parseList('generateur/mires'), null);
assert.equal(listPath('gen'), '/reglages/generateur');
assert.equal(listPath('gen', 'mires'), '/reglages/generateur');
assert.equal(flowPath('in', 'mires'), '/reglages/generateur');
assert.equal(flowPath('in', 'sdi'), '/reglages/entrees/sdi');
assert.equal(filterOfKind('audio'), '2110');
assert.equal(filterOfKind('mire'), 'mires');
assert.equal(filterOfKind('mxl'), null);

// Les pages par type d'avant : Entrées ou Sorties filtrées, leurs Réglages dans Système.
const R = (p: string, h = '') => redirectOf(p, h);
assert.equal(R('flux'), '/reglages/entrees');
assert.equal(R('flux/st2110'), '/reglages/entrees/2110');
assert.equal(R('flux/st2110/receivers'), '/reglages/entrees/2110');
assert.equal(R('flux/st2110/senders'), '/reglages/sorties/2110');
assert.equal(R('flux/st2110/reglages'), '/reglages/reseau/st2110');
assert.equal(R('flux/sdi/in'), '/reglages/entrees/sdi');
assert.equal(R('flux/sdi/out'), '/reglages/sorties/sdi');
assert.equal(R('flux/sdi/reglages'), '/reglages/cartes');
assert.equal(R('flux/ndi/sources'), '/reglages/entrees/ndi');
assert.equal(R('flux/ndi/destinations'), '/reglages/sorties/ndi');
assert.equal(R('flux/ndi/reglages'), '/reglages/reseau/ndi');
assert.equal(R('flux/ip/sources'), '/reglages/entrees/ip');
assert.equal(R('flux/ip/destinations'), '/reglages/sorties/ip');
assert.equal(R('flux/mire'), '/reglages/generateur');
assert.equal(R('entrees/mires'), '/reglages/generateur');
assert.equal(R('entrees/mires', '#bars'), '/reglages/generateur#bars', 'the anchor follows');
assert.equal(R('sources/mire'), '/reglages/generateur');
assert.equal(R('flux/sdi/out', '#x'), '/reglages/sorties/sdi#x', 'the anchor follows');
// Gestion des flux et ses sorties (les liens des plugins) : le Routage, le port sélectionné.
assert.equal(R('flux/routage'), null, 'today’s page');
assert.equal(R('flux/gestion'), '/reglages/flux/routage');
assert.equal(R('flux/gestion/sorties/sdi', `#${encodeURIComponent('sdi:c0/1')}`), routingPath('d:sdi:c0/1'));
assert.equal(R('flux/gestion/entrees/sdi', `#${encodeURIComponent('sdi/c0/1')}`), routingPath('s:sdi/c0/1'));
assert.equal(R('flux/sorties'), '/reglages/flux/routage');
assert.equal(R('flux/sorties/ip', '#yt'), routingPath('d:yt'));
assert.equal(R('flux/sorties/plugins', '#in%3Aair%2Fr1'), routingPath('i:air/r1'));
assert.equal(R('flux/sorties/sdi', `#${encodeURIComponent('sdi:c0/1')}`), routingPath('d:sdi:c0/1'));
// Les toutes premières adresses.
assert.equal(R('sources/st2110'), '/reglages/entrees/2110');
assert.equal(R('destinations/flux'), '/reglages/sorties/ip');
assert.equal(R('destinations/sdi'), '/reglages/sorties/sdi');
assert.equal(R('dante'), '/reglages/entrees/2110');
assert.equal(R('sdi'), '/reglages/cartes');
assert.equal(R('st2110'), '/reglages/reseau/st2110');
assert.equal(R('ndi'), '/reglages/reseau/ndi');
assert.equal(R('ressources'), '/reglages/serveur');
assert.equal(R('disques'), '/reglages/stockage');
assert.equal(R('alertes'), '/reglages/envoi-alertes');
assert.equal(R('redaction/regies'), '/reglages/postes');
assert.equal(R('regies'), '/reglages/postes');
assert.equal(R('postes'), null);
assert.equal(R('mos/appareil'), '/reglages/mos');
// Les pages d'aujourd'hui ne bougent pas.
for (const p of ['serveur', 'entrees', 'entrees/ndi', 'generateur', 'sorties/sdi', 'reseau', 'reseau/st2110', 'reseau/nmos', 'horloge', 'cartes', 'stockage', 'serveurs-stockage', 'journal/alertes', 'envoi-alertes', 'snmp', 'profils/video', 'tests', 'serveurs', 'applis/air', 'groupes'])
  assert.equal(R(p), null, p);

// Les onglets de Système › Réseau.
assert.equal(netTabOf('reseau'), 'interfaces');
assert.equal(netTabOf('reseau/st2110'), 'st2110');
assert.equal(netTabOf('reseau/nmos'), 'nmos');
assert.equal(netTabOf('reseau/interfaces'), null, 'Interfaces is /reglages/reseau');
assert.equal(netTabOf('reseau/x'), null);
assert.equal(netTabOf('reseaux'), null);
assert.equal(netPath('interfaces'), '/reglages/reseau');
assert.equal(netPath('ndi'), '/reglages/reseau/ndi');

// La fenêtre d'un flux d'après son nœud du graphe.
assert.deepEqual(targetOf({ type: 'source', key: '2110in/cam1', kind: '2110' }), { filter: '2110', side: 'in', id: 'cam1' });
assert.deepEqual(targetOf({ type: 'source', key: 'sdi/c0/3', kind: 'sdi' }), { filter: 'sdi', side: 'in', id: 'c0/3' });
assert.deepEqual(targetOf({ type: 'source', key: 'ndi-in/MAC (GFX)', kind: 'ndi' }), { filter: 'ndi', side: 'in', id: 'MAC (GFX)' });
assert.deepEqual(targetOf({ type: 'source', key: 'stream-in/srt1', kind: 'ip' }), { filter: 'ip', side: 'in', id: 'srt1' });
assert.deepEqual(targetOf({ type: 'source', key: 'pattern/bars', kind: 'mire' }), { filter: 'mires', side: 'in', id: 'bars' });
assert.equal(targetOf({ type: 'source', key: 'mxl/x', kind: 'mxl' }), null);
assert.deepEqual(targetOf({ type: 'destination', dest: '2110:pgm', kind: '2110' }), { filter: '2110', side: 'out', id: 'pgm' });
assert.deepEqual(targetOf({ type: 'destination', dest: 'sdi:c0/1', kind: 'sdi' }), { filter: 'sdi', side: 'out', id: 'sdi:c0/1' });
assert.deepEqual(targetOf({ type: 'destination', dest: 'ndi:pgm', kind: 'ndi' }), { filter: 'ndi', side: 'out', id: 'pgm' });
assert.deepEqual(targetOf({ type: 'destination', dest: 'yt', kind: 'ip' }), { filter: 'ip', side: 'out', id: 'yt' });

// Le lien d'une alerte vers le réglage en cause.
assert.equal(alertLink('full-warn:disk:/'), '/reglages/stockage#seuils');
assert.equal(alertLink('rec-stop:livecut:clips'), '/reglages/stockage#seuils');
assert.equal(alertLink('space:livecut:clips'), '/reglages/stockage');
assert.equal(alertLink('app:livecut'), '/reglages/applis/livecut');
assert.equal(alertLink('media-mtl'), '/reglages/reseau/st2110');
assert.equal(alertLink('media-link:eno1'), '/reglages/reseau');
assert.equal(alertLink('net-role:enp6s16f0np0'), '/reglages/reseau');
assert.equal(alertLink('declared:air:x'), '/reglages/applis/air');
assert.equal(alertLink('crash:1700000000:air'), '/reglages/applis/air');
assert.equal(alertLink('card:7b10a04e'), '/reglages/cartes');
assert.equal(alertLink('media-load:eno1'), '/reglages/reseau/st2110');
assert.equal(alertLink('input:c0:2'), `/reglages/entrees/sdi#${encodeURIComponent('c0/2')}`);
assert.equal(alertLink('stream-out:yt:x'), '/reglages/sorties/ip#yt');
assert.equal(alertLink('ptp'), '/reglages/horloge');
assert.equal(alertLink('memory'), '/reglages/serveur');
assert.equal(alertLink('whatever'), null);

// Les vignettes : une image seulement de ce qui tourne déjà ; sinon le logo du type.
{
  const S = (id: string, kind: string, state: string) => ({ id, type: 'source', key: id.slice(2), kind, label: id, name: id, state, cause: '', enabled: true, nmos: false, feed: null }) as never;
  const D = (id: string, kind: string, audioOnly = false) => ({ id: `d:${id}`, type: 'destination', dest: id, kind, label: id, state: 'active', cause: '', enabled: true, audioOnly, nmos: false }) as never;
  const P = { id: 'p:livecut', type: 'plugin', plugin: 'livecut', label: 'LiveCut', icon: '', state: 'active', cause: '', inputs: [], outputs: [] };
  const g = { nodes: [S('s:sdi/c0/1', 'sdi', 'active'), S('s:2110in/cam2', '2110', 'standby'), S('s:aes67/x', 'audio', 'active'), S('s:2110in/snd', '2110', 'active'), P], links: [] } as never;
  const flows = [{ id: 'snd', direction: 'input' as const, essence: 'audio' }, { id: 'cam2', direction: 'input' as const, essence: 'video' }];
  const routes = { 'd:sdi:c0/2': 's:sdi/c0/1', 'd:ndi:a': 's:2110in/cam2', 'd:ip1': 'o:livecut/ch:pgm', 'd:2110:out': 's:sdi/c0/1' };
  const T = (n: never) => thumbOf(n, g, routes, flows);
  assert.deepEqual(T(S('s:sdi/c0/1', 'sdi', 'active')), { url: '/api/sources/thumb.jpg?source=sdi%2Fc0%2F1', logo: 'sdi', on: true });
  for (const st of ['standby', 'fault', 'warming']) assert.deepEqual(T(S('s:2110in/cam2', '2110', st)), { url: '/api/sources/thumb.jpg?source=2110in%2Fcam2', logo: '2110', on: false }, `${st}: shown, linked or not`);
  assert.deepEqual(T(S('s:2110in/cam2', '2110', 'off')), { url: null, logo: '2110', on: false }, 'cut');
  assert.deepEqual(T(S('s:ndi-in/PC (A)', 'ndi', 'standby')), { url: '/api/sources/thumb.jpg?source=ndi-in%2FPC%20(A)', logo: 'ndi', on: false }, 'an unused NDI input is shown too');
  assert.deepEqual(T(S('s:ndi-in/PC (A)', 'ndi', 'fault')), { url: null, logo: 'ndi', on: false }, 'absent from the network');
  assert.deepEqual(T(S('s:aes67/x', 'audio', 'active')), { url: null, logo: 'audio', on: true }, 'AES67: sound only');
  assert.deepEqual(T(S('s:2110in/snd', '2110', 'active')), { url: null, logo: 'audio', on: true }, '2110 audio receiver');
  assert.deepEqual(T(S('s:mxl/abc', 'mxl', 'standby')), { url: null, logo: 'mxl', on: false });
  assert.deepEqual(T(D('sdi:c0/2', 'sdi')), { url: '/api/sources/thumb.jpg?dest=sdi%3Ac0%2F2', logo: 'sdi', on: true }, 'its active source');
  assert.deepEqual(T(D('ndi:a', 'ndi')), { url: null, logo: 'ndi', on: false }, 'its source in standby');
  assert.deepEqual(T(D('ndi:b', 'ndi')), { url: null, logo: 'ndi', on: false }, 'no source');
  assert.equal(T(D('ip1', 'ip')).url, '/api/sources/thumb.jpg?dest=ip1', 'a running plugin');
  assert.deepEqual(T(D('2110:out', '2110', true)), { url: null, logo: 'audio', on: true }, 'sound only');
}


console.log('nav: ok');
