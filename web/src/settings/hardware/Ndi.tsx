// Réglages › NDI : en deux onglets, comme les flux réseau. Sources · reçues : la bibliothèque, le
// réseau NDI et les sources vues (avec leur aperçu). Destinations · envoyées : les flux du serveur
// que le Core envoie en NDI (celui qu'une appli écrit, ou une entrée SDI, ST 2110, réseau).
import { useState } from 'react';
import { Network as NetIcon, Radio, RefreshCw, Search, Send, Trash2 } from 'lucide-react';
import { Badge, Card, Dropdown, Empty, Field, FieldGrid, PageHead, SubTabs, Switch, confirmDialog, t, tn } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { HwSaveBar, useHardware } from './common';
import { Preview, Tile } from './Inputs';
import { useMounted, usePoll, useRepeat } from '../../poll';
import { nicOptions } from './Hardware';
import { editHw, type NdiOutput } from './store';
import { useRememberedTab } from '../../remember';

const enc = encodeURIComponent;

interface OutStatus {
  state: 'starting' | 'live' | 'black' | 'error';
  format?: string | null;
  frames: number;
  connections?: number | null;
  audio: boolean;
  channels: number;
  error?: string | null;
}

interface OutputsView {
  outputs: (NdiOutput & { flow: string; status?: OutStatus | null; mxlFlow?: string })[];
  sources: { flow: string; label: string; kind: string; output?: string }[];
  on: boolean;
  mxl: boolean;
  sendError?: string | null;
}

/** NDI : `only` montre une partie seule (Sources, Destinations, ou Matériel : la bibliothèque et le réseau NDI). */
export function NdiPage({ only }: { only?: 'sources' | 'destinations' | 'settings' } = {}) {
  const hw = useHardware();
  const [tab0, setTab] = useRememberedTab<'sources' | 'destinations'>('ndi', 'sources', ['sources', 'destinations'] as const);
  const tab = only ?? tab0;
  const view = usePoll<OutputsView>('/api/hardware/ndi/outputs', tab === 'destinations' ? 1000 : 5000);
  if (!hw) return null;
  const [snap, draft] = hw;
  const outs = draft.ndiOutputs ?? [];
  return (
    <>
      <PageHead title={only === 'sources' ? t('NDI sources') : only === 'destinations' ? t('NDI destinations') : 'NDI'} sub={snap.ndi.path ? `${t('NDI library')}${snap.ndi.version ? ` · ${snap.ndi.version}` : ''}` : t('NDI library not installed')} />
      {!only && <SubTabs<'sources' | 'destinations'>
        items={[
          { id: 'sources', label: t('Sources · received') },
          { id: 'destinations', label: t('Destinations · sent'), count: outs.length },
        ]}
        value={tab0}
        onChange={setTab}
      />}

      {(tab === 'sources' || tab === 'settings') && (
        <>
          {tab !== 'sources' || !only ? (
          <>
          <Card icon={<Radio size={16} />} title={t('NDI library')}>
            {snap.ndi.path ? (
              <div className="core-service">
                <Badge tone="ok">{t('Installed')}</Badge>
                <span className="st-mono st-muted">{snap.ndi.path}</span>
              </div>
            ) : (
              <p className="st-muted core-note">{t('The NDI library (libndi) is not installed: the installer sets it up, after its licence is accepted.')}</p>
            )}
          </Card>
          <Card icon={<NetIcon size={16} />} title={t('NDI network')}>
            <FieldGrid>
              <Field label={t('Interface')} hint={t('Also set in Network.')} group>
                <Dropdown value={draft.network.ndi} options={nicOptions(snap.nics)} onChange={(v) => editHw((x) => void (x.network.ndi = v))} />
              </Field>
              <Field label={t('Discovery server')} hint={t('Empty: the sources announce themselves (mDNS).')}>
                <input className="st-mono" value={draft.ndi.discovery} placeholder="10.0.0.2" onChange={(e) => editHw((x) => void (x.ndi.discovery = e.target.value))} />
              </Field>
              <Field label={t('Machine name')} hint={t('Receivers see “NAME (source)”.')}>
                <input value={draft.ndi.machine} placeholder={t('The computer’s')} onChange={(e) => editHw((x) => void (x.ndi.machine = e.target.value))} />
              </Field>
            </FieldGrid>
          </Card>
          </>
          ) : null}
          {tab === 'sources' && (snap.ndi.path ? <NdiSources /> : <p className="core-warn">{t('The NDI library (libndi) is not installed: the installer sets it up, after its licence is accepted.')}</p>)}
        </>
      )}

      {tab === 'destinations' && (
        <>
          {view && !view.on && <p className="core-warn">{t('NDI is off in Features: nothing is sent.')}</p>}
          {view?.on && view.sendError && outs.some((o) => o.enabled) && <p className="core-warn">{t('Nothing is sent in NDI: {why}', { why: friendly(view.sendError) })}</p>}
          {view && !view.mxl && outs.length > 0 && <p className="core-warn">{t('MXL is not available: the NDI destinations need it.')}</p>}
          {outs.length === 0 ? (
            <Empty icon={Send} text={t('No NDI destination: the apps open their own NDI sources.')} />
          ) : (
            <div className="core-inputs">
              {outs.map((o) => {
                const live = view?.outputs.find((x) => x.id === o.id);
                // Le statut n'est juste que pour ce qui est enregistré (pas un brouillon renommé).
                const st = live && live.name === o.name ? live.status : null;
                const sub = [st?.format, st?.audio ? tn(st.channels, '{n} audio channel', '{n} audio channels') : st ? t('no sound') : null].filter(Boolean).join(' · ');
                return (
                  <Tile
                    key={o.id || o.name}
                    pic={<Preview src={`/api/hardware/ndi/outputs/${enc(o.id)}/preview.jpg`} on={st?.state === 'live'} empty={st?.state === 'black' ? t('Black and silence') : o.enabled ? t('No picture') : t('Off')} />}
                    head={
                      <>
                        <strong className="core-input-wire">{o.name}</strong>
                        <Badge tone="accent">{o.app ? t('Sent by {app}', { app: o.app }) : t('Set by hand (former)')}</Badge>
                        {!o.enabled ? <Badge>{t('Cut')}</Badge> : stateBadge(st)}
                      </>
                    }
                    sub={sub}
                    error={o.enabled && st?.error ? friendly(st.error) : null}
                    foot={
                      <div className="core-stream-foot">
                        <span className="st-muted">
                          {st?.connections != null ? tn(st.connections, '{n} receiver connected', '{n} receivers connected') : o.groups ? t('Groups: {groups}', { groups: o.groups }) : t('Public group')}
                        </span>
                        {!o.source && live?.mxlFlow && (
                          <span className="st-muted">
                            {t('MXL flow written by the app:')} <span className="st-mono">{live.mxlFlow}</span>
                          </span>
                        )}
                        <span className="core-stream-actions">
                          <Switch checked={o.enabled} onChange={(on) => editHw((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).map((y) => (y.id === o.id ? { ...y, enabled: on } : y))))} />
                          <button
                            type="button"
                            className="st-icon-btn ghost"
                            title={t('Delete')}
                            onClick={async () => {
                              if (await confirmDialog({ title: t('Delete {name}?', { name: o.name }), confirm: t('Delete'), danger: true })) {
                                editHw((x) => void (x.ndiOutputs = (x.ndiOutputs ?? []).filter((y) => y.id !== o.id)));
                              }
                            }}
                          >
                            <Trash2 size={14} />
                          </button>
                        </span>
                      </div>
                    }
                  />
                );
              })}
            </div>
          )}
        </>
      )}

      <HwSaveBar />
    </>
  );
}

