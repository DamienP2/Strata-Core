// Flux › Gestion des flux : en haut, les entrées ou les sorties du serveur ; en bas, un onglet par
// type de flux (2110, SDI, NDI, IP, les mires pour les entrées, les entrées des plugins pour les
// sorties). Le routage source → destination ne se fait qu'ici (Routing.tsx), en attente :
// - Sorties (Outputs.tsx) : chaque sortie et chaque entrée d'un plugin, son menu de source ;
// - Entrées : leur état (signal, format) et qui s'en sert (`/api/sources/inputs`) : les entrées des
//   plugins et les sorties qui la reçoivent (un clic : leur ligne dans Sorties), les plugins qui la
//   lisent ; « + » l'envoie vers une destination, libre ou prise (sa source en note).
// Les adresses : manage.ts.
import { useEffect } from 'react';
import type { ReactNode } from 'react';
import { ArrowLeftRight, MonitorUp, Plus } from 'lucide-react';
import { t, tc, Table } from '@strata/ui';
import { plainName } from '../icons';
import { remember } from '../remember';
import { usePendingAt } from '../changes/store';
import { useResource } from '../resource';
import { navigate } from '../router';
import { PageHero } from './PageHero';
import { KIND_LABEL, PluginIcon, useDests, useDestsPoll, type DestInfo } from './hardware/Dest';
import { Preview } from './hardware/Inputs';
import { AddOutput, OutputsList, useAllDests } from './Outputs';
import { NoFlow } from './FlowHead';
import { KINDS, destKindOf, destPath, kindOfDest, managePath, type FlowType, type ManageKind, type Side } from './manage';
import { SourceMenu, goToDest, goesTo, route, srcOf, useCatalog, usePluginInputs, usePluginInputsPoll, useRoutes, usersOf, valueFor, type Pick, type Routes, type Src } from './Routing';
import { inputId, isInput, parseInput } from './routes';

/** Une entrée du serveur, comme `/api/sources/inputs` la donne. */
interface InputInfo {
  key: string;
  kind: FlowType;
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
  usage: { inputs: PluginInput[]; readers: string[]; outputs: string[] };
}

/** Une entrée d'un plugin qui a pris l'entrée : `busy`, il s'en sert ; `locked`, elle ne change pas. */
interface PluginInput {
  plugin: string;
  id: string;
  name: string;
  busy: boolean;
  locked: boolean;
}

interface InputsView {
  inputs: InputInfo[];
  plugins: { id: string; name: string; icon: string }[];
}

const LABEL: Record<ManageKind, () => string> = { all: () => t('All'), '2110': () => '2110', sdi: () => 'SDI', ndi: () => 'NDI', ip: () => 'IP', mire: () => t('Test patterns'), plugin: () => t('Plugins') };

