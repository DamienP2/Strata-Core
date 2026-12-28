// Les flux IP : la fenêtre d'une source, celle d'une destination, et « Nouvelle sortie ».
import { useState } from 'react';
import { ArrowUpFromLine, Copy, ExternalLink } from 'lucide-react';
import { Dropdown, Field, FieldGrid, formatNumber, Modal, NumberField, Switch, t } from '@strata/ui';
import { friendly } from '../../errors';
import { Preview } from '../hardware/Inputs';
import { FlowLine } from '../FlowCard';
import { BandModal, EssenceTable } from '../FlowBand';
import { SourceWindow } from '../SourceWindow';
import { DestSwitch, FeedBlock } from '../hardware/Dest';
import { differs, hidden, Marked, windowMarks } from '../../changes/Marks';
import { FluidityLine } from '../hardware/Fluidity';
import { enc, full, HlsVariant, kindOf, MASK, proto, ProtoFields, SERVED, type Kind } from './proto';
import { useResource } from '../../resource';
import type { GatesView } from '../gateDoc';
import { CopyValue } from '../NewFlow';
import { closings, codec, settling, stateOf, toGive, type Input, type Output, type ProtoOpts } from './model';

const IN_KINDS: Kind[] = ['srt', 'rtmp', 'rtmps', 'rtsp', 'https', 'youtube', 'udp', 'rtp', 'rist'];
const OUT_KINDS: Kind[] = ['srt', 'rtmp', 'rtmps', 'udp', 'rtp', 'rist', 'hls', 'html5'];
const codecName = (c: unknown) => (c === 'hevc' ? 'HEVC' : c === 'hevc10' ? t('HEVC 10-bit') : 'H.264');
const encoderName = (e: unknown, hevc: boolean) => (e === 'auto' ? t('Auto (GPU)') : e === 'nvenc' ? 'NVENC' : e === 'vaapi' ? 'VA-API' : hevc ? 'x265' : 'x264');
const OUT_FORMATS = ['1080p25', '1080p50', '1080p59.94', '720p50', '720p59.94', '2160p25', '2160p50'];

/** L'identifiant que prendra une destination nommée ainsi (sans les autres) : l'adresse proposée. */
const slugOf = (name: string) => slug(name, []);

/** Un identifiant d'après le nom : « Caméra 2 » → « camera-2 ». */
export function slug(name: string, taken: string[]): string {
  const base =
    name
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 40) || 'flux';
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** L'image d'une source, son format en surimpression. */
function inPic(x: Input) {
  const st = x.status;
  const wait = x.enabled && settling(st);
  return (
    <Preview src={`/api/streams/inputs/${enc(x.id)}/preview.jpg`} on={st?.state === 'running'} empty={x.enabled ? t('No picture') : t('Cut')} wait={wait ? t('Reception in progress') : null}>
      {st?.state === 'running' && st.format && <span className="core-fm-fmt">{st.format}</span>}
    </Preview>
  );
}

function inView(x: Input) {
  const st = x.status;
  const wait = x.enabled && settling(st);
  const reserve = st?.state === 'running' && st.reserveMs != null ? t('{n} s ahead', { n: (st.reserveMs / 1000).toFixed(0) }) : null;
  const state = !x.enabled ? { text: t('Cut') } : wait ? { text: t('Reception in progress') } : stateOf(st?.state, t('Receiving'));
  const from = [proto(x.url), st?.format, st?.state === 'running' ? `${st.fps} ${t('fps')}` : null, reserve].filter(Boolean).join(' · ');
  // Ses essences : ce qui est reçu (vidéo, son), sinon la vidéo attendue.
  const parts = (st?.state === 'running' && st.source?.length ? st.source : ['Video: ']).map((d, i) => ({ key: String(i), name: /^Audio/.test(d) ? t('Audio') : t('Video'), what: codec(d) || undefined }));
  return { st, state, from, parts };
}

