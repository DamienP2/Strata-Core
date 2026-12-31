// L'onglet Caméras d'un studio : son nombre de caméras, l'image de chacune et de quoi la commander ; puis ses autres
// sources (un ordinateur, un lecteur).
import { Laptop, Video } from 'lucide-react';
import { Dropdown, Field, Segmented, t } from '@strata/ui';
import { Link } from './Link';
import { linesOf, type CameraDoc, type LineDoc } from './model';
import { Card, Name, Password, picOf, Shot, Test, TestAll, Top, type Tab } from './parts';
import { sourceOptions } from './sources';

function Cam({ c, n, tab }: { c: CameraDoc; n: number; tab: Tab }) {
  const { edit, g } = tab;
  const set = (fn: (c: CameraDoc) => void) => edit((x) => void x.cameras.filter((y) => y.id === c.id).forEach(fn));
  const { address, port, user, password, kind } = c;
  return (
    <Card shot={<Shot src={picOf(g, c.source)} n={n} icon={Video} pill={<Link g={g} source={c.source} />} />}>
      <Name value={c.name} onChange={(v) => set((x) => void (x.name = v))}>
        <Segmented
          value={kind}
          options={[
            { value: 'ptz', label: t('Motorized') },
            { value: 'fixed', label: t('Fixed') },
          ]}
          onChange={(v) => set((x) => void (x.kind = v))}
        />
      </Name>
      <Field label={t('Picture')}>
        <Dropdown value={c.source} placeholder={t('Choose a source')} options={sourceOptions(g, c.source)} onChange={(v) => set((x) => void (x.source = v))} />
      </Field>
      {kind === 'ptz' && (
        <>
          <div className="sd-two port">
            <Field label={t('VISCA address')}>
              <input className="st-mono" placeholder="10.0.0.20" value={address} onChange={(e) => set((x) => void (x.address = e.target.value.trim()))} />
            </Field>
            <Field label={t('Port')}>
              <input className="st-mono" inputMode="numeric" placeholder="52381" maxLength={5} value={port || ''} onChange={(e) => set((x) => void (x.port = Math.min(65535, Number(e.target.value.replace(/\D/g, '')))))} />
            </Field>
          </div>
          <div className="sd-two">
            <Field label={t('User')}>
              <input placeholder="admin" value={user} autoComplete="off" maxLength={128} onChange={(e) => set((x) => void (x.user = e.target.value))} />
            </Field>
            <Field label={t('Password')}>
              <Password value={password} onChange={(v) => set((x) => void (x.password = v))} />
            </Field>
          </div>
          <Test tab={tab} what="camera" id={c.id} body={{ kind, address, port, user, password }} off={!address} />
        </>
      )}
    </Card>
  );
}

function Other({ l, n, tab }: { l: LineDoc; n: number; tab: Tab }) {
  const { edit, g } = tab;
  const set = (fn: (l: LineDoc) => void) => edit((x) => x.lines?.filter((y) => y.id === l.id).forEach(fn));
  return (
    <Card shot={<Shot src={picOf(g, l.source)} n={String.fromCharCode(64 + n)} icon={Laptop} pill={<Link g={g} source={l.source} />} />}>
      <Name value={l.name} onChange={(v) => set((x) => void (x.name = v))} />
      <Field label={t('Picture')}>
        <Dropdown value={l.source} placeholder={t('Choose a source')} options={sourceOptions(g, l.source)} onChange={(v) => set((x) => void (x.source = v))} />
      </Field>
    </Card>
  );
}

export function CamerasTab(tab: Tab) {
  const { s } = tab;
  return (
    <>
      <section>
        <Top title={t('Cameras')} k="cameras" tab={tab}>
          {s.cameras.some((c) => c.kind === 'ptz') && <TestAll />}
        </Top>
        <div className="sx-cards">
          {s.cameras.map((c, i) => (
            <Cam key={c.id} c={c} n={i + 1} tab={tab} />
          ))}
        </div>
      </section>
      <section>
        <Top title={t('Other sources')} k="other" tab={tab} />
        <div className="sx-cards">
          {linesOf(s, 'other').map((l, i) => (
            <Other key={l.id} l={l} n={i + 1} tab={tab} />
          ))}
        </div>
      </section>
    </>
  );
}
