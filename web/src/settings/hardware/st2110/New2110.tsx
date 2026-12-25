// Flux › 2110 : « Nouvelle entrée » et « Nouvelle sortie » (les essences, le réseau, les adresses).
import { useState } from 'react';
import { Plus, Waves, X } from 'lucide-react';
import { Dot, Dropdown, Segmented, t, Table } from '@strata/ui';
import { editHw, type Flow, type HwConfig } from '../store';
import { NewFlowModal, Row, Sep } from '../../NewFlow';
import { address, DEFAULT_CONVENTION, firstNum, partOf, portOf, type Convention, type Slot } from '../multicast';
import { CHANNELS, slug } from './form';
import { FORMATS, groupOf, ORDER, type Dir } from './model';

type Net = 'ab' | 'a' | 'b';

/** Une ligne du tableau des adresses : l'essence, son genre, son rang parmi ce genre. */
interface AddrRow {
  key: string;
  essence: Flow['essence'];
  f: number;
}

const SLOT: Record<string, Slot> = { v: 'video', a1: 'audio1', a2: 'audio2', d: 'anc' };

const rowsOf = (anc: boolean): AddrRow[] => [
  { key: 'v', essence: 'video', f: 1 },
  { key: 'a1', essence: 'audio', f: 1 },
  { key: 'a2', essence: 'audio', f: 2 },
  ...(anc ? [{ key: 'd', essence: 'data' as const, f: 1 }] : []),
];

const rowName = (r: AddrRow) => (r.essence === 'video' ? t('Video') : r.essence === 'data' ? 'ANC' : t('Audio {n}', { n: r.f }));

/** L'adresse d'une essence du flux `n` du Core d'après la convention (`k` : 1 réseau A, 2 B). */
const planned = (c: Convention, r: AddrRow, k: 1 | 2, n: number) => address(c, SLOT[r.key], partOf(r.essence), k === 1 ? 'a' : 'b', c.core, n) ?? '';

/** Ce qu'on attend d'un récepteur : « 239.21.x.x:20000 ». */
const hint = (c: Convention, r: AddrRow, k: 1 | 2) => `${c.prefix}.${(r.essence === 'video' ? c.e.video : r.essence === 'data' ? c.e.data : c.e.audio) * 10 + (k === 1 ? c.r.a : c.r.b)}.x.x:${portOf(c, partOf(r.essence))}`;

const okAddr = (a: string) => /^\d+\.\d+\.\d+\.\d+:\d{1,5}$/.test(a.trim()) && Number(a.trim().split(':')[1]) > 0 && Number(a.trim().split(':')[1]) < 65536;

