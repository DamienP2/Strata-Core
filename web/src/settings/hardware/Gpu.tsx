// Réglages › Matériel › GPU : chaque GPU (NVIDIA, Intel, AMD), son pilote, son nœud de rendu, ce
// qu'il encode et décode, sa charge. Les applis lisent les mêmes informations pour choisir leur GPU.
import { useState } from 'react';
import { Gpu as GpuIcon, RefreshCw } from 'lucide-react';
import { Empty, formatBytes, t } from '@strata/ui';
import { api } from '../../api';
import { friendly } from '../../errors';
import { usePoll } from '../../poll';
import { PageHero } from '../PageHero';
import { Bento, Tile } from '../Bento';
import { BigMeter, Kv, State } from './bits';

export interface GpuUsage {
  gpu: number;
  encoder: number;
  decoder: number;
  memoryUsedMb: number;
  temperature?: number | null;
}

export interface Gpu {
  pci: string;
  vendor: 'nvidia' | 'intel' | 'amd' | 'other';
  name: string;
  driver?: string | null;
  driverVersion?: string | null;
  renderNode?: string | null;
  memoryMb?: number | null;
  api?: 'nvenc' | 'vaapi' | null;
  encode: string[];
  decode: string[];
  ready: boolean;
  note?: string | null;
  usage?: GpuUsage | null;
}

const VENDOR: Record<Gpu['vendor'], string> = { nvidia: 'NVIDIA', intel: 'Intel', amd: 'AMD', other: '—' };
const API: Record<string, string> = { nvenc: 'NVENC / NVDEC', vaapi: 'VA-API' };

/** Un GPU : sa charge en tête (s'il la donne), puis ce qu'il est et ce qu'il sait faire. */
function GpuTile({ g }: { g: Gpu }) {
  const codecs = (v: string[]) => (v.length ? v.map((c) => c.toUpperCase()).join(' · ') : null);
  const u = g.usage;
  const gb = (mb: number) => formatBytes(mb * 1048576);
  const what = [
    <Kv key="maker" label={t('Maker')}>{VENDOR[g.vendor]}</Kv>,
    <Kv key="driver" label={t('Driver')}>{[g.driver, g.driverVersion].filter(Boolean).join(' · ') || null}</Kv>,
    <Kv key="node" label={t('Render node')}>{g.renderNode}</Kv>,
    <Kv key="mem" label={t('Memory')}>{g.memoryMb ? gb(g.memoryMb) : null}</Kv>,
    <Kv key="pci" label="PCI">{g.pci}</Kv>,
  ];
  const can = [
    <Kv key="api" label={t('Interface')}>{g.api ? API[g.api] : null}</Kv>,
    <Kv key="enc" label={t('Encodes')}>{codecs(g.encode)}</Kv>,
    <Kv key="dec" label={t('Decodes')}>{codecs(g.decode)}</Kv>,
    ...(u?.temperature != null ? [<Kv key="temp" label={t('Temperature')}>{`${Math.round(u.temperature)} °C`}</Kv>] : []),
  ];
  return (
    <Tile icon={<GpuIcon size={15} />} title={g.name} span={2} right={g.ready ? <State tone="ok">{t('Ready')}</State> : <State tone="warn">{t('Driver to install')}</State>}>
      {g.note && <p className="core-warn">{friendly(g.note)}</p>}
      {u ? (
        <>
          <div className="core-gpu-use">
            <BigMeter label="GPU" value={`${Math.round(u.gpu)} %`} pct={u.gpu} />
            <BigMeter label={t('Encoder')} value={`${Math.round(u.encoder)} %`} pct={u.encoder} />
            <BigMeter label={t('Decoder')} value={`${Math.round(u.decoder)} %`} pct={u.decoder} />
            <BigMeter
              label={t('Memory')}
              value={g.memoryMb ? `${Math.round(u.memoryUsedMb / 1024)} / ${gb(g.memoryMb)}` : gb(u.memoryUsedMb)}
              pct={g.memoryMb ? (u.memoryUsedMb / g.memoryMb) * 100 : null}
            />
          </div>
          <div className="core-gpu-cols">
            <div className="core-lines">{what}</div>
            <div className="core-lines">{can}</div>
          </div>
        </>
      ) : (
        <div className="core-lines">
          {what}
          {can}
        </div>
      )}
    </Tile>
  );
}

export function GpuPage() {
  // Les GPU seulement (pas tout le matériel), et seulement quand l'onglet est visible.
  const polled = usePoll<{ gpus: Gpu[] }>('/api/hardware/gpus', 3000);
  // « Rechercher » : sa réponse sert jusqu'à la lecture régulière suivante (sans rendu de plus).
  const [fresh, setFresh] = useState<{ gpus: Gpu[]; after: typeof polled } | null>(null);
  const gpus = (fresh && fresh.after === polled ? fresh.gpus : null) ?? polled?.gpus ?? null;
  const read = () =>
    api<{ gpus: Gpu[] }>('GET', '/api/hardware/gpus')
      .then((r) => setFresh({ gpus: r.gpus, after: polled }))
      .catch(() => {});
  return (
    <>
      <PageHero
        icon={<GpuIcon size={26} />}
        title="GPU"
        actions={
          <button type="button" className="st-btn" onClick={() => void read()}>
            <RefreshCw size={14} /> {t('Look again')}
          </button>
        }
      />
      {gpus && gpus.length === 0 && (
        <div className="core-empty">
          <Empty icon={GpuIcon} text={t('No GPU: the apps encode and render with the processors.')} />
        </div>
      )}
      {gpus && gpus.length > 0 && (
        <Bento>
          {gpus.map((g) => (
            <GpuTile key={g.pci} g={g} />
          ))}
        </Bento>
      )}
    </>
  );
}