/** La fenêtre d'une source IP : son adresse et les réglages de son protocole, directement. */
export function InWindow({ x, base, onClose, onSave, onDelete, onDuplicate }: { x: Input; base?: { url: string; opts?: ProtoOpts; gate?: Input['gate'] }; onClose: () => void; onSave: (v: Input) => Promise<boolean>; onDelete: () => Promise<unknown> | void; onDuplicate: () => void }) {
  const v = inView(x);
  const [d, setD] = useState<Input>(x);
  const gates = useResource<GatesView>(x.gate ? '/api/gates' : null, 'gates', { quiet: true }).data?.gates;
  const by = x.gate && gates?.find((g) => g.id === x.gate?.id);
  const give = by && toGive(x, by.domain || by.host);
  const set = <K extends keyof Input>(k: K, val: Input[K]) => setD((cur) => ({ ...cur, [k]: val }));
  return (
    <SourceWindow
      k={`stream-in/${x.id}`}
      name={x.name}
      tag={[`IP · ${proto(x.url)}`, by?.name].filter(Boolean).join(' · ')}
      tone={v.state.tone}
      state={v.state.text}
      media={inPic(x)}
      info={
        <>
          {v.from && <FlowLine label={t('Received')}>{v.from}</FlowLine>}
          {v.st?.state === 'running' && v.parts.map((p) => p.what && <FlowLine key={p.key} label={p.name}>{p.what}</FlowLine>)}
          {x.relayUrl && (
            <FlowLine label={t('Original')}>
              <span className="st-mono">{x.relayUrl}</span>
            </FlowLine>
          )}
          {give && (
            <>
              <FlowLine label={t('To give')}>
                <CopyValue value={give.address} />
              </FlowLine>
              {give.key && (
                <FlowLine label={t('Key')}>
                  <CopyValue value={give.key} />
                </FlowLine>
              )}
              {give.password && (
                <FlowLine label={t('Password')}>
                  <CopyValue value={give.password} />
                </FlowLine>
              )}
            </>
          )}
          {x.enabled && x.closesAt ? <FlowLine label={t('Closes')}>{new Date(x.closesAt * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}</FlowLine> : null}
          {x.enabled && (x.gateError || v.st?.error) && <p className="core-warn core-fm-err">{friendly(x.gateError || v.st?.error || '')}</p>}
        </>
      }
      limits="stream"
      valid={!!d.url.trim()}
      more={[{ label: t('Duplicate'), icon: <Copy size={14} />, onClick: onDuplicate }]}
      onSave={() => onSave(d)}
      onDelete={onDelete}
      onClose={onClose}
    >
      <ProtoFields url={d.url} opts={d.opts ?? {}} output={false} kinds={IN_KINDS} base={base && { url: base.url, opts: base.opts ?? {} }} onUrl={(u) => set('url', u)} onOpts={(o) => set('opts', o)} />
      {/^https?:\/\//.test(d.url) && d.url.includes('.m3u8') && (
        <HlsVariant
          url={d.url}
          value={d.opts?.hlsVariant ?? ''}
          onChange={(h) => set('opts', { ...(d.opts ?? {}), hlsVariant: h })}
          changed={base ? differs(d.opts?.hlsVariant ?? '', base.opts?.hlsVariant ?? '', (h) => set('opts', { ...(d.opts ?? {}), hlsVariant: h }), (h) => (h ? t('Variant {n}', { n: Number(h) + 1 }) : t('The best (highest bit rate)'))) : undefined}
        />
      )}
      {d.gate && (
        <Field label={t('Closes')} group changed={base ? differs(d.gate.hours, base.gate?.hours ?? d.gate.hours, (hours) => set('gate', { ...d.gate!, hours }), (h) => closings().find((c) => c.value === String(h))?.label ?? '') : undefined}>
          <Dropdown value={String(d.gate.hours)} options={closings()} onChange={(h) => set('gate', { ...d.gate!, hours: Number(h) })} />
        </Field>
      )}
    </SourceWindow>
  );
}

