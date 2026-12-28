// Les flux IP : la fenêtre « Nouvelle entrée ».
import { useState } from 'react';
import { Globe } from 'lucide-react';
import { Dropdown, Segmented, t } from '@strata/ui';
import { CopyValue, NewFlowModal, Num, Row } from '../NewFlow';
import { useHardware } from '../hardware/common';
import { useResource } from '../../resource';
import type { GatesView } from '../gateDoc';
import { closings, type Input, type ProtoOpts, type StreamsView } from './model';
import { isYoutube } from './proto';

/** Les types proposés pour une nouvelle source (le premier par défaut). */
export type Tab = 'srt' | 'rtmp' | 'rtsp' | 'https' | 'youtube' | 'udp' | 'rtp' | 'rist';

const SRC_TABS: [Tab, string][] = [
  ['srt', 'SRT'],
  ['rtmp', 'RTMP'],
  ['rtsp', 'RTSP'],
  ['https', 'HTTP(S)'],
  ['youtube', 'YouTube'],
  ['udp', 'UDP'],
  ['rtp', 'RTP'],
  ['rist', 'RIST'],
];

/** Une clé de flux RTMP : « k7f2-9qx1 ». */
function newKey(): string {
  const a = 'abcdefghijkmnpqrstuvwxyz23456789';
  const pick = (n: number) => Array.from(crypto.getRandomValues(new Uint8Array(n)), (b) => a[b % a.length]).join('');
  return `${pick(4)}-${pick(4)}`;
}

/** Un mot de passe à donner : « k7f2-9qx1-mv84 ». */
const newPass = () => `${newKey()}-${newKey().slice(0, 4)}`;

/** Ce qui peut passer par Gate, et ce qui s'y reçoit. */
const BY_GATE: Tab[] = ['srt', 'rtmp', 'rtsp', 'https', 'rist'];
const RECEIVED: Tab[] = ['srt', 'rtmp', 'rist'];

/** « 10.0.0.12:9000 » ou « srt://10.0.0.12:9000 » : l'adresse avec son protocole. */
const withScheme = (scheme: string, v: string) => {
  const x = v.trim();
  if (!x) return '';
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(x) ? x : `${scheme}://${x}`;
};

/** Un port libre à partir de `from`, que n'écoute aucune autre source de ces flux. */
function freePort(from: number, urls: string[]): number {
  const used = new Set(urls.map((u) => Number(/:(\d+)(\/|$)/.exec(u.split('://')[1] ?? '')?.[1] ?? 0)));
  let p = from;
  while (used.has(p)) p++;
  return p;
}

