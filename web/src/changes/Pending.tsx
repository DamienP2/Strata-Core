// En haut, dans les réglages : « Annuler » et « Enregistrer (n) » tant que des changements attendent
// (maquette : docs/maquettes/enregistrer.html). Enregistrer (ou Ctrl+S) ouvre le récapitulatif : une
// ligne par champ changé (page › objet › champ : avant → après), chacune retirable ; un champ
// changé ailleurs entre-temps le dit sous sa ligne (sa valeur d'à présent) avant qu'on confirme.
// Ce que le serveur refuse reste en attente, avec son erreur.
import { Fragment, useEffect, useMemo, useState } from 'react';
import { AlertTriangle, ArrowRight, ChevronRight, RotateCcw, Save, UserRound, X } from 'lucide-react';
import { Modal, confirmDialog, t, tn } from '@strata/ui';
import { applyEdits, getAt, hasPath } from '../edits';
import { pageParts } from '../pages';
import { applyAll, checkAll, type Check } from './apply';
import { linesOf, show } from './describe';
import { KINDS } from './kinds';
import { discardAll, dropChange, idOf, loadPending, rebaseEdit, usePendingCount, usePendingStore } from './store';

export function PendingButtons({ apps }: { apps?: Record<string, string> }) {
  const n = usePendingCount();
  const [open, setOpen] = useState(false);
  useEffect(() => {
    void loadPending();
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 's' && usePendingStore.getState().list.length) {
        e.preventDefault();
        setOpen(true);
      }
    };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, []);
  const discard = async () => {
    if (await confirmDialog({ title: tn(n, 'Discard {n} change?', 'Discard {n} changes?'), confirm: t('Discard all'), cancel: t('Keep'), danger: true })) discardAll();
  };
  return (
    <>
      {n > 0 && (
        <span className="core-save">
          <button type="button" className="st-btn" aria-label={t('Cancel')} onClick={() => void discard()}>
            <RotateCcw size={14} /> <span className="core-save-l">{t('Cancel')}</span>
          </button>
          <button type="button" className="st-btn save" onClick={() => setOpen(true)}>
            <Save size={14} /> <span className="core-save-l">{t('Save')}</span> ({n})
          </button>
        </span>
      )}
      {open && <Recap apps={apps} onClose={() => setOpen(false)} />}
    </>
  );
}

interface Row {
  id: string;
  kind: string;
  key: string;
  index: number;
  path: string[];
  field: string;
  what: 'set' | 'add' | 'remove' | 'delete';
  from: string;
  to: string;
  /** Changé ailleurs entre-temps : sa valeur d'à présent. */
  clash?: { now: unknown };
  error?: string;
}

function Recap({ apps, onClose }: { apps?: Record<string, string>; onClose: () => void }) {
  const list = usePendingStore((s) => s.list);
  const n = usePendingCount();
  const [checks, setChecks] = useState<Record<string, Check> | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  // Relus à l'ouverture (et après un enregistrement) : les conflits du moment.
  const [round, setRound] = useState(0);
  useEffect(() => {
    let gone = false;
    void checkAll(usePendingStore.getState().list).then((c) => !gone && setChecks(c));
    return () => {
      gone = true;
    };
  }, [round]);
  useEffect(() => {
    if (!n && !busy) onClose();
  }, [n, busy, onClose]);
  const rows = useMemo(() => {
    const sorted = [...list].sort((a, b) => (KINDS[a.kind]?.order ?? 999) - (KINDS[b.kind]?.order ?? 999) || a.at - b.at);
    return sorted.flatMap((c): Row[] => {
      const ck = checks?.[idOf(c)];
      const server = ck?.read?.doc;
      const docs = server ? [applyEdits(server, c.edits), server] : [];
      const head = [...pageParts(c.page, apps), ...(c.item ? [c.item] : [])];
      return (KINDS[c.kind]?.lines ?? linesOf)(c.edits, docs, t).map((l) => {
        const where = l.where.length ? l.where : [];
        return {
          id: `${idOf(c)}#${l.index}`,
          kind: c.kind,
          key: c.key,
          index: l.index,
          path: [...head, ...where.slice(0, -1)],
          field: where[where.length - 1] ?? '',
          what: l.what,
          from: l.from,
          to: l.to,
          clash: ck && server && hasPath(ck.conflicts, c.edits[l.index].path) ? { now: getAt(server, c.edits[l.index].path) } : undefined,
          error: errors[idOf(c)] ?? ck?.error,
        };
      });
    });
  }, [list, checks, errors, apps]);
  const save = async () => {
    setBusy(true);
    try {
      // Les champs changés ailleurs, montrés ici : on les enregistre en connaissance de cause.
      for (const r of rows) if (r.clash) rebaseEdit(r.kind, r.key, r.index, r.clash.now);
      setErrors(await applyAll());
    } finally {
      setBusy(false);
      setRound((r) => r + 1);
    }
  };
  return (
    <Modal
      wide
      title={
        <>
          {t('Changes')} <span className="core-recap-count">{n}</span>
        </>
      }
      onClose={() => !busy && onClose()}
      onSubmit={() => !busy && checks && void save()}
      footer={
        <>
          <button type="button" className="st-btn" disabled={busy} onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn save" disabled={busy || !n || !checks}>
            <Save size={14} /> {tn(n, 'Save {n} change', 'Save {n} changes')}
          </button>
        </>
      }
    >
      <div className="core-recap">
        {rows.map((r) => (
          <div key={r.id} className={`core-recap-l${r.clash ? ' clash' : ''}`}>
            <span className="core-recap-path">
              {r.path.map((p, i) => (
                <Fragment key={i}>
                  <span>{p}</span>
                  <ChevronRight size={12} />
                </Fragment>
              ))}
              <b>{r.field}</b>
            </span>
            <span className="core-recap-v">
              {r.what === 'delete' ? (
                <span className="core-recap-new">{t('Deleted')}</span>
              ) : r.what === 'add' ? (
                <span className="core-recap-new">{r.to ? `${t('Added')} · ${r.to}` : t('Added')}</span>
              ) : r.what === 'remove' && !r.from ? (
                <span className="core-recap-new">{t('Removed')}</span>
              ) : (
                <>
                  <span className="core-recap-old">{r.from}</span>
                  <ArrowRight size={13} />
                  <span className="core-recap-new">{r.what === 'remove' ? t('Removed') : r.to}</span>
                </>
              )}
            </span>
            {busy ? (
              <span className="core-recap-x">
                <span className="core-recap-spin" />
              </span>
            ) : (
              <button type="button" className="st-icon-btn ghost core-recap-x" title={t('Remove')} aria-label={t('Remove')} onClick={() => dropChange(r.kind, r.key, r.index)}>
                <X size={14} />
              </button>
            )}
            {r.clash && (
              <span className="core-recap-sub">
                <UserRound size={12} /> {t('Changed elsewhere')} · {show(r.clash.now, t)}
              </span>
            )}
            {r.error && (
              <span className="core-recap-sub err">
                <AlertTriangle size={12} /> {r.error}
              </span>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}