function outView(o: Output, on: boolean) {
  const st = o.status;
  const ds = st?.destinations[0];
  const state = !on ? { text: t('Cut') } : ds && ds.state !== 'running' ? stateOf(ds.state, '') : stateOf(st?.state, st?.live ? (ds && ds.kbps > 0 ? `${t('On air')} · ${Math.round(ds.kbps)} kb/s` : t('On air')) : t('Black on air'));
  const pic = <Preview src={`/api/streams/outputs/${enc(o.id)}/preview.jpg`} on={!!st?.live} empty={st && !st.live ? t('Black and silence') : on ? t('No picture') : t('Cut')} />;
  const addr = o.servedUrl ? full(o.servedUrl) : o.url;
  const video = [codecName(o.codec), st?.encoder?.toUpperCase(), o.format || st?.format, `${formatNumber(o.videoKbps / 1000, undefined, 1)} Mb/s`].filter(Boolean).join(' · ');
  const audio = `${o.audioKbps} kb/s`;
  const error = on ? (ds?.error ? friendly(ds.error) : st?.error ? friendly(st.error) : null) : null;
  return { st, state, pic, addr, video, audio, error };
}

export function OutModal({ o, base, on, busy, onToggle, onSave, onClose, onDelete }: { o: Output; base?: Output; on: boolean; busy: boolean; onToggle: (on: boolean) => void; onSave: (v: Output) => void; onClose: () => void; onDelete: () => Promise<unknown> | void }) {
  const v = outView(o, on);
  const st = v.st;
  const [d, setD] = useState<Output>(o);
  return (
    <BandModal
      name={o.name}
      dest={o.id}
      tone={v.state.tone}
      state={v.state.text}
      sw={<DestSwitch id={o.id} name={o.name} on={on} disabled={busy} onChange={onToggle} />}
      media={v.pic}
      onClose={onClose}
      onDelete={onDelete}
      onSave={() => onSave(d)}
      valid={outValid(d)}
      below={
        <>
          {st?.repeats || st?.drops ? <FlowLine label={t('Repeated / dropped')}>{`${st.repeats ?? 0} / ${st.drops ?? 0}`}</FlowLine> : null}
          <FluidityLine p={st?.fluidity} />
          <EssenceTable
            heads={[t('Address')]}
            rows={[
              {
                key: 'v',
                name: t('Video'),
                what: v.video,
                cells: [
                  {
                    tone: v.state.tone,
                    text: o.servedUrl ? (
                      <a href={o.servedUrl} target="_blank" rel="noreferrer">
                        {v.addr} <ExternalLink size={11} />
                      </a>
                    ) : (
                      v.addr
                    ),
                  },
                ],
              },
              { key: 'a', name: t('Audio'), what: v.audio, cells: [{ tone: v.state.tone, text: '—' }] },
            ]}
          />
          {v.error && <p className="core-warn core-fm-err">{v.error}</p>}
        </>
      }
    >
      <FeedBlock id={o.id} />
      <OutFields v={d} setV={setD} value={o} base={base} />
    </BandModal>
  );
}

/** Une nouvelle sortie IP (nom, protocole, adresse, format) ; sa source se relie dans le Routage. */
export function OutputEditor({ value, onClose, onSave }: { value: Output; onClose: () => void; onSave: (v: Output) => void }) {
  const [v, setV] = useState<Output>(value);
  const valid = outValid(v);
  return (
    <Modal
      title={t('New output')}
      icon={<ArrowUpFromLine size={16} />}
      wide
      onClose={onClose}
      onSubmit={() => valid && onSave(v)}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!valid}>
            {t('Create')}
          </button>
        </>
      }
    >
      <OutFields v={v} setV={setV} value={value} />
    </Modal>
  );
}

const outValid = (v: Output) => {
  const kind = kindOf(v.url);
  return !!(v.name.trim() && kind && (SERVED.includes(kind) || v.url.split('://')[1]?.trim()));
};

