// L'onglet Plateau d'un studio : son décor (un fichier GLB), sa table et ses places, ses écrans, ses caméras, dans un
// modèle en trois dimensions où l'on déplace chacun à la main.
import { useRef, useState } from 'react';
import { Box, CloudUpload, Crosshair, Monitor, Plus, Trash2, Video } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Field, IconButton, Segmented, Switch, t, tn, toast } from '@strata/ui';
import { upload } from '../../api';
import { friendly } from '../../errors';
import { newId, noDecor, type StudioDoc } from './model';
import type { Hit, Seat } from './plateau/plateau';
import { angleOf, around, facing, modelOf, moodOf, overSeat, placedCams, RADIO, radioPlaces, screenHigh, screenSpot, spread, type ScreenDoc } from './plateau/set';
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
export const looksAt = (s: StudioDoc) => Object.fromEntries(s.cameras.map((c, i) => [c.id, i && c.turn == null ? String(((i - 1) % s.set.table.places.length) + 1) : '']));

/** Vers où regarde une caméra qu'on n'a pas tournée : sa place, ou la table. */
const aimOf = (s: StudioDoc, id: string, from: { x: number; z: number }) => {
  const at = s.set.table.places[Number(looksAt(s)[id]) - 1];
  return facing(from, at === undefined ? { x: 0, z: 0 } : around(s.set.table, at));
};

/** Met un objet du plateau à cette place. */
export function put(x: StudioDoc, h: Hit, px: number, pz: number) {
  const [a, b] = [five(px), five(pz)];
  if (h.kind === 'seat') x.set.table.places[Number(h.id) - 1] = angleOf(px, pz);
  if (h.kind === 'screen') for (const y of x.set.screens) if (y.id === h.id) [y.x, y.z] = [a, b];
  if (h.kind === 'cam') {
    const high = placedCams(x).find((c) => c.id === h.id)?.y ?? 1.4;
    for (const y of x.cameras) if (y.id === h.id) [y.x, y.z, y.h] = [a, b, high];
  }
  if (h.kind === 'turn') {
    const at = placedCams(x).find((c) => c.id === h.id);
    for (const y of x.cameras) if (at && y.id === h.id) y.turn = facing(at, { x: px, z: pz });
  }
}

/** Donne `n` places à la table ; celles qu'on a déplacées restent où elles sont. */
export function setPlaces(x: StudioDoc, n: number) {
  const { places: l, shape, turn = 0 } = x.set.table;
  if (shape === 'radio') n = Math.min(n, RADIO.most);
  const byUse = shape === 'radio' ? (k: number) => radioPlaces(k, turn) : spread;
  const usual = String(l) === String(byUse(l.length));
  x.set.table.places = usual ? byUse(n) : n < l.length ? l.slice(0, n) : [...l, ...Array.from({ length: n - l.length }, (_, i) => (l[l.length - 1] + 45 * (i + 1)) % 360)];
  x.set.table.host = Math.min(x.set.table.host, n - 1);
}

/** Change de table : chacun retrouve une place à son bord. */
export function setShape(x: StudioDoc, shape: StudioDoc['set']['table']['shape']) {
  const t = x.set.table;
  if (shape === t.shape) return;
  const n = t.places.length;
  Object.assign(t, { shape }, shape === 'radio' ? { size: RADIO.size, depth: RADIO.depth, turn: RADIO.turn } : { turn: 0 });
  t.places = shape === 'radio' ? radioPlaces(Math.min(n, RADIO.most), RADIO.turn) : spread(n);
  t.host = shape === 'radio' ? 0 : Math.min(t.host, n - 1);
}
/** Tourne la table, et ceux qui y sont assis avec elle. */
export function turnTable(x: StudioDoc, turn: number) {
  const t = x.set.table;
  t.places = t.places.map((a) => (((a + turn - (t.turn ?? 0)) % 360) + 360) % 360);
  t.turn = turn;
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
        state={{ lamps: false, screen: sel?.kind === 'screen' ? sel.id : '', cam: sel?.kind === 'cam' ? sel.id : '', grip: true }}
        view={{ size: 6.7, tilt: 32, cy: -0.045 }}
        tags={tags}
        onPick={(h) => h && h.kind !== 'seat' && h.kind !== 'turn' && setSel(h)}
        moves={['screen', 'cam', 'seat', 'turn']}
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
                  { value: 'radio', label: 'Radio', sub: t('5 people at most') },
                  { value: 'none', label: t('Already in the decor') },
                ]}
                onChange={async (v) => {
                  const gone = v === 'radio' ? table.places.length - RADIO.most : 0;
                  if (gone > 0 && !(await confirmDialog({ title: t('The radio table seats 5 people at most'), message: tn(gone, '{n} place is removed.', '{n} places are removed.'), confirm: t('Change the table') }))) return;
                  edit((x) => setShape(x, v as typeof table.shape));
                }}
              />
            </Field>
            <Metres label={table.shape === 'rect' ? t('Width') : table.shape === 'radio' ? t('Length') : t('Diameter')} value={table.size} min={0.4} max={8} onChange={(n) => edit((x) => void (x.set.table.size = n))} />
            {(table.shape === 'rect' || table.shape === 'radio') && <Metres label={t('Rotation')} unit="°" value={table.turn ?? 0} max={359} onChange={(n) => edit((x) => turnTable(x, n))} />}
            {(table.shape === 'rect' || table.shape === 'radio') && <Metres label={t('Depth')} value={table.depth} min={0.4} max={5} onChange={(n) => edit((x) => void (x.set.table.depth = n))} />}
            <Metres label={t('Places')} unit="" value={table.places.length} min={1} max={table.shape === 'radio' ? RADIO.most : 16} onChange={places} />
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
                    <Metres label={t('Rotation')} unit="°" value={c.turn ?? aimOf(now, c.id, cams[i])} max={359} onChange={(n) => edit((d) => d.cameras.filter((y) => y.id === c.id).forEach((y) => void (y.turn = n)))} />
                    <Button size="sm" className="pl3-aim" icon={<Crosshair size={13} />} disabled={c.turn == null} onClick={() => edit((d) => d.cameras.filter((y) => y.id === c.id).forEach((y) => void (y.turn = null)))}>
                      {t('Aim by itself')}
                    </Button>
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
