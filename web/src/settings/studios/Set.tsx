// L'onglet Plateau d'un studio : son décor (un fichier GLB), sa table et ses places, ses écrans, ses caméras, dans un
// modèle en trois dimensions où l'on déplace chacun à la main.
import { useRef, useState } from 'react';
import { Box, CloudUpload, Monitor, Plus, Trash2, Video } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, Segmented, Switch, t, toast } from '@strata/ui';
import { upload } from '../../api';
import { friendly } from '../../errors';
import { newId, noDecor, type StudioDoc } from './model';
import type { Hit, Seat } from './plateau/plateau';
import { angleOf, modelOf, moodOf, overSeat, placedCams, screenHigh, screenSpot, spread, type ScreenDoc } from './plateau/set';
import { Stage3D, type Tag } from './plateau/Stage3D';

type Edit = (fn: (s: StudioDoc) => void) => void;
const cm = (v: number) => Math.round(v * 100) / 100;
const five = (v: number) => cm(Math.round(v * 20) / 20);
export const decorUrl = (file: string) => `/api/studios/decor/${file}`;
export const metres = (v: number) => `${v.toFixed(2).replace('.', ',')} m`;

/** Une longueur ou un angle qu'on tape. */
export function Metres({ value, onChange, label, min = 0, max = 30, unit = 'm' }: { value: number; onChange: (n: number) => void; label: string; min?: number; max?: number; unit?: string }) {
  const [text, setText] = useState<string | null>(null);
  const shown = text ?? String(value).replace('.', ',');
  return (
    <Field label={label}>
      <span className="sd-num">
        <input
          className="st-mono"
          inputMode="decimal"
          maxLength={6}
          aria-label={label}
          value={shown}
          onChange={(e) => {
            const v = e.target.value.replace(/[^\d,.-]/g, '');
            setText(v);
            const n = Number(v.replace(',', '.'));
            if (v && Number.isFinite(n) && n >= min && n <= max) onChange(unit === 'm' ? cm(n) : Math.round(n));
          }}
          onBlur={() => setText(null)}
        />
        <small>{unit}</small>
      </span>
    </Field>
  );
}

/** Des personnes d'exemple, une par place. */
export const extras = (s: StudioDoc): Seat[] => s.set.table.places.map((at, i) => ({ id: String(i + 1), at, look: [i, i, i, (i + 1) % 2] }));
/** Ce que regarde chaque caméra : la première, tout le monde ; les autres, une place chacune. */
export const looksAt = (s: StudioDoc) => Object.fromEntries(s.cameras.map((c, i) => [c.id, i ? String(((i - 1) % s.set.table.places.length) + 1) : '']));

/** Met un objet du plateau à cette place. */
export function put(x: StudioDoc, h: Hit, px: number, pz: number) {
  const [a, b] = [five(px), five(pz)];
  if (h.kind === 'seat') x.set.table.places[Number(h.id) - 1] = angleOf(px, pz);
  if (h.kind === 'screen') for (const y of x.set.screens) if (y.id === h.id) [y.x, y.z] = [a, b];
  if (h.kind === 'cam') {
    const high = placedCams(x).find((c) => c.id === h.id)?.y ?? 1.4;
    for (const y of x.cameras) if (y.id === h.id) [y.x, y.z, y.h] = [a, b, high];
  }
}

/** Donne `n` places à la table ; celles qu'on a déplacées restent où elles sont. */
export function setPlaces(x: StudioDoc, n: number) {
  const l = x.set.table.places;
  const usual = String(l) === String(spread(l.length));
  x.set.table.places = usual ? spread(n) : n < l.length ? l.slice(0, n) : [...l, ...Array.from({ length: n - l.length }, (_, i) => (l[l.length - 1] + 45 * (i + 1)) % 360)];
  x.set.table.host = Math.min(x.set.table.host, n - 1);
}

