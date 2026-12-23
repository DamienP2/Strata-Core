// Entrées › Nouvelle entrée NDI : les sources vues sur le réseau, avec leur aperçu (reçu seulement
// tant que la vignette est à l'écran). On en choisit une ou plusieurs ; elles attendent
// l'enregistrement, puis existent dans l'application (`ndiInputs`).
import { useState } from 'react';
import { Check, Radio, Search } from 'lucide-react';
import { Empty, t } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { useRepeat } from '../../poll';
import { FlowThumb } from '../FlowThumb';
import { NewFlowModal } from '../NewFlow';
import { editHw } from './store';

/** « MACHINE (nom) » : le nom, et la machine. */
export function split(full: string): { name: string; machine: string } {
  const m = /^(.*?) \((.*)\)$/.exec(full);
  return m ? { name: m[2], machine: m[1] } : { name: full, machine: '' };
}

/** Au-delà, on cherche. */
const LONG = 8;

export function NdiPicker({ taken, onClose }: { taken: string[]; onClose: () => void }) {
  const [seen, setSeen] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [find, setFind] = useState('');
  useRepeat('ndi-pick', 5000, async (alive) => {
    try {
      const r = await api<{ sources: string[] }>('GET', '/api/hardware/ndi/sources');
      if (!alive()) return;
      setSeen(r.sources);
      setError(null);
    } catch (e) {
      if (alive()) setError(friendly(e));
    }
  });
  // Une source choisie qui vient de disparaître reste dans la liste.
  const all = [...new Set([...(seen ?? []), ...chosen])].sort((a, b) => a.localeCompare(b));
  const word = find.trim().toLowerCase();
  const shown = all.filter((x) => x.toLowerCase().includes(word));
  const create = () => {
    editHw((x) => {
      const had = x.ndiInputs ?? [];
      x.ndiInputs = [...had, ...chosen.filter((id) => !had.some((y) => y.id === id)).map((id) => ({ id }))];
    });
    onClose();
  };
  return (
    <NewFlowModal title={t('New input')} sub="NDI" icon={<Radio size={16} />} action={chosen.length > 1 ? `${t('Add')} (${chosen.length})` : t('Add')} valid={chosen.length > 0} onClose={onClose} onCreate={create}>
      <div className="fx-full core-ndi">
        {all.length > LONG && (
          <label className="st-search">
            <Search size={14} />
            <input type="search" value={find} placeholder={t('Search')} aria-label={t('Search')} onChange={(e) => setFind(e.target.value)} />
          </label>
        )}
        {error && !all.length ? (
          <p className="core-warn">{error}</p>
        ) : !shown.length ? (
          <Empty icon={Radio} text={seen ? t('No NDI source') : t('Searching…')} />
        ) : (
          <div className="core-ndi-list">
            {shown.map((full) => {
              const { name, machine } = split(full);
              const here = taken.includes(full);
              const on = chosen.includes(full);
              return (
                <button key={full} type="button" className={`core-ndi-src${on ? ' on' : ''}`} aria-pressed={here || on} disabled={here} title={full} onClick={() => setChosen((c) => (on ? c.filter((x) => x !== full) : [...c, full]))}>
                  <FlowThumb url={`/api/hardware/ndi/${encodeURIComponent(full)}/preview.jpg?v=1`} icon={Radio} on={false} retry={2000} />
                  <span className="core-ndi-name">
                    <b>{name}</b>
                    <small>{here ? t('Added') : machine}</small>
                  </span>
                  {(on || here) && <Check size={16} />}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </NewFlowModal>
  );
}
