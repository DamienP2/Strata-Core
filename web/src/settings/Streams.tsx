// Les fenêtres des flux IP, demandées par la liste : les sources (SRT, RTMP, RTSP, HLS, UDP…) que le
// Core reçoit et met en MXL pour les plugins, et les destinations qu'il encode et envoie (YouTube, un
// CDN SRT, du HLS ou un lecteur HTML5 servis par le Core…). Ce qui alimente une destination (un
// plugin, à qui elle est alors réservée, ou une source) se relie dans le Routage.
//
// Ici, la page ; dans streams/ : ce que dit le Core (model.ts), les protocoles et leurs champs
// (proto.tsx), les fenêtres (windows.tsx), « Nouvelle entrée » (NewStream.tsx) et YouTube
// (Youtube.tsx).
import { useMemo, useState } from 'react';
import { t, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { refreshSources } from './SourceIdentity';
import { deleteFlow } from './deleteFlow';
import { useDestsPoll } from './hardware/Dest';
import { useResource } from '../resource';
import { usePending } from '../changes/store';
import { cleanStreams } from '../changes/kinds';
import { useAsked } from './flowAsk';
import { NO_YOUTUBE, type Input, type Output, type StreamsView, type YoutubeCfg } from './streams/model';
import { NewStream, type Tab } from './streams/NewStream';
import { InWindow, OutModal, OutputEditor, slug } from './streams/windows';
import { YoutubeEditor } from './streams/Youtube';

type Doc = { inputs: Input[]; outputs: Output[]; youtube: YoutubeCfg };

/** Flux réseau : les fenêtres des sources ou des destinations. */
export function StreamsPage({ only }: { only: 'sources' | 'destinations' }) {
  // Les fenêtres : un flux ouvert, un nouveau, les réglages YouTube.
  const [adding, setAdding] = useState(false);
  const [opened, setOpened] = useState<string | null>(null);
  const [editOut, setEditOut] = useState<Output | null>(null);
  const [yt, setYt] = useState(false);
  // Le type d'une nouvelle entrée, gardé d'une création à l'autre.
  const [newType, setNewType] = useState<Tab>('srt');
  // Relus chaque seconde (leur état), et aussitôt quand un flux change ailleurs ; aucune
  // fenêtre ouverte : rien à lire.
  const idle = !opened && !adding && !editOut && !yt;
  const res = useResource<StreamsView>(idle ? null : '/api/streams', 'streams', { ms: 1000 });
  // Les réglages des flux attendent l'enregistrement (en haut) ; leur état suit le serveur.
  const server = useMemo(() => (res.data ? (cleanStreams(res.data as never) as unknown as Doc) : null), [res.data]);
  const d = usePending<Doc>('streams', '', server);
  const data = useMemo(() => {
    const v = res.data;
    if (!v || !d.view || d.view === server) return v;
    const st = <T extends { id: string }>(list: T[], x: T) => ({ ...list.find((y) => y.id === x.id), ...x });
    return { ...v, inputs: d.view.inputs.map((x) => st(v.inputs, x)), outputs: d.view.outputs.map((x) => st(v.outputs, x)), youtube: d.view.youtube };
  }, [res.data, d.view, server]);
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const out = only === 'destinations';
  useAsked('ip', out ? 'out' : 'in', (a) => {
    if (a.yt) setYt(true);
    else if (a.add) {
      if (out) setEditOut({ id: '', name: '', enabled: false, source: '', format: '', videoKbps: 6000, audioKbps: 192, encoder: 'auto', codec: 'h264', url: 'rtmp://', key: '' });
      else setAdding(true);
    } else if (a.id) setOpened(a.id);
  });
  useDestsPoll(!idle);
  if (!data) return null;
  const onOf = (o: Output) => pending[o.id] ?? o.enabled;
  const openIn = out ? undefined : data.inputs.find((x) => x.id === opened);
  const openOut = out ? data.outputs.find((x) => x.id === opened) : undefined;

  /** À l'antenne / coupée : montré aussitôt, remis comme avant si refusé. */
  const toggle = async (id: string, on: boolean) => {
    // Pas encore enregistrée : rien à basculer.
    if (!server?.outputs.some((y) => y.id === id)) return;
    setPending((p) => ({ ...p, [id]: on }));
    try {
      await api('PUT', '/api/flows/enable', { node: `d:${id}`, enabled: on });
      await res.reload().catch(() => {});
      void refreshSources();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setPending(({ [id]: _, ...rest }) => rest);
    }
  };
  /** Un changement en attente (enregistré en haut). */
  const save = async (fn: (cur: StreamsView) => StreamsView) => {
    d.edit((x) => Object.assign(x, cleanStreams(fn(x as unknown as StreamsView) as never)));
    return true;
  };
  const idsOf = (d: StreamsView) => [...d.inputs.map((x) => x.id), ...d.outputs.map((x) => x.id)];
  const remove = async (kind: 'inputs' | 'outputs', id: string) => {
    const ok = await deleteFlow(kind === 'inputs' ? `s:stream-in/${id}` : `d:${id}`);
    if (ok) setOpened(null);
    return ok;
  };

  return (
    <>
      {adding && <NewStream type={newType} onType={setNewType} data={data} onClose={() => setAdding(false)} onCreate={(v) => void save((cur) => ({ ...cur, inputs: [...cur.inputs, { ...v, id: slug(v.name, idsOf(cur)) }] })).then(() => setAdding(false))} />}
      {openIn && (
        <InWindow
          key={openIn.id}
          x={openIn}
          base={(server?.inputs as Input[] | undefined)?.find((y) => y.id === openIn.id)}
          onClose={() => setOpened(null)}
          onSave={(v) => save((cur) => ({ ...cur, inputs: cur.inputs.map((y) => (y.id === v.id ? { ...y, url: v.url, opts: v.opts, gate: v.gate } : y)) }))}
          onDelete={() => remove('inputs', openIn.id)}
          onDuplicate={async () => {
            let id = '';
            if (await save((cur) => {
              id = slug(t('{name} (copy)', { name: openIn.name }), idsOf(cur));
              return { ...cur, inputs: [...cur.inputs, { ...openIn, id, name: t('{name} (copy)', { name: openIn.name }), enabled: false, relayPort: 0, status: undefined }] };
            }))
              setOpened(id);
          }}
        />
      )}
      {openOut && (
        <OutModal
          key={openOut.id}
          o={openOut}
          base={(server?.outputs as Output[] | undefined)?.find((y) => y.id === openOut.id)}
          on={onOf(openOut)}
          busy={openOut.id in pending}
          onToggle={(on) => void toggle(openOut.id, on)}
          onSave={(v) => void save((cur) => ({ ...cur, outputs: cur.outputs.map((y) => (y.id === v.id ? { ...v, enabled: y.enabled } : y)) }))}
          onClose={() => setOpened(null)}
          onDelete={() => remove('outputs', openOut.id)}
        />
      )}
      {editOut && (
        <OutputEditor
          value={editOut}
          onClose={() => setEditOut(null)}
          onSave={async (v) => {
            const ok = await save((cur) => {
              const outputs = [...cur.outputs];
              outputs.push({ ...v, id: slug(v.name, idsOf(cur)) });
              return { ...cur, outputs };
            });
            if (ok) setEditOut(null);
          }}
        />
      )}
      {yt && (
        <YoutubeEditor
          value={{ ...NO_YOUTUBE, ...(data.youtube ?? {}) }}
          base={{ ...NO_YOUTUBE, ...((server?.youtube as YoutubeCfg | null) ?? {}) }}
          ytdlp={data.ytdlp ?? null}
          onClose={() => setYt(false)}
          onSave={async (y) => {
            if (await save((cur) => ({ ...cur, youtube: y }))) setYt(false);
          }}
        />
      )}
    </>
  );
}
