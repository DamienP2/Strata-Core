// L'onglet IA d'un studio : ce qu'elle y fait, avec quel modèle, les connecteurs MCP dont elle se sert, et la porte par où
// un assistant de l'extérieur lit le studio.
import { useState, type ReactNode } from 'react';
import { Captions, Clapperboard, Copy, ExternalLink, ListTree, MessageCircleQuestionMark, Plug, RadioTower, RefreshCw } from 'lucide-react';
import { Button, confirmDialog, Dropdown, Switch, t, tn, toast } from '@strata/ui';
import { api } from '../../api';
import { copyText } from '../../copy';
import { friendly } from '../../errors';
import { useResource } from '../../resource';
import { navigate } from '../../router';
import { noteNames } from './data';
import type { Ai } from './model';
import { Answer, Test, Top, type Icon, type Tab } from './parts';

interface Health {
  state: string;
  tools?: number;
  error?: string;
}
interface Services {
  providers: { id: string; name: string; on: boolean; health?: Health }[];
  connectors: { id: string; name: string; url: string; health?: Health }[];
  access: Record<string, string[]>;
}

function Row({ icon: I, title, sub, children }: { icon: Icon; title: string; sub: ReactNode; children: ReactNode }) {
  return (
    <div className="sx-ai">
      <span className="sx-ic">
        <I size={17} />
      </span>
      <span>
        <b>{title}</b>
        <small>{sub}</small>
      </span>
      {children}
    </div>
  );
}

/** Une clé que personne ne devine. */
const newKey = () => Array.from(crypto.getRandomValues(new Uint8Array(24)), (b) => b.toString(16).padStart(2, '0')).join('');