/** Le tableau des adresses : une ligne par essence, une colonne par réseau. */
function AddrTable({ rows, net, value, onChange, placeholder }: { rows: AddrRow[]; net: Net; value: Record<string, string>; onChange: (k: string, v: string) => void; placeholder?: (r: AddrRow, n: 1 | 2) => string }) {
  const cols = ([1, 2] as const).filter((n) => (n === 1 ? net !== 'b' : net !== 'a'));
  return (
    <Table className="fx-addr">
      <thead>
        <tr>
          <th />
          {cols.map((n) => (
            <th key={n}>
              <em className={n === 1 ? 'core-net-r' : 'core-net-b'}>{n === 1 ? 'A' : 'B'}</em>
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.key}>
            <td>{rowName(r)}</td>
            {cols.map((n) => (
              <td key={n}>
                <input className="st-mono" value={value[`${r.key}${n}`] ?? ''} placeholder={placeholder?.(r, n)} aria-invalid={!!value[`${r.key}${n}`] && !okAddr(value[`${r.key}${n}`])} onChange={(e) => onChange(`${r.key}${n}`, e.target.value.trim())} />
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </Table>
  );
}

/** Les préconfigurations d'une entrée : ses essences (`c` : les canaux d'un son). */
interface Part {
  essence: Flow['essence'];
  c: number;
}

const V: Part = { essence: 'video', c: 0 };
const A4: Part = { essence: 'audio', c: 4 };
const D: Part = { essence: 'data', c: 0 };

const PRESETS: { value: string; parts: Part[] }[] = [
  { value: 'full', parts: [V, A4, A4, D] },
  { value: 'av', parts: [V, A4] },
  { value: 'video', parts: [V] },
  { value: 'audio', parts: [A4] },
];

const partsKey = (l: Part[]) => l.map((x) => `${x.essence}${x.c}`).join();

/** Les essences d'une nouvelle entrée : une préconfiguration, qu'on ajuste. */
function PartList({ parts, onChange }: { parts: Part[]; onChange: (l: Part[]) => void }) {
  let audio = 0;
  return (
    <div className="fx-full core-es-new">
      {parts.map((x, i) => (
        <div key={i} className="core-es">
          <Dot />
          <span>
            <b>{x.essence === 'video' ? t('Video') : x.essence === 'data' ? 'ANC' : t('Audio {n}', { n: ++audio })}</b> <small>{x.essence === 'video' ? '2110-20' : x.essence === 'data' ? '2110-40' : '2110-30'}</small>
          </span>
          {x.essence === 'audio' ? <Dropdown value={String(x.c)} options={CHANNELS.map((n) => ({ value: String(n), label: t('{n} ch', { n }) }))} onChange={(v) => onChange(parts.map((y, k) => (k === i ? { ...y, c: Number(v) } : y)))} /> : <span />}
          <button type="button" className="st-icon-btn ghost" title={t('Remove')} aria-label={t('Remove')} disabled={parts.length === 1} onClick={() => onChange(parts.filter((_, k) => k !== i))}>
            <X size={14} />
          </button>
        </div>
      ))}
      <div className="core-ess-tools core-es-add">
        {[V, A4, D]
          .filter((k) => k.essence === 'audio' || !parts.some((x) => x.essence === k.essence))
          .map((k) => (
            <button key={k.essence} type="button" className="st-btn small" onClick={() => onChange([...parts, k].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]))}>
              <Plus size={13} /> {k.essence === 'video' ? t('Video') : k.essence === 'audio' ? t('Audio') : 'ANC'}
            </button>
          ))}
      </div>
    </div>
  );
}

/** Un nouveau sender (une vidéo, deux sons et une ANC, aux adresses de la convention) ou receiver
 * (son nom et ses essences : sans adresse, il ne reçoit rien et attend d'être branché, par NMOS ou
 * dans sa fenêtre). */
export function New2110({ dir, draft, onClose }: { dir: Dir; draft: HwConfig; onClose: () => void }) {
  const input = dir === 'input';
  const media2 = !!draft.network.media2;
  const [name, setName] = useState('');
  const [format, setFormat] = useState('1080p50');
  const [channels, setChannels] = useState(8);
  const [parts, setParts] = useState<Part[]>(PRESETS[0].parts);
  const [net, setNet] = useState<Net>(media2 ? 'ab' : 'a');
  const conv = draft.convention ?? DEFAULT_CONVENTION;
  const [n] = useState(() => firstNum(draft.flows));
  // Les adresses d'un sender, par essence et réseau (`v1`, `a22`…) : celles de la convention.
  const [addr, setAddr] = useState<Record<string, string>>(() => {
    const m: Record<string, string> = {};
    for (const r of rowsOf(true)) for (const k of [1, 2] as const) m[`${r.key}${k}`] = planned(conv, r, k, n);
    return m;
  });
  const rows = rowsOf(true);
  const cols = ([1, 2] as const).filter((k) => (k === 1 ? net !== 'b' : net !== 'a'));
  const used = rows.flatMap((r) => cols.map((k) => addr[`${r.key}${k}`] ?? ''));
  const valid = !!name.trim() && (input || (used.every(okAddr) && rows.every((r) => cols.every((k) => !!addr[`${r.key}${k}`]))));
  const create = () => {
    const taken = new Set(draft.flows.map(groupOf).concat(draft.flows.map((f) => f.id)));
    let gid = slug(name);
    for (let k = 2; taken.has(gid); k++) gid = `${slug(name)}-${k}`;
    const ids = new Set(taken);
    const idFor = (stem: string) => {
      let id = stem;
      for (let k = 2; ids.has(id); k++) id = `${stem}${k}`;
      ids.add(id);
      return id;
    };
    const stemOf = (e: Flow['essence'], first: boolean) => (e === 'video' || first ? gid : `${gid}-${e === 'audio' ? 'audio' : 'anc'}`);
    const base = { group: gid, name: name.trim(), direction: dir, payloadType: 0, bits: 24, ptimeUs: 1000, label: '', pacing: '' as const, codec: '' as const, bpp: 0, nmosAddresses: false };
    // Reçu : ses essences sans adresse ; chacune reçoit dès qu'elle est branchée.
    const legA = (r: AddrRow) => (input ? '0.0.0.0:0' : addr[`${r.key}${net === 'b' ? 2 : 1}`] || '0.0.0.0:0');
    const made: (AddrRow & { c?: number })[] = input ? parts.map((x, i) => ({ key: String(i), essence: x.essence, f: 1, c: x.c })) : rows;
    const flows: Flow[] = made.map((r, i) => ({
      ...base,
      id: idFor(stemOf(r.essence, i === 0)),
      essence: r.essence,
      red: legA(r),
      blue: !input && net === 'ab' ? addr[`${r.key}2`] || null : null,
      port: net === 'b' && !input ? 2 : 1,
      format: input || r.essence === 'audio' ? '' : format,
      channels: input ? r.c || 2 : r.essence === 'audio' ? channels : 2,
      ...(input ? {} : { num: n }),
      enabled: false,
      source: null,
      sourceBlue: null,
    }));
    editHw((x) => void (x.flows = [...x.flows, ...flows]));
    onClose();
  };
  return (
    <NewFlowModal title={input ? t('New input') : t('New output')} sub="2110" icon={<Waves size={16} />} valid={valid} onClose={onClose} onCreate={create}>
      <Row label={t('Name')}>
        <input value={name} placeholder={t('Name of the flow')} onChange={(e) => setName(e.target.value)} autoFocus />
      </Row>
      {input && (
        <>
          <Row label={t('Configuration')}>
            <Segmented<string>
              value={PRESETS.find((x) => partsKey(x.parts) === partsKey(parts))?.value ?? ''}
              onChange={(v) => setParts(PRESETS.find((x) => x.value === v)?.parts ?? parts)}
              options={[
                { value: 'full', label: t('Complete') },
                { value: 'av', label: t('Video + audio') },
                { value: 'video', label: t('Video') },
                { value: 'audio', label: t('Audio') },
              ]}
            />
          </Row>
          <PartList parts={parts} onChange={setParts} />
        </>
      )}
      {!input && (
        <>
          <Row label={t('Format')}>
            <Dropdown value={format} options={FORMATS.map((x) => ({ value: x, label: x }))} onChange={setFormat} />
          </Row>
          <Row label={t('Audio')}>
            <Dropdown value={String(channels)} options={[2, 4, 8, 16].map((c) => ({ value: String(c), label: t('2 × {n} channels', { n: c }) }))} onChange={(v) => setChannels(Number(v))} />
          </Row>
          {media2 && (
            <Row label={t('Networks')}>
              <Segmented<Net> value={net} onChange={setNet} options={[{ value: 'ab', label: 'A + B' }, { value: 'a', label: 'A' }, { value: 'b', label: 'B' }]} />
            </Row>
          )}
          <Sep />
          <div className="fx-full">
            <AddrTable rows={rows} net={net} value={addr} onChange={(k, v) => setAddr({ ...addr, [k]: v })} placeholder={(r, k) => hint(conv, r, k)} />
          </div>
        </>
      )}
    </NewFlowModal>
  );
}
