// Flux › Gestion des flux : en haut, les entrées ou les sorties du serveur ; en bas, un onglet par
// type de flux (2110, SDI, NDI, IP, et les mires pour les entrées).
// - Sorties : la page Sorties d'avant, d'un type (Outputs.tsx) : ce qui sort, si elle envoie, le
//   plugin et son canal (lecture seule), ou la source routée ; une sortie libre prend une source ou
//   un canal d'un plugin ; × la libère.
// - Entrées : leur état (signal, format) et qui s'en sert (`/api/sources/inputs`) : les entrées des
//   plugins qui l'ont prise (lecture seule : elles se choisissent dans l'onglet Flux du plugin), les
//   plugins qui la lisent, les sorties qui l'envoient ; « + » l'envoie vers une sortie libre.
// Les adresses : manage.ts.
import { useEffect } from 'react';
import { ArrowLeftRight, MonitorUp, Plus } from 'lucide-react';
import { Empty, t, tc, toast } from '@strata/ui';
import { api } from '../api';
import { friendly } from '../errors';
import { plainName } from '../icons';
import { remember } from '../remember';
import { useResource } from '../resource';
import { navigate } from '../router';
import { PageHero } from './PageHero';
import { KIND_LABEL, PluginIcon, loadDests, useDests, useDestsPoll, type DestInfo } from './hardware/Dest';
import { Preview } from './hardware/Inputs';
import { OutputsList, SourceMenu, type Pick } from './Outputs';
import { KINDS, destKindOf, kindOfDest, managePath, type ManageKind, type Side } from './manage';

/** Une entrée du serveur, comme `/api/sources/inputs` la donne. */
interface InputInfo {
  key: string;
  kind: ManageKind;
  label: string;
  name: string;
  /** L'émetteur (ST 2110), le nom d'origine quand elle a un libellé. */
  detail: string;
  enabled: boolean;
  state: 'ok' | 'off' | 'nosignal' | 'waiting' | 'error' | 'unplugged' | 'on';
  format: string | null;
  /** Son aperçu (vide : aucun, coupée ou sans image). */
  preview: string;
  /** Ce qu'une sortie envoie pour l'envoyer ; absent : pas vers une sortie. */
  feed: string | null;
  usage: { inputs: { plugin: string; id: string; name: string }[]; readers: string[]; outputs: string[] };
}

interface InputsView {
  inputs: InputInfo[];
  plugins: { id: string; name: string; icon: string }[];
}

const LABEL: Record<ManageKind, () => string> = { '2110': () => '2110', sdi: () => 'SDI', ndi: () => 'NDI', ip: () => 'IP', mire: () => t('Test patterns') };

/** `allowed` : les types dont la fonction est en marche. */
export function ManagePage({ side, kind, allowed }: { side: Side; kind: ManageKind; allowed: ManageKind[] }) {
  useDestsPoll();
  const dests = useDests();
  const res = useResource<InputsView>('/api/sources/inputs', ['sources', 'outputs', 'apps', 'hardware', 'streams', 'patterns'], { ms: 2000 });
  useEffect(() => {
    remember('gestion', side);
    remember(`gestion.${side}`, kind);
  }, [side, kind]);
  const kinds = (s: Side) => KINDS[s].filter((k) => allowed.includes(k));
  const inputs = (res.data?.inputs ?? []).filter((x) => allowed.includes(x.kind));
  const outputs = dests.filter((d) => allowed.includes(kindOfDest(d.kind)));
  const count = (s: Side, k: ManageKind) => (s === 'in' ? inputs.filter((x) => x.kind === k).length : outputs.filter((d) => kindOfDest(d.kind) === k).length);
  return (
    <>
      <PageHero
        icon={<ArrowLeftRight size={26} />}
        title={t('Flow management')}
        tabs={[
          { id: 'in', label: t('Inputs'), count: res.data ? inputs.length : undefined },
          { id: 'out', label: t('Outputs'), count: outputs.length },
        ]}
        value={side}
        onTab={(v) => navigate(managePath(v as Side, kinds(v as Side).includes(kind) ? kind : kinds(v as Side)[0]))}
      />
      {side === 'out' ? (
        <OutputsList kind={destKindOf(kind) as DestInfo['kind']} />
      ) : (
        res.data && <InputsTable rows={inputs.filter((x) => x.kind === kind)} view={res.data} dests={dests} onChanged={() => void res.reload().catch(() => {})} />
      )}
      <nav className="core-bottom-tabs" aria-label={t('Type')}>
        {kinds(side).map((k) => (
          <button key={k} type="button" className={kind === k ? 'on' : undefined} aria-pressed={kind === k} onClick={() => navigate(managePath(side, k))}>
            {LABEL[k]()}
            <small>{count(side, k)}</small>
          </button>
        ))}
      </nav>
    </>
  );
}