function stateBadge(st: OutStatus | null | undefined) {
  switch (st?.state) {
    case 'live':
      return <Badge tone="ok">{t('On air')}</Badge>;
    case 'black':
      return <Badge tone="warn">{t('Black on air')}</Badge>;
    case 'error':
      return <Badge tone="bad">{t('Error')}</Badge>;
    default:
      return <Badge>{st ? t('Starting…') : t('Not saved')}</Badge>;
  }
}

function NdiSources() {
  const [sources, setSources] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [looking, setLooking] = useState(false);
  const mounted = useMounted();
  // `alive` : faux une fois la page quittée (ou la recherche régulière arrêtée) ; rien ne change alors.
  const look = async (alive: () => boolean = mounted) => {
    setLooking(true);
    try {
      const r = await api<{ sources: string[] }>('GET', '/api/hardware/ndi/sources');
      if (alive()) {
        setSources((cur) => (JSON.stringify(cur) === JSON.stringify(r.sources) ? cur : r.sources));
        setError(null);
      }
    } catch (e) {
      if (alive()) setError(friendly(e));
    }
    if (mounted()) setLooking(false);
  };
  useRepeat('ndi', 10000, (alive) => look(alive));
  return (
    <Card
      icon={<Search size={16} />}
      title={sources ? tn(sources.length, '{n} visible source', '{n} visible sources') : t('Visible sources')}
      actions={
        <button type="button" className="st-btn small" disabled={looking} onClick={() => void look()}>
          <RefreshCw size={13} className={looking ? 'st-spin' : undefined} /> {t('Look again')}
        </button>
      }
    >
      {error && <p className="core-warn">{error}</p>}
      {sources === null ? (
        <span className="st-muted">{t('Looking…')}</span>
      ) : sources.length === 0 ? (
        <span className="st-muted">{t('No source seen')}</span>
      ) : (
        <div className="core-inputs">
          {sources.map((name) => {
            const m = /^(.*?) \((.*)\)$/.exec(name);
            return (
              <Tile
                key={name}
                source={`ndi-in/${name}`}
                pic={<Preview src={`/api/hardware/ndi/${enc(name)}/preview.jpg`} on empty={t('No picture')} />}
                head={<strong>{m ? m[2] : name}</strong>}
                sub={m ? m[1] : undefined}
                foot={null}
              />
            );
          })}
        </div>
      )}
    </Card>
  );
}