export function SetTab({ s, edit }: { s: StudioDoc; edit: Edit }) {
  const [sel, setSel] = useState<Hit | null>(s.set.screens[0] ? { kind: 'screen', id: s.set.screens[0].id } : null);
  const [drag, setDrag] = useState<{ h: Hit; x: number; z: number } | null>(null);
  const [size, setSize] = useState<{ w: number; d: number } | null>();
  const [sent, setSent] = useState<number | null>(null);
  const [over, setOver] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const now = drag ? structuredClone(s) : s;
  if (drag) put(now, drag.h, drag.x, drag.z);
  const { decor, table, screens } = now.set;
  const seats = extras(now);
  const is = (kind: Hit['kind'], id: string) => sel?.kind === kind && sel.id === id;
  const setScreen = (id: string, fn: (x: ScreenDoc) => void) => edit((x) => x.set.screens.filter((y) => y.id === id).forEach(fn));
  const places = (n: number) => edit((x) => setPlaces(x, n));
  const send = async (f: File | undefined) => {
    if (!f) return;
    if (!/\.glb$/i.test(f.name)) return toast(t('Choose a GLB file'), 'error');
    setSent(0);
    try {
      const d = await upload<{ file: string; name: string; size: number }>(`/api/studios/decor?name=${encodeURIComponent(f.name)}`, f, setSent);
      setSize(undefined);
      edit((x) => void (x.set.decor = { ...noDecor(), ...d }));
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setSent(null);
  };
  const addScreen = () => {
    const id = newId('e');
    edit((x) => {
      let n = 1;
      while (x.set.screens.some((y) => y.name === t('Screen {n}', { n }))) n++;
      x.set.screens.push({ id, name: t('Screen {n}', { n }), back: '', ...screenSpot(x.set.screens.length) });
    });
    setSel({ kind: 'screen', id });
  };
  const remove = async (name: string) => confirmDialog({ title: t('Remove {name}?', { name }), confirm: t('Remove'), danger: true });
  const cams = placedCams(now);
  const tags: Tag[] = [
    ...screens.map((x) => ({
      key: x.id,
      at: [x.x, (x.y || 1.6) + screenHigh(x) / 2 + 0.1, x.z] as Tag['at'],
      node: (
        <button type="button" className={`s3d-tag${is('screen', x.id) ? ' on' : ''}`} onClick={() => setSel({ kind: 'screen', id: x.id })}>
          <b>{x.name}</b>
        </button>
      ),
    })),
    ...seats.map((x) => ({ key: x.id, at: overSeat(table, x), node: <span className="s3d-tag n"><b>{x.id}</b></span> })),
    ...now.cameras.flatMap((c, i) => (is('cam', c.id) ? [{ key: c.id, at: [cams[i].x, cams[i].y + 0.36, cams[i].z] as Tag['at'], node: <span className="s3d-tag on"><b>{c.name}</b></span> }] : [])),
  ];
  return (
    <div className="pl3">
      <Stage3D
        model={modelOf(now, seats, looksAt(now), decorUrl)}
        mood={moodOf(now, now.lights.scenes.find((x) => x.looks.some((y) => y.level))?.looks)}
        state={{ lamps: false, screen: sel?.kind === 'screen' ? sel.id : '', cam: sel?.kind === 'cam' ? sel.id : '' }}
        view={{ size: 6.7, tilt: 32, cy: -0.045 }}
        tags={tags}
        onPick={(h) => h && h.kind !== 'seat' && setSel(h)}
        moves={['screen', 'cam', 'seat']}
        onMove={(h, x, z, end) => (end ? (setDrag(null), edit((d) => put(d, h, x, z))) : setDrag({ h, x, z }))}
        onDecor={setSize}
      />
      <aside>
        <section>
          <h3>{t('Decor')}</h3>
          {decor.file && (
            <>
              <div className="pl3-glb">
                <i>
                  <Box size={20} />
                </i>
                <span>
                  <b>{decor.name}</b>
                  <small className={size === null ? 'bad' : ''}>{size === null ? t('This file does not open') : `${Math.max(0.1, decor.size / 1e6).toFixed(1).replace('.', ',')} ${t('MB')}${size ? `, ${size.w.toFixed(1).replace('.', ',')} × ${size.d.toFixed(1).replace('.', ',')} m` : ''}`}</small>
                </span>
                <IconButton tip={t('Remove')} ghost icon={<Trash2 size={15} />} onClick={async () => (await remove(decor.name)) && edit((x) => void (x.set.decor = noDecor()))} />
              </div>
              <div className="pl3-three">
                <Metres label="X" value={decor.x} min={-30} onChange={(n) => edit((x) => void (x.set.decor.x = n))} />
                <Metres label="Z" value={decor.z} min={-30} onChange={(n) => edit((x) => void (x.set.decor.z = n))} />
                <Metres label={t('Rotation')} unit="°" value={decor.turn} max={359} onChange={(n) => edit((x) => void (x.set.decor.turn = n))} />
              </div>
            </>
          )}
          <button
            type="button"
            className={`pl3-drop${over ? ' on' : ''}`}
            disabled={sent !== null}
            onClick={() => file.current?.click()}
            onDragOver={(e) => (e.preventDefault(), setOver(true))}
            onDragLeave={() => setOver(false)}
            onDrop={(e) => (e.preventDefault(), setOver(false), void send(e.dataTransfer.files[0]))}
          >
            <CloudUpload size={18} />
            {sent !== null ? `${Math.round(sent * 100)} %` : decor.file ? t('Drop another GLB file') : t('Drop a GLB file')}
          </button>
          <input ref={file} type="file" accept=".glb,model/gltf-binary" hidden onChange={(e) => (void send(e.target.files?.[0]), (e.target.value = ''))} />
        </section>
        <section>
          <h3>{t('Table')}</h3>
          <div className="pl3-two">
            <Field label={t('Shape')}>
              <Dropdown
                value={table.shape}
                options={[
                  { value: 'round', label: t('Round') },
                  { value: 'rect', label: t('Rectangular') },
                  { value: 'none', label: t('Already in the decor') },
                ]}
                onChange={(v) => edit((x) => void (x.set.table.shape = v as typeof table.shape))}
              />
            </Field>
            <Metres label={table.shape === 'rect' ? t('Width') : t('Diameter')} value={table.size} min={0.4} max={8} onChange={(n) => edit((x) => void (x.set.table.size = n))} />
            {table.shape === 'rect' && <Metres label={t('Depth')} value={table.depth} min={0.4} max={5} onChange={(n) => edit((x) => void (x.set.table.depth = n))} />}
            <Metres label={t('Places')} unit="" value={table.places.length} min={1} max={16} onChange={places} />
            <Field label={t('studios|Host')}>
              <Dropdown value={String(table.host)} options={table.places.map((_, i) => ({ value: String(i), label: t('Place {n}', { n: i + 1 }) }))} onChange={(v) => edit((x) => void (x.set.table.host = Number(v)))} />
            </Field>
          </div>
        </section>
        <section>
          <h3>
            {t('Set screens')}
            <Button size="sm" icon={<Plus size={13} />} disabled={screens.length > 7} onClick={addScreen}>
              {t('Screen')}
            </Button>
          </h3>
          {screens.map((x) => (
            <div key={x.id} className={`pl3-it${is('screen', x.id) ? ' on' : ''}`}>
              <button type="button" className="pl3-row" aria-expanded={is('screen', x.id)} onClick={() => setSel(is('screen', x.id) ? null : { kind: 'screen', id: x.id })}>
                <Monitor size={17} />
                <span>
                  <b>{x.name}</b>
                  <small>
                    {x.tall ? '9:16' : '16:9'}, {metres(x.width)}
                  </small>
                </span>
              </button>
              {is('screen', x.id) && (
                <div className="pl3-ed">
                  <div className="sd-row">
                    <input aria-label={t('Name')} value={x.name} maxLength={60} onChange={(e) => setScreen(x.id, (y) => void (y.name = e.target.value))} />
                    <IconButton tip={t('Remove')} ghost icon={<Trash2 size={14} />} onClick={async () => (await remove(x.name)) && edit((d) => void (d.set.screens = d.set.screens.filter((y) => y.id !== x.id)))} />
                  </div>
                  <div className="pl3-two">
                    <Segmented
                      value={x.tall ? 'tall' : 'wide'}
                      onChange={(v) => setScreen(x.id, (y) => void (y.tall = v === 'tall'))}
                      options={[
                        { value: 'wide', label: '16:9' },
                        { value: 'tall', label: '9:16' },
                      ]}
                    />
                    <Switch label={t('On a stand')} checked={x.stand} onChange={(on) => setScreen(x.id, (y) => void (y.stand = on))} />
                    <Metres label={t('Width')} value={x.width} min={0.2} max={12} onChange={(n) => setScreen(x.id, (y) => void (y.width = n))} />
                    <Metres label={t('Height')} value={x.y} min={0.1} max={15} onChange={(n) => setScreen(x.id, (y) => void (y.y = n))} />
                    <Metres label={t('Rotation')} unit="°" value={x.turn} max={359} onChange={(n) => setScreen(x.id, (y) => void (y.turn = n))} />
                    <Field label={t('At rest')}>
                      <Dropdown
                        value={x.back}
                        options={[
                          { value: '', label: t('Background of the show') },
                          { value: 'black', label: t('Black') },
                        ]}
                        onChange={(v) => setScreen(x.id, (y) => void (y.back = v))}
                      />
                    </Field>
                  </div>
                </div>
              )}
            </div>
          ))}
        </section>
        {now.cameras.length > 0 && (
          <section>
            <h3>{t('Cameras')}</h3>
            {now.cameras.map((c, i) => (
              <div key={c.id} className={`pl3-it${is('cam', c.id) ? ' on' : ''}`}>
                <button type="button" className="pl3-row" aria-expanded={is('cam', c.id)} onClick={() => setSel(is('cam', c.id) ? null : { kind: 'cam', id: c.id })}>
                  <Video size={17} />
                  <span>
                    <b>{c.name}</b>
                  </span>
                </button>
                {is('cam', c.id) && (
                  <div className="pl3-ed pl3-three">
                    {(['x', 'z'] as const).map((k) => (
                      <Metres key={k} label={k.toUpperCase()} value={cams[i][k]} min={-30} onChange={(n) => edit((d) => d.cameras.filter((y) => y.id === c.id).forEach((y) => Object.assign(y, { x: cams[i].x, z: cams[i].z, h: cams[i].y, [k]: n })))} />
                    ))}
                    <Metres label={t('Height')} value={cams[i].y} min={0.1} max={15} onChange={(n) => edit((d) => d.cameras.filter((y) => y.id === c.id).forEach((y) => Object.assign(y, { x: cams[i].x, z: cams[i].z, h: n })))} />
                  </div>
                )}
              </div>
            ))}
          </section>
        )}
      </aside>
    </div>
  );
}
