// Flux › 2110 : le formulaire d'un flux (ses essences, leurs adresses, un SDP collé), dans sa fenêtre.
import { Fragment, useEffect, useRef, useState } from 'react';
import { ChevronDown, FileText, Plus, X } from 'lucide-react';
import { ChangeTag, Dot, Dropdown, Field, FieldGrid, Segmented, Switch, t, tn, toast, Was, type FieldChange } from '@strata/ui';
import { differs, Marked } from '../../../changes/Marks';
import { ApiError } from '../../../api';
import { friendly } from '../../../errors';
import { featureOn, loadFeatures, useFeatures } from '../../Features';
import { editHw, useHw, type Flow, type HwConfig, type Nic } from '../store';
import { mergeForm, undoForm } from '../flowMerge';
import { DEFAULT_CONVENTION, firstNum, legsFor, partOf, type Slot } from '../multicast';
import { FORMATS, groupOf, legTone, ORDER, split, type Dir, type FlowIo, type Tone } from './model';

/** Les débits JPEG XS proposés, en bits par pixel (4:2:2 10 bits non compressé : 20). */
const BPPS = [2, 3, 4, 6, 8, 10];

/** « 4 bpp · 5:1 · 415 Mb/s » pour ce format (« 1080p50 »). */
function bppLabel(bpp: number, format: string) {
  const m = /^(\d+)([ip])([\d.]+)$/.exec(format);
  const ratio = `${Math.round((20 / bpp) * 10) / 10}:1`;
  if (!m) return `${bpp} bpp · ${ratio}`;
  const h = Number(m[1]);
  const w = h === 2160 ? 3840 : h === 720 ? 1280 : h === 576 ? 720 : h === 486 ? 720 : 1920;
  const fps = Number(m[3]) / (m[2] === 'i' ? 2 : 1);
  return `${bpp} bpp · ${ratio} · ${Math.round((w * h * fps * bpp) / 1e6)} Mb/s`;
}

interface Leg {
  ip: string;
  port: string;
}

interface Ess {
  id: string;
  essence: Flow['essence'];
  label: string;
  red: Leg;
  blue: Leg;
  channels: number;
  bits: number;
  ptimeUs: number;
  payloadType: number;
  source: string;
  sourceBlue: string;
  /** Le nom de l'émetteur, lu dans un SDP importé. */
  sender?: string;
  /** Envoyé : l'ANC envoyée ou coupée. */
  on: boolean;
}

/** Une essence lue dans un SDP (`/api/hardware/sdp`). */
interface SdpEssence {
  media: { essence: Flow['essence']; format?: string | null; codec?: 'jpegxs'; bpp?: number; channels?: number; bits?: number; ptimeUs?: number };
  legs: { group: string; port: number; source?: string | null }[];
  payloadType: number;
  sender?: string | null;
}

const legOf = (addr?: string | null): Leg => {
  const [ip, port] = split(addr);
  return ip && !ip.startsWith('0.0.0.0') ? { ip, port } : { ip: '', port: '' };
};

function essOf(f: Flow): Ess {
  return {
    id: f.id,
    essence: f.essence,
    label: f.label ?? '',
    red: legOf(f.red),
    blue: legOf(f.blue),
    channels: f.channels ?? 2,
    bits: f.bits ?? 24,
    ptimeUs: f.ptimeUs ?? 1000,
    payloadType: f.payloadType ?? 0,
    source: f.source ?? '',
    sourceBlue: f.sourceBlue ?? '',
    on: !f.unused,
  };
}

const blankEss = (essence: Flow['essence']): Ess => ({
  id: '',
  essence,
  label: '',
  red: { ip: '', port: '5004' },
  blue: { ip: '', port: '5004' },
  channels: essence === 'audio' ? 2 : 0,
  bits: 24,
  ptimeUs: 1000,
  payloadType: 0,
  source: '',
  sourceBlue: '',
  on: true,
});

export const CHANNELS = [1, 2, 4, 6, 8, 16];

/** Un nom de flux en identifiant : « CAM 1 — Plateau » → « cam-1-plateau ». */
export function slug(name: string): string {
  return (
    name
      .normalize('NFD')
      .replace(/[̀-ͯ]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 40) || 'flux'
  );
}

/** La prochaine adresse multicast libre après `ip` (dernier octet +1). */
function nextFree(ip: string, taken: Set<string>): string {
  const p = ip.split('.').map(Number);
  if (p.length !== 4 || p.some((x) => !(x >= 0 && x <= 255))) return ip;
  for (let k = 0; k < 4096; k++) {
    p[3] += 1;
    if (p[3] > 254) {
      p[3] = 1;
      p[2] = (p[2] + 1) % 256;
    }
    const s = p.join('.');
    if (!taken.has(s)) return s;
  }
  return ip;
}

interface FormArgs {
  dir: Dir;
  draft: HwConfig;
  nics: Nic[];
  group: string;
  redundant: boolean;
  house: string;
}

