// La coque des réglages du Core pour les maquettes faites avec les vraies pages (core-mock.ts) : la
// barre du haut (le choix discret de la situation montrée, puis Annuler / Enregistrer du Core) et le
// menu des réglages, l'entrée `flow` des Flux allumée.
import { useState, type ReactNode } from 'react';
import {
  Archive, ArrowLeftRight, BellRing, BrainCircuit, CircleHelp, Clapperboard, Clock, CloudDownload, EthernetPort, FileCog, FlaskConical, Gauge, Globe, Gpu as GpuIcon, HardDrive,
  KeyRound, LayoutDashboard, LayoutGrid, MonitorPlay, Moon, Network, Newspaper, ScrollText, Server as ServersIcon, ServerCog, Settings as SettingsIcon, Sun, ToggleRight, Users,
} from 'lucide-react';
import { DialogHost, Dropdown, NavItem, NavSection, ServerClock, SidePage, Toasts, TopBar, setTheme, t } from '@strata/ui';
import { appIcon } from '../src/icons';
import { PendingButtons } from '../src/changes/Pending';
import { usePendingAt } from '../src/changes/store';
import { FLOW_ICON, FLOW_ORDER, flowLabel, type FlowKind } from '../src/settings/FlowHead';
import { APPS } from './core-mock';

function Nav({ flow }: { flow: FlowKind }) {
  const at = usePendingAt();
  const go = () => {};
  return (
    <>
      <div>
        <NavItem icon={LayoutDashboard} label={t('Overview')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Production')} />
        <NavItem icon={Clapperboard} label={t('Control rooms')} onClick={go} />
        <NavItem icon={Newspaper} label="MOS" onClick={go} />
        <NavItem icon={FileCog} label={t('Profiles')} onClick={go} />
        <NavItem icon={ServerCog} label={t('Storage servers')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Flows')} pending={at('/reglages/flux')} />
        {FLOW_ORDER.map((k) => (
          <NavItem key={k} icon={FLOW_ICON[k]} label={k === 'mire' ? t('Test patterns') : flowLabel(k)} on={k === flow} pending={at(`/reglages/flux/${k}`)} onClick={go} />
        ))}
        <NavItem icon={ArrowLeftRight} label={t('Flow management')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Plugins')} />
        <NavItem icon={LayoutGrid} label={t('Library')} onClick={go} />
        {APPS.map((a) => (
          <NavItem key={a.id} icon={appIcon(a.icon)} label={a.name} onClick={go} />
        ))}
      </div>
      <div>
        <NavSection title={t('Hardware')} />
        <NavItem icon={MonitorPlay} label={t('SDI cards')} onClick={go} />
        <NavItem icon={EthernetPort} label={t('Network')} onClick={go} />
        <NavItem icon={GpuIcon} label="GPU" onClick={go} />
        <NavItem icon={Clock} label={t('Synchro')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('Monitoring')} />
        <NavItem icon={ScrollText} label={t('Journal')} onClick={go} />
        <NavItem icon={BellRing} label={t('Alert sending')} onClick={go} />
        <NavItem icon={Network} label="SNMP" onClick={go} />
      </div>
      <div>
        <NavSection title={t('Access')} />
        <NavItem icon={Users} label={t('People')} onClick={go} />
        <NavItem icon={KeyRound} label={t('Directory')} onClick={go} />
      </div>
      <div>
        <NavSection title={t('System')} />
        <NavItem icon={Globe} label={t('Server')} onClick={go} />
        <NavItem icon={ServersIcon} label={t('Servers')} onClick={go} />
        <NavItem icon={ToggleRight} label={t('Features')} onClick={go} />
        <NavItem icon={BrainCircuit} label="IA" onClick={go} />
        <NavItem icon={Gauge} label={t('Tests')} onClick={go} />
        <NavItem icon={CloudDownload} label={t('Updates')} onClick={go} />
        <NavItem icon={Archive} label={t('Backups')} onClick={go} />
        <NavItem icon={HardDrive} label={t('Storage')} onClick={go} />
      </div>
    </>
  );
}

export function Shell({ flow, worlds, world, onWorld, children }: { flow: FlowKind; worlds: { id: string; label: string }[]; world: string; onWorld: (id: string) => void; children: ReactNode }) {
  const [dark, setDark] = useState(true);
  return (
    <div className="st-app">
      <TopBar
        module="Core"
        end={
          <>
            <span className="mq-sc" data-tip="Maquette : la situation montrée">
              <FlaskConical size={13} />
              <Dropdown value={world} options={worlds.map((x) => ({ value: x.id, label: x.label }))} onChange={onWorld} />
            </span>
            <PendingButtons apps={Object.fromEntries(APPS.map((a) => [a.id, a.name]))} />
            <ServerClock />
            <button
              type="button"
              className="st-help"
              title={t('Theme')}
              onClick={() => {
                setTheme(dark ? 'light' : 'dark');
                setDark(!dark);
              }}
            >
              {dark ? <Sun size={17} /> : <Moon size={17} />}
            </button>
            <button type="button" className="st-help" title={t('Help')}>
              <CircleHelp size={17} />
            </button>
            <button type="button" className="st-help on" title={t('Server settings')}>
              <SettingsIcon size={17} />
            </button>
          </>
        }
      />
      <div className="st-content">
        <SidePage className="core-settings" nav={<Nav flow={flow} />}>
          {children}
        </SidePage>
      </div>
      <DialogHost />
      <Toasts />
    </div>
  );
}
