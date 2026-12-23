// Supprimer un flux (Entrées, Sorties, Mires, sa fenêtre) : toujours confirmé, puis tout de suite sur
// le serveur, sans passer par les changements en attente. Ceux qui le visaient sont retirés, ceux des
// autres flux restent. Un flux pas encore enregistré n'est retiré que du brouillon.
import { t, toast } from '@strata/ui';
import { ApiError, api } from '../api';
import { friendly } from '../errors';
import { draftsOf } from '../changes/flows';
import { dropFlow, usePendingStore } from '../changes/store';
import { askDelete } from './FlowBand';
import { graphNow } from './flowState';
import { refreshSources } from './SourceIdentity';
import { loadHw, useHw } from './hardware/store';
import { indexGraph, routesOf, type Graph } from './routing/model';

/** Ce que coupe la suppression d'un flux : qui s'en sert (une source), d'où il vient (une sortie). */
function linksOf(g: Graph, node: string): string {
  const ix = indexGraph(g);
  const name = (port: string) => ix.get(port)?.full ?? g.nodes.find((n) => n.id === port)?.label ?? port;
  if (node.startsWith('d:')) {
    const from = routesOf(g)[node];
    return from ? `${t('Source')} : ${name(from)}` : '';
  }
  const to = [...new Set(g.links.filter((l) => l.from === node).map((l) => name(l.to)))];
  return to.length ? `${t('Used by')} : ${to.join(', ')}` : '';
}

/** Supprime le flux `node` (`s:<clé>`, `d:<id>`) ; faux : gardé, ou refusé. */
export async function deleteFlow(node: string, name?: string): Promise<boolean> {
  const g = graphNow();
  const known = g?.nodes.find((n) => n.id === node);
  const draft = known ? undefined : draftsOf(usePendingStore.getState().list).find((d) => d.node === node);
  if (!(await askDelete(known?.label || draft?.label || name || t('this flow'), g ? linksOf(g, node) : ''))) return false;
  const flows = useHw.getState().snap?.config.flows ?? [];
  if (!draft) {
    try {
      await api('POST', '/api/flows/delete', { node });
    } catch (e) {
      // Déjà supprimé ailleurs : ce qui attendait encore part aussi.
      if (!(e instanceof ApiError && e.status === 404)) {
        toast(friendly(e), 'error');
        return false;
      }
    }
  }
  dropFlow(node, flows);
  if (!draft) await Promise.all([loadHw(), refreshSources()]);
  return true;
}