/** Les réglages d'un flux, mis dans les réglages de la page à mesure qu'on les change : `fields`
 *  (avec ou sans son nom), `save` (la barre d'enregistrement : vrai si enregistré), `cancel` (le
 *  flux remis comme à l'ouverture). */
export function useFlowForm({ dir, draft, nics, group, redundant, house }: FormArgs) {
  const existing = group ? draft.flows.filter((f) => groupOf(f) === group).sort((a, b) => ORDER[a.essence] - ORDER[b.essence]) : [];
  const head = existing[0];
  const input = dir === 'input';
  // Le même flux sur le serveur (enregistré) : les champs qui n'y sont plus pareils le montrent.
  const saved = useHw((x) => x.snap?.config.flows);
  const was = group && saved ? saved.filter((f) => groupOf(f) === group).sort((a, b) => ORDER[a.essence] - ORDER[b.essence]) : [];
  const wasHead = was[0];
  const wasVideo = was.find((f) => f.essence === 'video');
  const [name, setName] = useState(head?.name ?? '');
  // Un émetteur : allumé ou coupé sur sa carte, pas ici (créé, il reste coupé). Un récepteur reçoit
  // dès qu'il a des adresses (le serveur le tient : NMOS peut le débrancher).
  const enabled = input || (head ? existing.some((f) => f.enabled !== false) : false);
  // Envoyé : sur le réseau A, B, ou les deux (2022-7).
  const media2 = !!draft.network.media2;
  const [net, setNet] = useState<'a' | 'b' | 'ab'>(head ? (head.blue && media2 ? 'ab' : head.port === 2 && media2 ? 'b' : 'a') : redundant && media2 ? 'ab' : 'a');
  // Reçu : toujours ses deux adresses, celle du réseau B facultative (préparée sans second réseau).
  const twoNets = input || net === 'ab';
  const netB = redundant && media2;
  const [shown, setShown] = useState<'a' | 'b'>('a');
  const [open, setOpen] = useState(-1);
  // L'interface et l'adresse d'un réseau.
  const srcOf = (n: 1 | 2) => {
    const r = draft.network;
    const iface = n === 1 ? r.media1 : r.media2;
    // Son adresse (en DPDK, celle que MTL prend : donnée par le serveur avec les interfaces).
    const ip = nics.find((x) => x.name === iface)?.ipv4[0]?.split('/')[0] || ((n === 1 ? r.media1Address : r.media2Address) ?? '').split('/')[0] || '';
    return [iface, ip].filter(Boolean).join(' · ');
  };
  const [format, setFormat] = useState(existing.find((f) => f.essence === 'video')?.format ?? head?.format ?? '');
  const [port, setPort] = useState(head?.port ?? 1);
  const [pacing, setPacing] = useState<NonNullable<Flow['pacing']>>(existing.find((f) => f.essence === 'video')?.pacing ?? '');
  const [codec, setCodec] = useState<NonNullable<Flow['codec']>>(existing.find((f) => f.essence === 'video')?.codec ?? '');
  const [bpp, setBpp] = useState(existing.find((f) => f.essence === 'video')?.bpp || 4);
  // JPEG XS proposé si la fonction est active (ou déjà choisi pour ce flux).
  const features = useFeatures((x) => x.list);
  useEffect(() => {
    if (!features) void loadFeatures();
  }, [features]);
  const jpegxsOffered = featureOn(features, 'jpegxs') && !!features || codec === 'jpegxs';
  const [nmosAddresses, setNmosAddresses] = useState(head?.nmosAddresses ?? false);
  // Le flux de cette fenêtre une fois dans les réglages (créé : au premier essai d'enregistrement).
  const made = useRef<string | null>(group);
  const others = draft.flows.filter((f) => !made.current || groupOf(f) !== made.current);
  // Envoyé : les adresses de la convention (le n° du flux, l'ID du Core).
  const conv = draft.convention ?? DEFAULT_CONVENTION;
  const num = head?.num || firstNum(draft.flows);
  /** Envoyé : les pattes vides, ou qui suivaient la convention, la suivent quand les réseaux ou le
   *  codec changent ; une adresse saisie à la main reste. */
  const follow = (l: Ess[], from: { net: 'a' | 'b' | 'ab'; codec: string }, to: { net: 'a' | 'b' | 'ab'; codec: string }): Ess[] => {
    if (input) return l;
    const seen: Record<string, number> = {};
    return l.map((e) => {
      const k = (seen[e.essence] = (seen[e.essence] ?? 0) + 1);
      const slot: Slot | null = e.essence === 'video' ? (k === 1 ? 'video' : null) : e.essence === 'data' ? (k === 1 ? 'anc' : null) : k === 1 ? 'audio1' : k === 2 ? 'audio2' : null;
      if (!slot) return e;
      const was = legsFor(conv, slot, partOf(e.essence, from.codec), from.net, num);
      const will = legsFor(conv, slot, partOf(e.essence, to.codec), to.net, num);
      const leg = (cur: Leg, a: string | null, b: string | null): Leg => {
        const now = cur.ip ? `${cur.ip}:${cur.port || '5004'}` : '';
        if (!b || (now && now !== a)) return cur;
        const [ip, port] = split(b);
        return { ip, port };
      };
      return { ...e, red: leg(e.red, was.red, will.red), blue: leg(e.blue, was.blue, will.blue) };
    });
  };
  const [list, setList] = useState<Ess[]>(() => existing.map(essOf));
  // Envoyé : un réseau ajouté (ou changé) prend ses adresses dans la convention.
  const changeNet = (n: 'a' | 'b' | 'ab') => {
    setNet(n);
    setList(follow(list, { net, codec }, { net: n, codec }));
  };
  const changeCodec = (c: '' | 'jpegxs') => {
    setCodec(c);
    setList(follow(list, { net, codec }, { net, codec: c }));
  };
  const [sdp, setSdp] = useState<string | null>(null);
  // Sans vidéo, son premier son porte le nom du flux.
  const audioOnly = input && !list.some((e) => e.essence === 'video');
  // Les repères des champs changés (rien pour un flux nouveau).
  const wasNet: 'a' | 'b' | 'ab' | undefined = wasHead && (wasHead.blue && media2 ? 'ab' : wasHead.port === 2 && media2 ? 'b' : 'a');
  const mark = <T,>(cur: T, old: T | undefined, put: (v: T) => void, fmt?: (v: T) => string) => (wasHead ? differs<T>(cur, old, put, fmt) : undefined);
  const nameWas = mark(name, wasHead?.name, setName);
  const netWas = mark(net, wasNet, (n) => changeNet(n), (n) => (n === 'ab' ? 'A + B' : n.toUpperCase()));
  const formatWas = mark(format, wasVideo?.format ?? wasHead?.format ?? '', setFormat, (f) => f || (codec === 'jpegxs' ? t('Default format') : t('Automatic')));
  const portWas = mark(port, wasHead?.port ?? 1, setPort, (n) => t('Port {n}', { n: n === 2 ? 'B' : 'A' }));
  const codecWas = mark<string>(codec, wasVideo?.codec ?? '', (c) => changeCodec(c as '' | 'jpegxs'), (c) => (c === 'jpegxs' ? 'JPEG XS (2110-22)' : t('Uncompressed (2110-20)')));
  const bppWas = mark(bpp, wasVideo?.bpp || 4, setBpp, (b) => bppLabel(b, format || house));
  const nmosWas = mark(nmosAddresses, wasHead?.nmosAddresses ?? false, setNmosAddresses);
  const pacingWas = mark<string>(pacing, wasVideo?.pacing ?? '', (v) => setPacing(v as NonNullable<Flow['pacing']>), (v) => v || 'N');
  /** L'essence du serveur, la même (son id). */
  const wasEss = (e: Ess) => {
    const f = e.id ? was.find((x) => x.id === e.id) : undefined;
    return f && essOf(f);
  };
  const leg = (l: Leg) => (l.ip ? `${l.ip}:${l.port || '5004'}` : '—');
  /** Une essence changée : ce qui l'était, en une ligne, et ↺ qui la remet comme sur le serveur. */
  const essWas = (e: Ess, i: number): FieldChange | undefined => {
    const w = wasEss(e);
    if (!w) return undefined;
    const parts: string[] = [];
    if (leg(w.red) !== leg(e.red)) parts.push(leg(w.red));
    if (twoNets && leg(w.blue) !== leg(e.blue)) parts.push(leg(w.blue));
    if (w.channels !== e.channels && e.essence === 'audio') parts.push(t('{n} ch', { n: w.channels }));
    if ((w.bits !== e.bits || w.ptimeUs !== e.ptimeUs) && e.essence === 'audio') parts.push(`L${w.bits} · ${w.ptimeUs === 125 ? '125 µs' : '1 ms'}`);
    if (w.label !== e.label) parts.push(w.label || '—');
    if (w.on !== e.on) parts.push(w.on ? t('Sent') : t('Cut'));
    if (!parts.length) return undefined;
    return { old: parts.join(' · '), revert: () => setEss(i, { red: w.red, blue: w.blue, channels: w.channels, bits: w.bits, ptimeUs: w.ptimeUs, label: w.label, on: w.on }) };
  };
  const essField = <K extends 'payloadType' | 'source' | 'sourceBlue'>(e: Ess, i: number, k: K) => {
    const w = wasEss(e);
    return w ? differs<Ess[K]>(e[k], w[k], (v) => setEss(i, { [k]: v } as Partial<Ess>)) : undefined;
  };
  const setEss = (i: number, p: Partial<Ess>) => setList(list.map((e, k) => (k === i ? { ...e, ...p } : e)));
  const addEss = (e: Flow['essence']) => {
    const n = blankEss(e);
    // Envoyé : à la première place libre de la convention (le deuxième son si le premier est là).
    const slots: Slot[] = input ? [] : e === 'video' ? ['video'] : e === 'data' ? ['anc'] : ['audio1', 'audio2'];
    const at = slots.map((s) => legsFor(conv, s, partOf(e, codec), net, num)).find((x) => x.red && !list.some((y) => leg(y.red) === x.red));
    if (at) Object.assign(n, { red: legOf(at.red), blue: legOf(at.blue) });
    const l = [...list, n].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]);
    setList(l);
    setOpen(l.indexOf(n));
  };
  /** Un ou plusieurs SDP : chaque essence remplit la sienne (la même adresse, sinon la première
   *  vide), ou s'ajoute ; la vidéo et l'ANC, uniques, sont remplacées. */
  const readSdp = async (text: string) => {
    try {
      const res = await fetch('/api/hardware/sdp', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/sdp' }, body: text });
      if (!res.ok) throw new ApiError(res.status, await res.text());
      const r = (await res.json()) as { essences: SdpEssence[]; errors: string[] };
      let l = list;
      const filled = new Set<number>();
      for (const x of r.essences) {
        const leg = (i: number): Leg => (x.legs[i] ? { ip: x.legs[i].group, port: String(x.legs[i].port) } : { ip: '', port: '' });
        const got: Partial<Ess> = {
          sender: x.sender ?? '',
          red: leg(0),
          source: x.legs[0]?.source ?? '',
          // Un SDP d'une patte ne dit rien du réseau B.
          ...(x.legs[1] ? { blue: leg(1), sourceBlue: x.legs[1].source ?? '' } : {}),
          payloadType: x.payloadType,
          ...(x.media.essence === 'audio' ? { channels: x.media.channels ?? 2, bits: x.media.bits ?? 24, ptimeUs: x.media.ptimeUs ?? 1000 } : {}),
        };
        if (x.media.essence === 'video') {
          if (x.media.format) setFormat(x.media.format);
          setCodec(x.media.codec ?? '');
          if (x.media.bpp) setBpp(x.media.bpp);
        }
        const free = (ok: (e: Ess) => boolean) => l.findIndex((e, i) => e.essence === x.media.essence && !filled.has(i) && ok(e));
        let i = free((e) => e.red.ip === got.red?.ip && e.red.port === got.red?.port);
        if (i < 0) i = free((e) => !e.red.ip);
        if (i < 0 && x.media.essence !== 'audio') i = free(() => true);
        if (i < 0) i = l.length;
        filled.add(i);
        l = i < l.length ? l.map((e, k) => (k === i ? { ...e, ...got } : e)) : [...l, { ...blankEss(x.media.essence), ...got }];
      }
      setList([...l].sort((a, b) => ORDER[a.essence] - ORDER[b.essence]));
      setOpen(-1);
      setSdp(null);
      for (const e of r.errors) toast(friendly(new Error(e)), 'error');
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const videos = list.filter((e) => e.essence === 'video').length;
  const okLeg = (l: Leg) => /^\d+\.\d+\.\d+\.\d+$/.test(l.ip) && Number(l.port) > 0 && Number(l.port) < 65536;
  const complete = (e: Ess) => okLeg(e.red) && (!twoNets || okLeg(e.blue));
  // Reçu : chaque essence est indépendante ; vide ou incomplète, elle attend sans bloquer le reste.
  const isIp = (x: string) => /^\d+\.\d+\.\d+\.\d+$/.test(x) && x.split('.').every((n) => Number(n) < 256);
  const heard = (l: Leg) => okLeg(l) && isIp(l.ip) && Number(l.ip.split('.')[0]) >= 224 && Number(l.ip.split('.')[0]) < 240;
  const valid = name.trim() && list.length > 0 && videos <= 1 && (input || list.every((e) => complete(e) || !e.on));
  // Le flux à l'ouverture de la fenêtre, et ce qu'elle a posé en dernier.
  const [before] = useState(() => structuredClone(existing));
  const posted = useRef<Flow[]>([]);
  // Un émetteur : son interrupteur n'est pas ici.
  const theirs: (keyof Flow)[] = input ? [] : ['enabled'];
  /** Remplace les essences d'un flux, à sa place dans la liste. */
  const place = (gid: string, fn: (now: Flow[]) => Flow[]) =>
    editHw((x) => {
      const at = x.flows.findIndex((f) => groupOf(f) === gid);
      const rest = x.flows.filter((f) => groupOf(f) !== gid);
      rest.splice(at < 0 ? rest.length : at, 0, ...fn(x.flows.filter((f) => groupOf(f) === gid)));
      x.flows = rest;
    });
  /** Met ce flux dans les réglages de la page (le brouillon de la barre d'enregistrement). */
  const commit = () => {
    const gid = (() => {
      if (made.current) return made.current;
      const taken = new Set(draft.flows.map(groupOf).concat(draft.flows.map((f) => f.id)));
      let g = slug(name);
      for (let n = 2; taken.has(g); n++) g = `${slug(name)}-${n}`;
      return g;
    })();
    made.current = gid;
    const ids = new Set(others.map((f) => f.id));
    const idFor = (e: Ess) => {
      if (e.id) return e.id;
      // Son seul : son premier son porte le nom du flux.
      const stem = e.essence === 'video' || (audioOnly && e === list[0]) ? gid : `${gid}-${e.essence === 'audio' ? 'audio' : 'anc'}`;
      let id = stem;
      for (let n = 2; ids.has(id); n++) id = `${stem}${n}`;
      ids.add(id);
      return id;
    };
    for (const e of list) if (e.id) ids.add(e.id);
    const addr = (l: Leg) => ((input ? heard(l) : l.ip) ? `${l.ip}:${l.port || '5004'}` : null);
    // Une ANC coupée sans adresse : la prochaine libre (elle en garde une pour plus tard).
    const taken = new Set<string>();
    for (const f of draft.flows) for (const a of [f.red, f.blue]) if (a) taken.add(split(a)[0]);
    const spare = (l: Leg, from: string): Leg => {
      if (okLeg(l)) return l;
      const ip = nextFree(from, taken);
      taken.add(ip);
      return { ip, port: '5004' };
    };
    const fixed = list.map((e) => (input || e.on ? e : { ...e, red: spare(e.red, '239.30.0.0'), blue: twoNets ? spare(e.blue, '239.40.0.0') : e.blue }));
    const flows: Flow[] = fixed.map((e) => ({
      id: idFor(e),
      group: gid,
      name: name.trim(),
      label: e.label.trim(),
      direction: dir,
      essence: e.essence,
      red: addr(e.red) ?? '0.0.0.0:0',
      blue: twoNets ? addr(e.blue) : null,
      port: input ? (redundant ? 1 : port) : net === 'b' ? 2 : 1,
      unused: !input && e.essence === 'data' && !e.on,
      format: e.essence === 'audio' ? '' : format,
      channels: e.channels || 2,
      bits: e.bits,
      ptimeUs: e.ptimeUs,
      payloadType: e.payloadType,
      enabled,
      source: input && isIp(e.source) ? e.source : null,
      sourceBlue: input && isIp(e.sourceBlue) ? e.sourceBlue : null,
      pacing: !input && e.essence === 'video' && codec !== 'jpegxs' ? pacing : '',
      codec: e.essence === 'video' ? codec : '',
      bpp: e.essence === 'video' && codec === 'jpegxs' ? bpp : 0,
      nmosAddresses: !input && nmosAddresses,
      ...(input && e.sender !== undefined ? { sender: e.sender } : {}),
      ...(input ? {} : { num }),
    }));
    // Seuls les champs changés ici sont écrits.
    const last = posted.current;
    posted.current = structuredClone(flows);
    place(gid, (now) => mergeForm(now, before, flows, last, theirs));
  };
  // Modifier : chaque changement va directement dans les réglages de la page (s'il est complet) ;
  // une seule façon d'enregistrer, la barre (ou le bouton de cette fenêtre, le même).
  const key = JSON.stringify([name, list, net, format, port, pacing, codec, bpp, nmosAddresses]);
  const atOpen = useRef(key);
  const touched = useRef(false);
  useEffect(() => {
    if (!head || (!touched.current && key === atOpen.current)) return;
    touched.current = true;
    if (valid) commit();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  // Annuler : ce que cette fenêtre a changé, remis comme à son ouverture (créé : retiré).
  const cancel = () => {
    if (!group && made.current) {
      const gone = made.current;
      editHw((x) => void (x.flows = x.flows.filter((f) => groupOf(f) !== gone)));
    } else if (head && posted.current.length) {
      place(group, (now) => undoForm(now, before, posted.current, theirs));
    }
  };
  // OK : le flux reste changé dans les réglages en attente (enregistrés en haut).
  const save = () => {
    if (!valid) return false;
    if (!head) commit();
    return true;
  };
  // Reçu : lu dans les paquets si on ne le règle pas (le JPEG XS ne s'y lit pas).
  const formats = [{ value: '', label: codec === 'jpegxs' ? t('Default format') : t('Automatic') }, ...FORMATS.map((x) => ({ value: x, label: x }))];
  const jpegxs = (
    <>
      <Field label={t('Video')} group changed={codecWas}>
        <Segmented<'' | 'jpegxs'>
          value={codec}
          onChange={changeCodec}
          options={[
            { value: '', label: t('Uncompressed (2110-20)') },
            { value: 'jpegxs', label: 'JPEG XS (2110-22)' },
          ]}
        />
      </Field>
      {codec === 'jpegxs' && (
        <Field label={t('JPEG XS bit rate')} group changed={bppWas}>
          <Dropdown value={String(bpp)} options={BPPS.map((b) => ({ value: String(b), label: bppLabel(b, format || house) }))} onChange={(x) => setBpp(Number(x))} />
        </Field>
      )}
    </>
  );
  const audioFormat = (e: Ess, i: number) => (
    <Dropdown
      value={`${e.bits}/${e.ptimeUs}`}
      options={[
        { value: '24/1000', label: 'L24 · 1 ms' },
        { value: '24/125', label: 'L24 · 125 µs' },
        { value: '16/1000', label: 'L16 · 1 ms' },
      ]}
      onChange={(v) => {
        const [b, p] = v.split('/').map(Number);
        setEss(i, { bits: b, ptimeUs: p });
      }}
    />
  );
  const channelCount = (e: Ess, i: number) => <Dropdown value={String(e.channels)} options={CHANNELS.map((x) => ({ value: String(x), label: t('{n} ch', { n: x }) }))} onChange={(v) => setEss(i, { channels: Number(v) })} />;
  const payloadType = (e: Ess, i: number, label: string) => (
    <Field label={label} changed={essField(e, i, 'payloadType')}>
      <input className="st-mono" inputMode="numeric" value={e.payloadType || ''} placeholder={e.essence === 'video' ? '96' : e.essence === 'audio' ? '97' : '100'} onChange={(x) => setEss(i, { payloadType: Math.min(127, Number(x.target.value.replace(/\D/g, '')) || 0) })} />
    </Field>
  );

  /** Ajouter une essence : la vidéo et l'ANC, une seule ; des sons, autant qu'on veut. */
  const addTools = (
    <div className="core-ess-tools core-es-add">
      {(['video', 'audio', 'data'] as const)
        .filter((k) => k === 'audio' || !list.some((e) => e.essence === k))
        .map((k) => (
          <button key={k} type="button" className="st-btn small" onClick={() => addEss(k)}>
            <Plus size={13} /> {k === 'video' ? t('Video') : k === 'audio' ? t('Audio') : 'ANC'}
          </button>
        ))}
    </div>
  );
  /** Reçu : une ligne par essence, indépendante des autres ; ouverte, ses réglages. */
  const essences = (flows: Flow[], ioOf: (id: string) => FlowIo | null) => {
    const B = shown === 'b';
    const side = B ? 'blue' : 'red';
    const src = B ? 'sourceBlue' : 'source';
    let audio = 0;
    /** La pastille et ce qu'on lit d'une essence sur le réseau montré. */
    const stateOf = (e: Ess): { tone?: Tone; text: string } => {
      const l = e[side];
      if (!l.ip) return { text: '' };
      if (!heard(l)) return { tone: 'warn', text: t('Bad address') };
      const f = flows.find((x) => x.id === e.id);
      const was = wasEss(e);
      const io = f ? ioOf(f.id) : null;
      // Pas encore enregistrée, ou réseau absent : rien à en dire.
      if (!f || !was || leg(was[side]) !== leg(l) || (B && !netB)) return { text: '' };
      if (f.enabled === false) return { text: t('Not connected') };
      const what = e.essence === 'video' ? io?.format || format : e.essence === 'audio' ? t('{n} ch', { n: e.channels }) : '';
      if (!io) return { text: what };
      if (io.state === 'error') return { tone: 'bad', text: t('Error') };
      const got = io.legs[B ? 1 : 0];
      if (!got || got.packets === 0) return { tone: 'warn', text: t('Nothing received') };
      return { tone: legTone(f, io, true, B ? 1 : 0), text: [what, got.lost ? tn(got.lost, '{n} packet lost', '{n} packets lost') : ''].filter(Boolean).join(' · ') };
    };
    return (
      <>
        <div className="core-es-h">
          <h3 className="core-src-h">{t('Essences')}</h3>
          <Segmented<'a' | 'b'> value={shown} onChange={setShown} options={[{ value: 'a', label: 'A', title: srcOf(1) }, { value: 'b', label: 'B', title: srcOf(2) }]} />
          {B && !netB && <small>{media2 ? t('2022-7 off') : t('No network')}</small>}
          <span className="core-grow" />
          {sdp === null && (
            <button type="button" className="st-btn small" onClick={() => setSdp('')}>
              <FileText size={13} /> {t('Paste an SDP…')}
            </button>
          )}
        </div>
        {sdp !== null && (
          <div className="core-sdp-paste">
            <textarea rows={8} className="st-mono" value={sdp} onChange={(e) => setSdp(e.target.value)} placeholder={t('v=0… or http://…')} aria-label={t('SDP')} autoFocus />
            <div className="core-ess-tools">
              <button type="button" className="st-btn small primary" disabled={!sdp.trim()} onClick={() => void readSdp(sdp)}>
                {t('Read the SDP')}
              </button>
              <label className="st-btn small">
                <FileText size={13} /> {t('File…')}
                <input
                  type="file"
                  accept=".sdp,application/sdp,text/plain"
                  multiple
                  hidden
                  onChange={(x) => {
                    const files = [...(x.target.files ?? [])];
                    x.target.value = '';
                    if (files.length) void Promise.all(files.map((f) => f.text())).then((l) => readSdp(l.join('\n')));
                  }}
                />
              </label>
              <button type="button" className="st-btn small" onClick={() => setSdp(null)}>
                {t('Cancel')}
              </button>
            </div>
          </div>
        )}
        {!redundant && (media2 || port === 2) && (
          <FieldGrid two>
            <Field label={t('Media port')} group changed={portWas}>
              <Segmented<'1' | '2'> value={String(port) as '1' | '2'} onChange={(v) => setPort(Number(v))} options={[{ value: '1', label: t('Port 1') }, { value: '2', label: t('Port 2') }]} />
            </Field>
          </FieldGrid>
        )}
        {list.map((e, i) => {
          const l = e[side];
          const st = stateOf(e);
          const ch = essWas(e, i);
          const what = e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio {n}', { n: ++audio });
          return (
            <div key={i} className={`core-es${open === i ? ' open' : ''}${ch ? ' core-dirty' : ''}`}>
              <button type="button" className="core-es-row" aria-expanded={open === i} onClick={() => setOpen(open === i ? -1 : i)}>
                <Dot tone={st.tone} />
                <span>
                  <b>{what}</b>
                  {wasHead && !wasEss(e) && <ChangeTag kind="new" />}
                  <small>{[e.essence === 'video' ? (codec === 'jpegxs' ? '2110-22' : '2110-20') : e.essence === 'data' ? '2110-40' : '2110-30', e.label].filter(Boolean).join(' · ')}</small>
                </span>
                <span className={l.ip ? 'st-mono' : 'st-muted'}>{l.ip ? leg(l) : B ? '—' : t('Waiting')}</span>
                <span className="core-es-st">{st.text}</span>
                <ChevronDown size={16} />
              </button>
              {ch && <Was {...ch} />}
              {open === i && (
                <div className="core-es-body">
                  <div className="core-es-ip">
                    <Field label={`IP ${B ? 'B' : 'A'}`}>
                      <input className="st-mono" value={l.ip} placeholder="239.x.x.x" aria-invalid={!!l.ip && !heard({ ip: l.ip, port: '1' })} onChange={(x) => setEss(i, { [side]: { ip: x.target.value.trim(), port: l.port || '5004' } })} />
                    </Field>
                    <Field label={`${t('Port')} ${B ? 'B' : 'A'}`}>
                      <input className="st-mono" inputMode="numeric" value={l.port} placeholder="5004" onChange={(x) => setEss(i, { [side]: { ...l, port: x.target.value.replace(/\D/g, '') } })} />
                    </Field>
                  </div>
                  <div className="core-es-set">
                    {e.essence === 'video' && (
                      <Field label={t('Format')} group changed={formatWas}>
                        <Dropdown value={format} options={formats} onChange={setFormat} />
                      </Field>
                    )}
                    {e.essence === 'video' && jpegxsOffered && jpegxs}
                    {e.essence === 'audio' && (
                      <>
                        <Field label={t('Channels')} group>
                          {channelCount(e, i)}
                        </Field>
                        <Field label={t('Format')} group>
                          {audioFormat(e, i)}
                        </Field>
                      </>
                    )}
                    {e.essence !== 'video' && (
                      <Field label={t('Name')}>
                        <input value={e.label} onChange={(x) => setEss(i, { label: x.target.value })} placeholder={t('optional')} />
                      </Field>
                    )}
                  </div>
                  <details className="core-adv">
                    <summary>{t('Advanced')}</summary>
                    <div className="core-adv-body">
                      <FieldGrid two>
                        {payloadType(e, i, t('RTP payload type'))}
                        <Field label={B ? t('Source only (SSM), blue') : t('Source only (SSM), red')} changed={essField(e, i, src)}>
                          <input className="st-mono" value={e[src]} placeholder={t('any source')} aria-invalid={!!e[src] && !isIp(e[src])} onChange={(x) => setEss(i, { [src]: x.target.value.trim() })} />
                        </Field>
                      </FieldGrid>
                    </div>
                  </details>
                  <div className="core-es-act">
                    {(e.red.ip || e.blue.ip) && (
                      <button type="button" className="st-btn small" onClick={() => setEss(i, { red: { ip: '', port: '' }, blue: { ip: '', port: '' }, source: '', sourceBlue: '' })}>
                        {t('Unplug')}
                      </button>
                    )}
                    <span className="core-grow" />
                    <button
                      type="button"
                      className="st-btn small"
                      disabled={list.length === 1}
                      onClick={() => {
                        setList(list.filter((_, k) => k !== i));
                        setOpen(-1);
                      }}
                    >
                      {t('Remove')}
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })}
        {addTools}
      </>
    );
  };

  /** Envoyé. */
  const fields = () => (
    <>
      <FieldGrid two>
        <Field label={t('Name')} changed={nameWas}>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="PGM 2" />
        </Field>
        {media2 && (
          <Field label={t('Networks')} group changed={netWas}>
            <Segmented<'a' | 'b' | 'ab'>
              value={net}
              onChange={changeNet}
              options={[
                { value: 'a', label: 'A', title: srcOf(1) },
                { value: 'b', label: 'B', title: srcOf(2) },
                { value: 'ab', label: 'A + B', title: '2022-7' },
              ]}
            />
          </Field>
        )}
      </FieldGrid>
      {videos > 0 && (
        <FieldGrid two>
          <Field label={t('Video format')}>
            <input value={format ? t('{format} · follows what is sent', { format }) : t('Follows what is sent')} readOnly disabled />
          </Field>
        </FieldGrid>
      )}
      {videos > 0 && jpegxsOffered && <FieldGrid two>{jpegxs}</FieldGrid>}
      <div className="core-ess">
        <div className={`core-ess-row head ${twoNets ? '' : 'one'}`}>
          <span>{t('Essence')}</span>
          <span>{t('Settings')}</span>
          <span>{t('Network {n}', { n: net === 'b' ? 'B' : 'A' })} · {srcOf(net === 'b' ? 2 : 1) || '—'}</span>
          {twoNets && <span>{t('Network {n}', { n: 'B' })} · {srcOf(2) || '—'}</span>}
          <span />
        </div>
        {list.map((e, i) => {
          const ch = essWas(e, i);
          return (
          <div key={i} className={`core-ess-row ${twoNets ? '' : 'one'}${ch ? ' core-dirty' : ''}`}>
            <span className="core-flux-kind">
              <b>{e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio')}</b>
              {wasHead && !wasEss(e) && <ChangeTag kind="new" />}
              <span className="st-muted">{e.essence === 'video' ? (codec === 'jpegxs' ? '2110-22' : '2110-20') : e.essence === 'data' ? '2110-40' : '2110-30'}</span>
            </span>
            <span className="core-ess-set">
              {e.essence === 'audio' && (
                <span className="core-ess-audio">
                  {channelCount(e, i)}
                  {audioFormat(e, i)}
                </span>
              )}
              {e.essence !== 'video' && <input className="core-ess-label" value={e.label} onChange={(x) => setEss(i, { label: x.target.value })} placeholder={t('name (optional)')} aria-label={t('Name of this essence')} />}
            </span>
            <span className="core-ess-ipp">
              <input className="st-mono" value={e.red.ip} onChange={(x) => setEss(i, { red: { ...e.red, ip: x.target.value.trim() } })} placeholder={t('IP')} aria-label={t('IP')} />
              <input className="st-mono" value={e.red.port} onChange={(x) => setEss(i, { red: { ...e.red, port: x.target.value.replace(/\D/g, '') } })} placeholder="5004" aria-label={t('Port')} />
            </span>
            {twoNets && (
              <span className="core-ess-ipp">
                <input className="st-mono" value={e.blue.ip} onChange={(x) => setEss(i, { blue: { ...e.blue, ip: x.target.value.trim() } })} placeholder={t('IP')} aria-label={t('IP')} />
                <input className="st-mono" value={e.blue.port} onChange={(x) => setEss(i, { blue: { ...e.blue, port: x.target.value.replace(/\D/g, '') } })} placeholder="5004" aria-label={t('Port')} />
              </span>
            )}
            <span className="core-ess-act">
              {e.essence === 'data' && <Switch checked={e.on} title={e.on ? t('Sent') : t('Cut')} onChange={(on) => setEss(i, { on })} />}
              <button type="button" className="st-icon-btn ghost" title={t('Remove')} aria-label={t('Remove')} disabled={list.length === 1} onClick={() => setList(list.filter((_, k) => k !== i))}>
                <X size={14} />
              </button>
            </span>
            {ch && (
              <span className="core-ess-was">
                <Was {...ch} />
              </span>
            )}
          </div>
          );
        })}
      </div>
      {addTools}
      <Marked changed={nmosWas}>
        <Switch checked={nmosAddresses} onChange={setNmosAddresses} label={t('Let the NMOS controller choose the addresses (address plan of the orchestrator)')} />
      </Marked>
      <details className="core-adv">
        <summary>{t('Advanced')}</summary>
        <div className="core-adv-body">
          {codec !== 'jpegxs' && list.some((e) => e.essence === 'video') && (
            <Field label={t('Video pacing (ST 2110-21)')} group changed={pacingWas}>
              <Segmented<'N' | 'NL' | 'W'> value={(pacing || 'N') as 'N' | 'NL' | 'W'} onChange={(v) => setPacing(v)} options={[{ value: 'N', label: 'N' }, { value: 'NL', label: 'NL' }, { value: 'W', label: 'W' }]} />
            </Field>
          )}
          <FieldGrid two>
            {list.map((e, i) => (
              <Fragment key={i}>{payloadType(e, i, t('{what} · RTP payload type', { what: e.essence === 'video' ? t('Video') : e.essence === 'data' ? 'ANC' : t('Audio') }))}</Fragment>
            ))}
          </FieldGrid>
        </div>
      </details>
    </>
  );
  return { valid, save, cancel, fields, essences };
}