/** L'état d'une entrée : sa pastille et ce qu'elle dit. */
function stateOf(i: InputInfo): { tone?: 'ok' | 'warn' | 'bad'; text: string } {
  switch (i.state) {
    case 'ok':
      return { tone: 'ok', text: i.format || t('Received') };
    case 'nosignal':
      return { tone: 'warn', text: t('No signal') };
    case 'error':
      return { tone: 'bad', text: t('Error') };
    case 'waiting':
      return { text: t('Waiting for a signal') };
    case 'unplugged':
      return { tone: 'warn', text: t('Not connected') };
    case 'off':
      return { text: t('Cut') };
    default:
      return { tone: 'ok', text: i.format || tc('flux', 'Active') };
  }
}

function InputsTable({ rows, view, dests, onChanged }: { rows: InputInfo[]; view: InputsView; dests: DestInfo[]; onChanged: () => void }) {
  const plugin = (id: string) => view.plugins.find((p) => p.id === id);
  const pluginName = (id: string) => plainName(plugin(id)?.name ?? id);
  // Les sorties libres (ni plugin ni source) qui prennent une image.
  const free = dests.filter((d) => !d.plugin && !d.source && !d.audioOnly);
  const send = async (d: DestInfo, feed: string) => {
    try {
      await api('PUT', '/api/destinations/feed', { id: d.id, source: feed });
    } catch (e) {
      toast(friendly(e), 'error');
    }
    await loadDests();
    onChanged();
  };
  const picks = (i: InputInfo): Pick[] =>
    [...free]
      .sort((a, b) => KINDS.out.indexOf(kindOfDest(a.kind)) - KINDS.out.indexOf(kindOfDest(b.kind)) || a.name.localeCompare(b.name))
      .map((d) => ({ key: d.id, label: d.name, group: KIND_LABEL[d.kind] ?? d.kind, run: () => void send(d, i.feed!) }));
  const toPlugin = (id: string) => `/reglages/applis/${encodeURIComponent(id)}/flux`;
  const link = (id: string, text: string) => (
    <a key={text} className="core-gf-chip" href={toPlugin(id)} onClick={(e) => (e.preventDefault(), navigate(toPlugin(id)))}>
      <PluginIcon icon={plugin(id)?.icon} size={12} />
      {text}
    </a>
  );
  if (!rows.length)
    return (
      <section className="st-card">
        <Empty text="—" />
      </section>
    );
  return (
    <section className="st-card">
      <div className="core-so-scroll">
        <table className="core-so-table core-gf-in">
          <thead>
            <tr>
              <th className="pic" />
              <th>{t('Input')}</th>
              <th className="st">{t('State')}</th>
              <th className="use">{t('Use')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((i) => {
              const st = stateOf(i);
              const u = i.usage;
              const outs = u.outputs.map((id) => dests.find((d) => d.id === id)).filter((d): d is DestInfo => !!d);
              const canSend = !!i.feed && i.enabled && free.length > 0;
              return (
                <tr key={i.key}>
                  <td className="pic">{i.preview ? <Preview src={i.preview} on={i.state === 'ok' || i.state === 'on'} empty="" /> : <span className="core-so-nopic" />}</td>
                  <td>
                    <div className="core-so-name">
                      <b>{i.label}</b>
                      {i.detail && <small>{i.detail}</small>}
                    </div>
                  </td>
                  <td className="st">
                    <span className={`core-so-state${i.enabled ? '' : ' off'}`}>
                      <span className={`st-dot${st.tone ? ` ${st.tone}` : ''}`} />
                      {st.text}
                    </span>
                  </td>
                  <td className="use">
                    <div className="core-gf-use">
                      {u.inputs.map((x) => link(x.plugin, `${pluginName(x.plugin)} · ${x.name}`))}
                      {u.readers.map((p) => link(p, pluginName(p)))}
                      {outs.map((d) => (
                        <a key={d.id} className="core-gf-chip" href={managePath('out', kindOfDest(d.kind))} onClick={(e) => (e.preventDefault(), navigate(managePath('out', kindOfDest(d.kind))))}>
                          <MonitorUp size={12} />
                          {d.name}
                          <small>{KIND_LABEL[d.kind]}</small>
                        </a>
                      ))}
                      {!u.inputs.length && !u.readers.length && !outs.length && <span className="core-gf-none">—</span>}
                      {canSend && <SourceMenu label={<Plus size={13} />} title={t('Send to an output')} free picks={picks(i)} placeholder={t('Output')} className="core-gf-add" />}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