/** La fenêtre « Nouvelle entrée » : le type, son nom, et seulement ce que ce type demande. */
export function NewStream({ type, onType, data, onClose, onCreate }: { type: Tab; onType: (t: Tab) => void; data: StreamsView; onClose: () => void; onCreate: (v: Input) => void }) {
  const hw = useHardware();
  const urls = [...data.inputs.map((x) => x.url), ...data.outputs.map((x) => x.url)];
  const [name, setName] = useState('');
  const [listen, setListen] = useState(true);
  const [addr, setAddr] = useState('');
  const [port, setPort] = useState(() => freePort(9000, urls));
  const [latency, setLatency] = useState(120);
  const [secret, setSecret] = useState('');
  const [transport, setTransport] = useState<'tcp' | 'udp'>('tcp');
  const [iface, setIface] = useState('');
  const [profile, setProfile] = useState<'simple' | 'main'>('main');
  // RTMP reçu : le Core écoute ; l'adresse et la clé à donner à qui pousse le flux.
  const [key] = useState(newKey);
  const rtmpPort = freePort(1935, data.inputs.filter((x) => x.url.startsWith('rtmp')).map((x) => x.url));
  // Par Gate : on me l'envoie (une adresse et un mot de passe à donner), ou je vais le chercher.
  const gates = (useResource<GatesView>('/api/gates', 'gates', { quiet: true }).data?.gates ?? []).filter((g) => g.sources && !g.spare);
  const [via, setVia] = useState('');
  const [hours, setHours] = useState(4);
  const [given] = useState(newPass);
  const gate = BY_GATE.includes(type) ? gates.find((g) => g.id === via) : undefined;
  const sent = listen && RECEIVED.includes(type);
  const gatePort = freePort(9000, data.inputs.map((x) => x.url));
  const nics = (hw?.[0].nics ?? []).filter((n) => n.ipv4.length > 0);
  const ifaces = [{ value: '', label: t('Automatic') }, ...nics.map((n) => ({ value: n.ipv4[0].split('/')[0], label: `${n.name} · ${n.ipv4[0].split('/')[0]}` }))];
  const pass = <input type="password" className="st-mono" autoComplete="new-password" value={secret} placeholder="—" onChange={(e) => setSecret(e.target.value)} />;
  const addrIn = (ph: string) => <input className="st-mono" value={addr} placeholder={ph} onChange={(e) => setAddr(e.target.value)} />;
  // Ce que demande chaque type, et le flux qui en sort.
  let fields: React.ReactNode = null;
  let url = '';
  let opts: ProtoOpts = {};
  let ok = true;
  if (type === 'srt') {
    fields = (
      <>
        <Row label={t('Mode')}>
          <Segmented<'l' | 'c'>
            value={listen ? 'l' : 'c'}
            onChange={(v) => setListen(v === 'l')}
            options={[
              { value: 'l', label: t('Listener') },
              { value: 'c', label: t('Caller') },
            ]}
          />
        </Row>
        {listen ? (
          <Row label={t('Port')}>
            <Num value={port} onChange={setPort} max={65535} />
          </Row>
        ) : (
          <Row label={t('Address')}>{addrIn('srt://10.0.0.80:9000')}</Row>
        )}
        <Row label={t('Latency')}>
          <Num value={latency} onChange={setLatency} unit="ms" max={10000} />
        </Row>
        <Row label={t('Passphrase')}>{pass}</Row>
      </>
    );
    url = listen ? `srt://:${port}` : withScheme('srt', addr);
    opts = { srtMode: listen ? 'listener' : 'caller', srtLatencyMs: latency, srtPassphrase: secret };
    ok = (listen ? port > 0 : !!addr.trim()) && (!secret || (secret.length >= 10 && secret.length <= 79));
  } else if (type === 'rtmp') {
    fields = (
      <>
        <Row label={t('Address')}>
          <CopyValue value={`rtmp://${location.hostname}${rtmpPort === 1935 ? '' : `:${rtmpPort}`}/live`} />
        </Row>
        <Row label={t('Key')}>
          <CopyValue value={key} />
        </Row>
      </>
    );
    url = `rtmp://0.0.0.0:${rtmpPort}/live/${key}`;
    opts = { rtmpListen: true };
  } else if (type === 'rtsp') {
    fields = (
      <>
        <Row label="URL">{addrIn('rtsp://')}</Row>
        <Row label={t('Transport')}>
          <Segmented<'tcp' | 'udp'> value={transport} onChange={setTransport} options={[{ value: 'tcp', label: 'TCP' }, { value: 'udp', label: 'UDP' }]} />
        </Row>
      </>
    );
    url = withScheme('rtsp', addr);
    opts = { rtspTransport: transport };
    ok = !!addr.trim();
  } else if (type === 'https') {
    fields = <Row label="URL">{addrIn('https://…/index.m3u8')}</Row>;
    url = withScheme('https', addr);
    ok = /^https?:\/\/.+/.test(url) && !isYoutube(url);
  } else if (type === 'youtube') {
    fields = <Row label="URL">{addrIn('https://www.youtube.com/watch?v=…')}</Row>;
    url = withScheme('https', addr);
    ok = isYoutube(url);
  } else if (type === 'udp' || type === 'rtp') {
    fields = (
      <>
        <Row label={t('Address')}>{addrIn(type === 'udp' ? '239.1.0.1:1234' : '239.1.0.1:5004')}</Row>
        <Row label={t('Interface')}>
          <Dropdown value={iface} options={ifaces} onChange={setIface} />
        </Row>
      </>
    );
    const a = addr.trim().replace(/^[a-z]+:\/\/@?/i, '');
    url = a ? `${type}://@${a}` : '';
    opts = { localAddress: iface };
    ok = /^[^:\s]+:\d+$/.test(a);
  } else if (type === 'rist') {
    fields = (
      <>
        <Row label={t('Address')}>{addrIn('rist://@:8000')}</Row>
        <Row label={t('Profile')}>
          <Segmented<'simple' | 'main'> value={profile} onChange={setProfile} options={[{ value: 'simple', label: 'Simple' }, { value: 'main', label: 'Main' }]} />
        </Row>
        {profile === 'main' && <Row label={t('Secret')}>{pass}</Row>}
      </>
    );
    url = withScheme('rist', addr);
    opts = { ristProfile: profile, ristSecret: profile === 'main' ? secret : '' };
    ok = !!addr.trim();
  }
  if (gate) {
    const lat = (
      <Row label={t('Latency')}>
        <Num value={latency} onChange={setLatency} unit="ms" max={10000} />
      </Row>
    );
    const at = gate.domain || gate.host;
    if (sent) {
      ok = type === 'rtmp' || gatePort <= 9049;
      url = type === 'srt' ? `srt://:${gatePort}` : type === 'rist' ? `rist://@:${gatePort}` : `rtmp://0.0.0.0:1935/${key}/live`;
      opts = type === 'srt' ? { srtMode: 'listener', srtLatencyMs: latency, srtPassphrase: given } : type === 'rist' ? { ristProfile: 'main', ristSecret: given } : { rtmpListen: true };
    } else if (type === 'rtmp' || type === 'rist') {
      url = withScheme(type, addr);
      opts = type === 'rist' ? { ristProfile: 'main', ristSecret: secret } : {};
      ok = !!addr.trim();
    }
    const secretRow = type === 'srt' || type === 'rist' ? <Row label={t('Password')}>{sent ? <CopyValue value={given} /> : pass}</Row> : null;
    fields = (
      <>
        {RECEIVED.includes(type) && (
          <Row label={t('Mode')}>
            <Segmented<'l' | 'c'>
              value={listen ? 'l' : 'c'}
              onChange={(v) => setListen(v === 'l')}
              options={[
                { value: 'l', label: t('It is sent to me') },
                { value: 'c', label: t('I go and get it') },
              ]}
            />
          </Row>
        )}
        {sent ? (
          <Row label={t('To give')}>
            <CopyValue value={type === 'rtmp' ? `rtmp://${at}/${key}` : `${type}://${at}:${gatePort}`} />
          </Row>
        ) : (
          <Row label={t('Address')}>{addrIn(type === 'https' ? 'https://…/index.m3u8' : `${type}://live.partenaire.example`)}</Row>
        )}
        {sent && type === 'rtmp' && (
          <Row label={t('Key')}>
            <CopyValue value="live" />
          </Row>
        )}
        {secretRow}
        {type === 'srt' && lat}
        <Row label={t('Closes')}>
          <Dropdown value={String(hours)} options={closings()} onChange={(v) => setHours(Number(v))} />
        </Row>
      </>
    );
  }
  return (
    <NewFlowModal
      title={t('New input')}
      sub={SRC_TABS.find((x) => x[0] === type)?.[1] ?? ''}
      icon={<Globe size={16} />}
      valid={!!name.trim() && ok && !!url}
      onClose={onClose}
      onCreate={() => onCreate({ id: '', name: name.trim(), url, enabled: true, format: '', relay: true, relayPort: 0, opts, ...(gate ? { gate: { id: gate.id, hours } } : {}) })}
    >
      <Row label={t('Type')}>
        <Dropdown value={type} options={SRC_TABS.map(([value, label]) => ({ value, label }))} onChange={(v) => onType(v as Tab)} />
      </Row>
      <Row label={t('Name')}>
        <input value={name} placeholder={t('Name of the flow')} onChange={(e) => setName(e.target.value)} />
      </Row>
      {gates.length > 0 && BY_GATE.includes(type) && (
        <Row label={t('Goes through')}>
          <Segmented value={gate?.id ?? ''} onChange={setVia} options={[{ value: '', label: t('Local network') }, ...gates.map((g) => ({ value: g.id, label: g.name }))]} />
        </Row>
      )}
      {fields}
    </NewFlowModal>
  );
}
