// Une page des réglages qui plante au rendu : l'erreur et un bouton pour recharger, au lieu d'une
// page noire (React démonte tout sans garde). Rendue avec `key` = l'adresse : changer de page repart.
import { Component, type ReactNode } from 'react';
import { RotateCw, TriangleAlert } from 'lucide-react';
import { Empty, t } from '@strata/ui';

export class PageGuard extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error) {
    console.error(error);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <Empty icon={TriangleAlert} text={t('Display error')}>
        <small className="st-muted st-mono">{error.message}</small>
        <button type="button" className="st-btn" onClick={() => location.reload()}>
          <RotateCw size={14} /> {t('Reload')}
        </button>
      </Empty>
    );
  }
}
