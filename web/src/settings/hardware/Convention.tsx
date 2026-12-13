// Flux › 2110 › Convention : la convention d'adressage multicast du Core (multicast.ts). Le motif en
// tête, le préfixe, la plage des ID et l'ID du Core, E par essence, R par réseau, le port par norme ;
// l'aperçu d'un flux envoyé. Enregistrer avec des adresses qui changent : leur nombre par flux, puis
// confirmation (les adresses saisies à la main restent si on le garde). Les plugins la lisent par
// `GET /api/hardware/convention` (docs/APPLIS.md).
import { useState, type ReactNode } from 'react';
import { Dot, Dropdown, Modal, NumberField, SaveBar, Switch, t, tn } from '@strata/ui';
import { Pencil } from 'lucide-react';
import { api, ApiError } from '../../api';
import { friendly } from '../../errors';
import { FlowHead } from '../FlowHead';
import { useHardware } from './common';
import { loadHw, type Flow } from './store';
import { DEFAULT_CONVENTION, PARTS, address, badFields, issues, partOf, portOf, secondBytes, type Convention, type Slot } from './multicast';

const PART_NAME: Record<number, string> = { 20: 'Video', 22: 'JPEG XS video', 30: 'PCM audio', 31: 'AES3 audio', 40: 'ANC', 41: 'Metadata', 43: 'Subtitles' };
const SLOTS: [Slot, string][] = [
  ['video', 'Video'],
  ['audio1', 'Audio 1'],
  ['audio2', 'Audio 2'],
  ['anc', 'ANC'],
];

interface Emitter {
  group: string;
  name: string;
  moved: number;
  manual: number;
}

const same = (a: Convention, b: Convention) => JSON.stringify(a) === JSON.stringify(b);

/** Les flux envoyés du Core : leur groupe, nom, n° et codec vidéo. */
function senders(flows: Flow[]) {
  const out: { group: string; name: string; num: number; codec: string; anc: boolean }[] = [];
  for (const f of flows.filter((x) => x.direction === 'output')) {
    const g = f.group || f.id;
    if (out.some((x) => x.group === g)) continue;
    const members = flows.filter((x) => x.direction === 'output' && (x.group || x.id) === g);
    out.push({ group: g, name: f.name, num: f.num ?? 0, codec: members.find((x) => x.essence === 'video')?.codec ?? '', anc: members.some((x) => x.essence === 'data' && !x.unused) });
  }
  return out.sort((a, b) => a.num - b.num);
}

const groups = (flows: Flow[], dir: Flow['direction']) => new Set(flows.filter((f) => f.direction === dir && !f.unused).map((f) => f.group || f.id)).size;

function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="core-cv-row">
      <span>{label}</span>
      <div>{children}</div>
    </div>
  );
}

function CvCard({ title, children, rows = true }: { title: ReactNode; children: ReactNode; rows?: boolean }) {
  return (
    <section className="core-cv-card">
      <header>{title}</header>
      {rows ? <div className="core-cv-rows">{children}</div> : children}
    </section>
  );
}

const Net = ({ n }: { n: 'a' | 'b' }) => (
  <span className="core-cv-ab">
    <i className={n === 'a' ? 'r' : 'b'} />
    {n.toUpperCase()}
  </span>
);

