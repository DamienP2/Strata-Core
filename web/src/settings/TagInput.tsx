// Une liste de mots (groupes de l'annuaire, domaines) : des étiquettes, × pour en retirer, + pour en
// ajouter (une case : Entrée ou virgule pour valider, Échap pour la fermer).
import { useState } from 'react';
import { Plus, X } from 'lucide-react';
import { t } from '@strata/ui';

export function TagInput({ value, onChange, placeholder, className }: { value: string[]; onChange: (v: string[]) => void; placeholder?: string; className?: string }) {
  const [text, setText] = useState('');
  // La case s'ouvre par + ; ouverte d'emblée tant que la liste est vide.
  const [open, setOpen] = useState(false);
  const add = () => {
    const words = text.split(',').map((w) => w.trim()).filter(Boolean);
    if (!words.length) return;
    onChange([...value, ...words.filter((w) => !value.some((v) => v.toLowerCase() === w.toLowerCase()))]);
    setText('');
  };
  return (
    <div className={`core-chips${className ? ` ${className}` : ''}`}>
      {value.map((v) => (
        <span key={v} className="core-chip">
          {v}
          <button type="button" title={t('Remove')} aria-label={t('Remove')} onClick={() => onChange(value.filter((x) => x !== v))}>
            <X size={11} />
          </button>
        </span>
      ))}
      {open || !value.length ? (
        <input
          className="core-chip-in"
          value={text}
          autoFocus={open}
          placeholder={placeholder}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => {
            add();
            setOpen(false);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ',') {
              e.preventDefault();
              add();
            } else if (e.key === 'Escape' && open) {
              e.stopPropagation();
              setText('');
              setOpen(false);
            } else if (e.key === 'Backspace' && !text && value.length) onChange(value.slice(0, -1));
          }}
        />
      ) : (
        <button type="button" className="core-chip add" title={t('Add')} aria-label={t('Add')} onClick={() => setOpen(true)}>
          <Plus size={12} />
        </button>
      )}
    </div>
  );
}