export function AiTab(tab: Tab) {
  const { s, edit, app, live, saved } = tab;
  const a = s.ai;
  const sv = useResource<Services>('/api/ai/services', 'ai', { quiet: true });
  const providers = (sv.data?.providers ?? []).filter((p) => p.on);
  const models = useResource<{ models: string[] }>(a.provider ? `/api/studios/models/${encodeURIComponent(a.provider)}` : null, 'ai', { quiet: true });
  const [fresh, setFresh] = useState('');
  const set = (fn: (a: Ai) => void) => edit((x) => fn(x.ai));
  noteNames([...(sv.data?.providers ?? []), ...(sv.data?.connectors ?? [])].map((x) => [x.id, x.name] as const));
  const allowed = sv.data?.access[app] ?? [];
  // Choisi ici : le Core permet ce service au plugin.
  const grant = async (service: string) => {
    if (!service || allowed.includes(service)) return true;
    return api('PUT', '/api/ai/access', { app, service, on: true }).then(
      () => (sv.reload(), true),
      (e) => (toast(friendly(e), 'error'), false),
    );
  };
  const off = !a.on;
  const llm = !!a.provider && !!a.model;
  const page = live?.studios[s.id]?.desk?.url;
  const door = page ? page.replace(/\/regie\/?$/, '/mcp') : '';
  const open = async (on: boolean) => {
    if (!on) return set((x) => void (x.open = false));
    const key = a.key || newKey();
    if (!a.key) setFresh(key);
    set((x) => ((x.open = true), (x.key = key)));
  };
  const renew = async () => {
    if (!(await confirmDialog({ title: t('A new key?'), message: t('The assistants that use the current one no longer get in.'), confirm: t('New key'), danger: true }))) return;
    const key = newKey();
    setFresh(key);
    set((x) => void (x.key = key));
  };
  const pickModel = (
    <>
      <Dropdown value={a.provider} placeholder={t('Service')} disabled={off} options={[{ value: '', label: t('None') }, ...providers.map((p) => ({ value: p.id, label: p.name }))]} onChange={(v) => void grant(v).then((ok) => ok && set((x) => ((x.provider = v), (x.model = ''))))} />
      <Dropdown value={a.model} placeholder={t('Model')} disabled={off || !a.provider} options={[...new Set([...(a.model ? [a.model] : []), ...(models.data?.models ?? [])])].map((m) => ({ value: m, label: m }))} onChange={(v) => set((x) => void (x.model = v))} />
    </>
  );
  return (
    <>
      <section className="sx-main">
        <Switch checked={a.on} title={t('The AI in this studio')} onChange={(on) => set((x) => void (x.on = on))} />
        <span>
          <b>{t('The AI in this studio')}</b>
          <small>{t('Without it, the studio works normally, by hand')}</small>
        </span>
      </section>
      <section>
        <Top title={t('What it does')}>
          <Button size="sm" icon={<ExternalLink size={13} />} onClick={() => navigate('/reglages/ia')}>
            {t('Models of the Core')}
          </Button>
        </Top>
        <Row icon={Clapperboard} title={t('Direct')} sub={t('Choose who is seen and when to cut, with the rules of Strata')}>
          <Switch checked={a.direct} disabled={off} title={t('Direct')} onChange={(on) => set((x) => void (x.direct = on))} />
        </Row>
        <Row icon={Captions} title={t('Write the question to take again')} sub={t('On the return screen, with the speech model of the Core')}>
          <Switch checked={a.speech} disabled={off} title={t('Write the question to take again')} onChange={(on) => set((x) => void (x.speech = on))} />
        </Row>
        <Row icon={ListTree} title={t('Titles and chapters')} sub={llm ? t('At the end of a shoot, to read before publishing') : t('Choose a language model below')}>
          <Switch checked={a.chapters} disabled={off || (!llm && !a.chapters)} title={t('Titles and chapters')} onChange={(on) => set((x) => void (x.chapters = on))} />
        </Row>
        <Row icon={MessageCircleQuestionMark} title={t('Prepare the questions')} sub={llm ? t('In the control room, before the shoot') : t('Choose a language model below')}>
          <Switch checked={a.questions} disabled={off || (!llm && !a.questions)} title={t('Prepare the questions')} onChange={(on) => set((x) => void (x.questions = on))} />
        </Row>
      </section>
      <section>
        <Top title={t('Language model')} />
        {!providers.length && !!sv.data ? (
          <p className="st-muted">{t('No service yet: add one in System › AI.')}</p>
        ) : (
          <div className="sx-model">
            {pickModel}
            <Test tab={tab} what="ai" body={a} off={off || !llm} />
          </div>
        )}
        {models.error && a.provider && <Answer said={{ ok: false, text: t('This service does not give its models') }} />}
      </section>
      <section>
        <Top title={t('MCP connections')}>
          <Button size="sm" icon={<ExternalLink size={13} />} onClick={() => navigate('/reglages/ia')}>
            {t('Connectors of the Core')}
          </Button>
        </Top>
        {sv.data && !sv.data.connectors.length && <p className="st-muted">{t('No connector yet: add one in System › AI.')}</p>}
        {(sv.data?.connectors ?? []).map((c) => {
          const on = a.mcp.includes(c.id);
          const ok = c.health?.state === 'ok';
          return (
            <Row key={c.id} icon={Plug} title={c.name} sub={[c.url, c.health?.tools !== undefined && tn(c.health.tools, '{n} tool', '{n} tools')].filter(Boolean).join(', ')}>
              {c.health && c.health.state !== 'checking' && <span className={`core-fl-pill ${ok ? 'ok' : 'err'}`}>{ok ? t('Ok') : c.health.state === 'refused' ? t('Refused') : t('Does not answer')}</span>}
              {on && allowed.includes(c.id) && <Test tab={tab} what="mcp" id={c.id} />}
              <Switch checked={on} disabled={off} title={c.name} onChange={(v) => void (v ? grant(c.id) : Promise.resolve(true)).then((done) => done && set((x) => void (x.mcp = v ? [...x.mcp, c.id] : x.mcp.filter((y) => y !== c.id))))} />
            </Row>
          );
        })}
        <Row icon={RadioTower} title={t('Open this studio to an assistant')} sub={a.open ? <code>{door || t('After saving')}</code> : t('It reads the state of the studio, the show and the recordings; it commands nothing')}>
          {a.open && door && (
            <Button size="sm" icon={<Copy size={13} />} onClick={() => void copyText(door).then(() => toast(t('Copied')))}>
              {t('Address')}
            </Button>
          )}
          {a.open && fresh && (
            <Button size="sm" icon={<Copy size={13} />} onClick={() => void copyText(fresh).then(() => toast(t('Copied')))}>
              {t('Key')}
            </Button>
          )}
          {a.open && (
            <Button size="sm" icon={<RefreshCw size={13} />} onClick={() => void renew()}>
              {t('New key')}
            </Button>
          )}
          <Switch checked={a.open} disabled={off} title={t('Open this studio to an assistant')} onChange={(on) => void open(on)} />
        </Row>
        {a.open && fresh && <p className="sd-note">{saved ? t('Copy the key now: once saved, it is no longer shown.') : t('Save the studio, then give the address and the key to the assistant.')}</p>}
      </section>
    </>
  );
}