/** `allowed` : les types dont la fonction est en marche. */
export function ManagePage({ side, kind, allowed }: { side: Side; kind: ManageKind; allowed: ManageKind[] }) {
  useDestsPoll();
  usePluginInputsPoll();
  const dests = useDests();
  const res = useResource<InputsView>('/api/sources/inputs', ['sources', 'outputs', 'apps', 'hardware', 'streams', 'patterns'], { ms: 2000 });
  useEffect(() => {
    remember('gestion', side);
    remember(`gestion.${side}`, kind);
  }, [side, kind]);
  const kinds = (s: Side) => KINDS[s].filter((k) => allowed.includes(k));
  const inputs = (res.data?.inputs ?? []).filter((x) => allowed.includes(x.kind));
  const all = useAllDests().list;
  const outputs = all.filter((d) => allowed.includes(kindOfDest(d.kind)));
  const pins = usePluginInputs();
  const r = useRoutes();
  const cat = useCatalog(res.data?.inputs);
  const at = usePendingAt();
  const count = (s: Side, k: ManageKind) =>
    s === 'in'
      ? inputs.filter((x) => k === 'all' || x.kind === k).length
      : (k === 'plugin' ? 0 : outputs.filter((d) => k === 'all' || kindOfDest(d.kind) === k).length) + (k === 'all' || k === 'plugin' ? pins.length : 0);
  return (
    <>
      <PageHero
        icon={<ArrowLeftRight size={26} />}
        title={t('Flow management')}
        tabs={[
          { id: 'in', label: t('Inputs'), count: res.data ? inputs.length : undefined, pending: at(managePath('in', 'all').replace(/\/[^/]*$/, '')) },
          { id: 'out', label: t('Outputs'), count: count('out', 'all'), pending: at(managePath('out', 'all').replace(/\/[^/]*$/, '')) },
        ]}
        value={side}
        onTab={(v) => navigate(managePath(v as Side, kinds(v as Side).includes(kind) ? kind : kinds(v as Side)[0]))}
        actions={side === 'out' && kind !== 'plugin' ? <AddOutput kind={kind === 'all' ? 'all' : (destKindOf(kind) as DestInfo['kind'])} /> : undefined}
      />
      {side === 'out' ? (
        <OutputsList kind={kind === 'all' || kind === 'plugin' ? kind : (destKindOf(kind) as DestInfo['kind'])} r={r} cat={cat} />
      ) : (
        res.data && <InputsTable all={kind === 'all'} rows={inputs.filter((x) => kind === 'all' || x.kind === kind)} view={res.data} dests={dests} r={r} cat={cat} />
      )}
      <nav className="st-ltabs bottom bar" aria-label={t('Type')}>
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

function InputsTable({ all, rows, view, dests, r, cat }: { all: boolean; rows: InputInfo[]; view: InputsView; dests: DestInfo[]; r: Routes; cat: Src[] }) {
  const inputs = usePluginInputs();
  const plugin = (id: string) => view.plugins.find((p) => p.id === id);
  const pluginName = (id: string) => plainName(plugin(id)?.name ?? id);
  const toPlugin = (id: string) => `/reglages/applis/${encodeURIComponent(id)}/flux`;
  const label = (v: string, id: string) => srcOf(cat, id, v)?.label ?? r.labels[v] ?? v;
  /** « + » : les sorties et les entrées des plugins où elle peut aller, libres ou prises (leur source en note). */
  const picks = (s: Src): Pick[] => {
    const outs = [...dests].filter((d) => goesTo(s, d.id, d)).sort((a, b) => KINDS.out.indexOf(kindOfDest(a.kind)) - KINDS.out.indexOf(kindOfDest(b.kind)) || a.name.localeCompare(b.name));
    const list: { id: string; name: string; group: string }[] = [
      ...outs.map((d) => ({ id: d.id, name: d.name, group: KIND_LABEL[d.kind] ?? d.kind })),
      ...inputs.map((i) => ({ i, id: inputId(i.plugin, i.id) })).filter((x) => goesTo(s, x.id, undefined, x.i)).map((x) => ({ id: x.id, name: r.names[x.id] ?? x.id, group: t('Plugins') })),
    ];
    return list
      .filter((x) => r.of(x.id) !== valueFor(s, x.id))
      .map((x) => {
        const v = valueFor(s, x.id)!;
        const now = r.of(x.id);
        return { key: x.id, label: x.name, group: x.group, note: now ? label(now, x.id) : undefined, run: () => void route(r, x.id, v, (y) => label(y, x.id)) };
      });
  };
  /** Une pastille : un lien (vers la ligne de la destination, ou les réglages d'un plugin qui la lit). */
  const chip = (key: string, href: string, go: () => void, body: ReactNode) => (
    <span key={key} className="core-gf-chip">
      <a href={href} onClick={(e) => (e.preventDefault(), go())}>
        {body}
      </a>
    </span>
  );
  const plug = (id: string, text: string) => (
    <>
      <PluginIcon icon={plugin(id)?.icon} size={12} />
      {text}
    </>
  );
  if (!rows.length) return <NoFlow icon={ArrowLeftRight} />;
  return (
    <section className="st-card">
      <div className="core-so-scroll">
        <Table className="core-so-table core-gf-in" media>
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
              const src = cat.find((x) => x.id === `k:${i.key}`);
              const users = src ? usersOf(r, src) : [];
              const ins = users.filter(isInput);
              const outs = users.filter((id) => !isInput(id)).map((id) => dests.find((d) => d.id === id)).filter((d): d is DestInfo => !!d);
              const readers = i.usage.readers.filter((p) => !ins.some((id) => parseInput(id)?.plugin === p));
              const send = src ? picks(src) : [];
              return (
                <tr key={i.key}>
                  <td className="pic">{i.preview ? <Preview src={i.preview} on={i.state === 'ok' || i.state === 'on'} empty="" /> : <span className="core-so-nopic" />}</td>
                  <td>
                    <div className="core-so-name">
                      <b>
                        {i.label}
                        {all && <span className="core-so-tag">{LABEL[i.kind]()}</span>}
                      </b>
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
                      {ins.map((id) => chip(`i:${id}`, destPath(id), () => goToDest(id), plug(parseInput(id)!.plugin, r.names[id] ?? id)))}
                      {readers.map((p) => chip(`r:${p}`, toPlugin(p), () => navigate(toPlugin(p)), plug(p, pluginName(p))))}
                      {outs.map((d) =>
                        chip(
                          `o:${d.id}`,
                          destPath(d.id),
                          () => goToDest(d.id),
                          <>
                            <MonitorUp size={12} />
                            {d.name}
                            <small>{KIND_LABEL[d.kind]}</small>
                          </>,
                        ),
                      )}
                      {!ins.length && !readers.length && !outs.length && <span className="core-gf-none">—</span>}
                      {send.length > 0 && <SourceMenu label={<Plus size={13} />} title={t('Send to an output')} free picks={send} placeholder={t('Output')} className="core-gf-add" />}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      </div>
    </section>
  );
}