export function ConventionPage() {
  const hw = useHardware();
  const [draft, setDraft] = useState<Convention | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [conflict, setConflict] = useState(false);
  const [ask, setAsk] = useState<{ emitters: Emitter[]; keep: boolean } | null>(null);
  const [ex, setEx] = useState('');
  if (!hw) return null;
  const [snap, cfg] = hw;
  const saved = snap.config.convention ?? DEFAULT_CONVENTION;
  const c = draft ?? saved;
  const dirty = !!draft && !same(draft, saved);
  const bad = issues(c);
  const set = (f: (x: Convention) => void) => {
    const next = structuredClone(c);
    f(next);
    setDraft(next);
    setError(null);
  };
  const list = senders(snap.config.flows);
  const e = list.find((x) => x.group === ex) ?? list[0];
  const n = e?.num || 1;

  const put = (keep: boolean, dry: boolean) =>
    api<{ moved: number; emitters: Emitter[] }>('PUT', `/api/hardware/convention${snap.revision ? `?rev=${encodeURIComponent(snap.revision)}` : ''}`, { convention: c, keepManual: keep, dry });
  const fail = (err: unknown) => {
    if (err instanceof ApiError && err.status === 409) setConflict(true);
    else setError(friendly(err));
  };
  const apply = async (keep: boolean) => {
    setSaving(true);
    try {
      await put(keep, false);
      setAsk(null);
      setDraft(null);
      await loadHw();
    } catch (err) {
      setAsk(null);
      fail(err);
    } finally {
      setSaving(false);
    }
  };
  const save = async () => {
    if (bad.length || saving) return;
    setSaving(true);
    setError(null);
    try {
      const dry = await put(true, true);
      if (dry.emitters.length) {
        setAsk({ emitters: dry.emitters, keep: true });
        return;
      }
    } catch (err) {
      fail(err);
      return;
    } finally {
      setSaving(false);
    }
    await apply(true);
  };

  const wrong = badFields(c);
  const num = (key: string, v: number, was: number, on: (x: number) => void, min: number, max: number, step = 1) => (
    <NumberField className={`core-cv-num${wrong.has(key) ? ' bad' : v !== was ? ' chg' : ''}`} value={v} min={min} max={max} step={step} onChange={(x) => on(Math.round(x))} />
  );
  const seg = (v: ReactNode, label: string) => (
    <span className="core-cv-seg">
      <b>{v}</b>
      <small>{label}</small>
    </span>
  );
  const octets = secondBytes(c);
  const octetsWas = secondBytes(saved);
  const part = (s: Slot) => (s === 'video' ? partOf('video', e?.codec) : s === 'anc' ? 40 : 30);
  const total = ask ? ask.emitters.reduce((x, m) => x + m.moved + (ask.keep ? 0 : m.manual), 0) : 0;
  const manual = ask ? ask.emitters.reduce((x, m) => x + m.manual, 0) : 0;
  return (
    <>
      <FlowHead kind="st2110" tab="convention" counts={{ senders: groups(cfg.flows, 'output'), receivers: groups(cfg.flows, 'input') }} />
      <div className="core-cv">
        <div className="core-cv-pattern">
          {seg(c.prefix, t('Prefix'))}
          <i>.</i>
          {seg('E', t('Essence'))}
          {seg('R', t('Network'))}
          <i>.</i>
          {seg('ID', t('Device'))}
          <i>.</i>
          {seg('F', t('Flow'))}
          <span className="st-spacer" />
          {bad.length ? (
            <span className="core-cv-bad">
              <Dot tone="bad" />
              {bad.map((x) => t(x)).join(' · ')}
            </span>
          ) : (
            <span className="core-cv-oct">
              <small>{t('Second byte')}</small>
              {octets.map((x, i) => (
                <span key={i} className={`core-cv-tag${x !== octetsWas[i] ? ' chg' : ''}`}>
                  {x}
                </span>
              ))}
            </span>
          )}
        </div>
        <div className="core-cv-grid">
          <div className="core-cv-col">
            <CvCard title={t('Address')}>
              <Row label={t('Prefix')}>{num('prefix', c.prefix, saved.prefix, (x) => set((d) => void (d.prefix = x)), 224, 239)}</Row>
              <Row label={t('Device IDs')}>
                <span className="core-cv-range">
                  {num('ids.0', c.ids[0], saved.ids[0], (x) => set((d) => void (d.ids[0] = x)), 1, 254)}
                  <span className="st-muted">–</span>
                  {num('ids.1', c.ids[1], saved.ids[1], (x) => set((d) => void (d.ids[1] = x)), 1, 254)}
                </span>
              </Row>
              <Row label={t('Core ID')}>{num('core', c.core, saved.core, (x) => set((d) => void (d.core = x)), 1, 254)}</Row>
            </CvCard>
            <CvCard title={`${t('Essences')} · E`}>
              <Row label={t('Video')}>{num('e.video', c.e.video, saved.e.video, (x) => set((d) => void (d.e.video = x)), 1, 9)}</Row>
              <Row label={t('Audio')}>{num('e.audio', c.e.audio, saved.e.audio, (x) => set((d) => void (d.e.audio = x)), 1, 9)}</Row>
              <Row label={t('Data')}>{num('e.data', c.e.data, saved.e.data, (x) => set((d) => void (d.e.data = x)), 1, 9)}</Row>
            </CvCard>
            <CvCard title={`${t('Networks')} · R`}>
              <Row label={<Net n="a" />}>{num('r.a', c.r.a, saved.r.a, (x) => set((d) => void (d.r.a = x)), 0, 9)}</Row>
              <Row label={<Net n="b" />}>{num('r.b', c.r.b, saved.r.b, (x) => set((d) => void (d.r.b = x)), 0, 9)}</Row>
            </CvCard>
          </div>
          <div className="core-cv-col">
            <CvCard
              rows={false}
              title={
                <>
                  {t('Preview')}
                  <span className="st-spacer" />
                  {list.length > 0 && (
                    <span className="core-cv-pick">
                      <Dropdown value={e?.group ?? ''} options={list.map((x) => ({ value: x.group, label: `${x.num} · ${x.name}` }))} onChange={setEx} />
                    </span>
                  )}
                </>
              }
            >
              <table className="core-cv-prev">
                <thead>
                  <tr>
                    <th />
                    <th>
                      <Net n="a" />
                    </th>
                    <th>
                      <Net n="b" />
                    </th>
                    <th>{t('Port')}</th>
                  </tr>
                </thead>
                <tbody>
                  {SLOTS.map(([s, label]) => {
                    const p = part(s);
                    const at = (x: Convention, net: 'a' | 'b') => (address(x, s, p, net, x.core, n) ?? '—').split(':')[0];
                    const cell = (now: string, was: string) => <td className={`st-mono${now !== was ? ' chg' : ''}`}>{now}</td>;
                    return (
                      <tr key={s} className={s === 'anc' && e && !e.anc ? 'off' : undefined}>
                        <td>
                          {t(label)}
                          {p !== { video: 20, audio1: 30, audio2: 30, anc: 40 }[s] && <small className="core-cv-pn">{p}</small>}
                        </td>
                        {cell(at(c, 'a'), at(saved, 'a'))}
                        {cell(at(c, 'b'), at(saved, 'b'))}
                        {cell(String(portOf(c, p)), String(portOf(saved, p)))}
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </CvCard>
            <CvCard title={t('Ports')}>
              {PARTS.map((p) => (
                <Row
                  key={p}
                  label={
                    <>
                      <span className="core-cv-tag">2110-{p}</span>
                      {t(PART_NAME[p])}
                    </>
                  }
                >
                  {num(`ports.${p}`, portOf(c, p), portOf(saved, p), (x) => set((d) => void (d.ports[String(p)] = x)), 1024, 65535, 1000)}
                </Row>
              ))}
            </CvCard>
          </div>
        </div>
      </div>
      {ask && (
        <Modal
          title={t('Reassign the addresses?')}
          onClose={() => setAsk(null)}
          onSubmit={() => void apply(ask.keep)}
          footer={
            <>
              <button type="button" className="st-btn" onClick={() => setAsk(null)}>
                {t('Cancel')}
              </button>
              <button type="submit" className="st-btn primary" disabled={saving}>
                {t('Reassign')}
              </button>
            </>
          }
        >
          <div className="core-cv-ask">
            <p className="st-muted">{tn(total, '{n} address changes', '{n} addresses change')}</p>
            <table className="core-cv-who">
              <tbody>
                {ask.emitters
                  .map((m) => ({ ...m, n: m.moved + (ask.keep ? 0 : m.manual) }))
                  .filter((m) => m.n > 0)
                  .map((m) => (
                    <tr key={m.group}>
                      <td>{m.name}</td>
                      <td className="st-mono">{m.n}</td>
                    </tr>
                  ))}
              </tbody>
            </table>
            {manual > 0 && (
              <div className="core-cv-keep">
                <Pencil size={12} />
                <span>{t('Keep the addresses entered by hand')}</span>
                <small className="st-muted">{manual}</small>
                <span className="st-spacer" />
                <Switch checked={ask.keep} onChange={(keep) => setAsk({ ...ask, keep })} />
              </div>
            )}
          </div>
        </Modal>
      )}
      <SaveBar
        dirty={dirty}
        saving={saving}
        error={bad.length ? bad.map((x) => t(x)).join(' · ') : error}
        conflict={conflict}
        onSave={() => void save()}
        onDiscard={() => {
          setDraft(null);
          setError(null);
          setConflict(false);
        }}
        onReload={() => {
          setConflict(false);
          void loadHw();
        }}
      />
    </>
  );
}