/** Les réglages d'une sortie IP : à sa création, et dans sa fenêtre. */
function OutFields({ v, setV, value, base }: { v: Output; setV: React.Dispatch<React.SetStateAction<Output>>; value: Output; base?: Output }) {
  const set = <K extends keyof Output>(k: K, x: Output[K]) => setV((cur) => ({ ...cur, [k]: x }));
  const ch = windowMarks<Output>(v, base, set);
  // HLS et HTML5 : lus par un navigateur, en H.264.
  const served = SERVED.includes(kindOf(v.url) as Kind);
  const hevc = !served && !!v.codec?.startsWith('hevc');
  return (
    <>
        <Field label={t('Name')} changed={ch('name')}>
          <input value={v.name} placeholder={t('YouTube, CDN…')} onChange={(e) => set('name', e.target.value)} />
        </Field>
        <ProtoFields
          url={v.url}
          opts={v.opts ?? {}}
          output
          kinds={OUT_KINDS}
          served={value.url === v.url ? value.servedUrl : null}
          base={base && { url: base.url, opts: base.opts ?? {} }}
          onUrl={(u) => set('url', u)}
          onOpts={(o) => set('opts', o)}
          extra={
            v.url === 'html5' ? (
              <FieldGrid two>
                <Field label={t('Web address')} changed={ch('path')}>
                  <div className="core-path">
                    <span className="st-mono st-muted">/output/</span>
                    <input className="st-mono" value={v.path ?? ''} placeholder={value.id || slugOf(v.name) || 'programme'} onChange={(e) => set('path', e.target.value.replace(/[^A-Za-z0-9_\-/]/g, ''))} />
                  </div>
                </Field>
                <Field label={t('Background')} group changed={ch('background', (b) => b || t('Transparent'))}>
                  <div className="core-bg">
                    <Switch checked={!v.background} onChange={(x) => set('background', x ? '' : '#000000')} label={t('Transparent')} />
                    {!!v.background && <input type="color" value={/^#[0-9a-fA-F]{6}$/.test(v.background) ? v.background : '#000000'} onChange={(e) => set('background', e.target.value)} aria-label={t('Background')} />}
                  </div>
                </Field>
              </FieldGrid>
            ) : (
              (v.url.startsWith('rtmp') || v.key) && (
                <Field label={t('Stream key')} changed={ch('key', hidden)}>
                  <input className="st-mono" type="password" autoComplete="off" value={v.key} onFocus={(e) => v.key === MASK && e.target.select()} onChange={(e) => set('key', e.target.value)} />
                </Field>
              )
            )
          }
        />
        <FieldGrid two>
          {!served && (
            <Field label={t('Codec')} group changed={ch('codec', codecName)}>
              <Dropdown value={v.codec ?? 'h264'} options={(['h264', 'hevc', 'hevc10'] as const).map((x) => ({ value: x, label: codecName(x) }))} onChange={(x) => set('codec', x as Output['codec'])} />
            </Field>
          )}
          <Field label={t('Encoder')} group changed={ch('encoder', (e) => encoderName(e, hevc))}>
            <Dropdown value={v.encoder} options={(['auto', 'nvenc', 'vaapi', 'x264'] as const).map((x) => ({ value: x, label: encoderName(x, hevc) }))} onChange={(x) => set('encoder', x as Output['encoder'])} />
          </Field>
          <div className={served ? undefined : 'core-wide'}>
            <Field label={t('Video sent')} group changed={ch('format', (f) => f || t('As the source'))}>
              <Dropdown value={v.format} options={[{ value: '', label: t('As the source') }, ...OUT_FORMATS.map((x) => ({ value: x, label: x }))]} onChange={(x) => set('format', x)} />
            </Field>
          </div>
          <Marked changed={ch('videoKbps', (n) => `${n} kb/s`)}>
            <NumberField label={t('Video bitrate')} value={v.videoKbps} onChange={(x) => set('videoKbps', x)} step={500} min={300} max={100000} suffix="kb/s" />
          </Marked>
          <Marked changed={ch('audioKbps', (n) => `${n} kb/s`)}>
            <NumberField label={t('Audio bitrate')} value={v.audioKbps} onChange={(x) => set('audioKbps', x)} step={32} min={32} max={512} suffix="kb/s" />
          </Marked>
        </FieldGrid>
    </>
  );
}
