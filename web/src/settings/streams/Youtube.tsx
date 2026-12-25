// Les flux IP : les réglages YouTube (ce dont yt-dlp se sert pour lire un direct).
import { useState } from 'react';
import { MonitorPlay } from 'lucide-react';
import { Dropdown, Field, FieldGrid, Modal, t } from '@strata/ui';
import { hidden, windowMarks } from '../../changes/Marks';
import type { YoutubeCfg } from './model';
import { MASK } from './proto';

/** Les clients dont yt-dlp peut se faire passer, avec ce qu'ils permettent. */
const YT_CLIENTS: { value: string; label: string; sub: string }[] = [
  { value: '', label: 'Automatic', sub: 'yt-dlp’s choice (advised to begin with)' },
  { value: 'tv', label: 'TV', sub: 'A television’s app: often let through without a PO Token' },
  { value: 'web_safari', label: 'Web (Safari)', sub: 'Safari on a computer: lives in HLS' },
  { value: 'mweb', label: 'Mobile web', sub: 'The mobile site: works with a PO Token' },
  { value: 'web', label: 'Web', sub: 'The computer site: needs a PO Token today' },
  { value: 'ios', label: 'iOS', sub: 'The iPhone app' },
  { value: 'android_vr', label: 'Android VR', sub: 'The headsets’ app: no account' },
];

/** Ce que yt-dlp utilise pour que YouTube laisse ce serveur lire ses directs. */
export function YoutubeEditor({ value, base, ytdlp, onClose, onSave }: { value: YoutubeCfg; base?: YoutubeCfg; ytdlp: string | null; onClose: () => void; onSave: (v: YoutubeCfg) => void }) {
  const [y, setY] = useState<YoutubeCfg>(value);
  const set = (p: Partial<YoutubeCfg>) => setY((cur) => ({ ...cur, ...p }));
  const ch = windowMarks<YoutubeCfg>(y, base, (k, v) => set({ [k]: v } as Partial<YoutubeCfg>));
  const importCookies = (file: File | undefined) => {
    if (file) void file.text().then((text) => set({ cookies: text }));
  };
  return (
    <Modal
      wide
      title={t('YouTube lives')}
      icon={<MonitorPlay size={16} />}
      onClose={onClose}
      onSubmit={() => onSave(y)}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary">
            {t('Save')}
          </button>
        </>
      }
    >
      {!ytdlp && <p className="core-warn">{t('yt-dlp is not on this server: run the installer again (it puts it in the data folder and keeps it up to date).')}</p>}
      <Field
        label={t('Cookies of a signed-in account')}
        group
        changed={ch('cookies', hidden)}
        hint={t('The most effective: YouTube lets a signed-in account through. In a private window, sign in to YouTube (an account made for this), export its cookies.txt (extension “Get cookies.txt LOCALLY”), close the window and import the file here.')}
      >
        {y.cookies === MASK ? (
          <span className="st-badge ok">{t('Cookies saved')}</span>
        ) : (
          <textarea rows={4} className="st-mono" value={y.cookies} spellCheck={false} placeholder="# Netscape HTTP Cookie File" onChange={(e) => set({ cookies: e.target.value })} />
        )}
        <div className="st-row">
          <label className="st-btn small">
            {t('Import cookies.txt')}
            <input type="file" accept=".txt,text/plain" hidden onChange={(e) => importCookies(e.target.files?.[0])} />
          </label>
          {!!y.cookies && (
            <button type="button" className="st-btn small ghost" onClick={() => set({ cookies: '' })}>
              {t('Remove')}
            </button>
          )}
        </div>
      </Field>
      <Field label={t('YouTube client')} group changed={ch('client', (c) => t(YT_CLIENTS.find((x) => x.value === c)?.label ?? String(c)))} hint={t('The application yt-dlp passes for. YouTube treats them differently: when it refuses one, another may be let through.')}>
        <Dropdown value={y.client} options={YT_CLIENTS.map((c) => ({ value: c.value, label: t(c.label), sub: t(c.sub) }))} onChange={(v) => set({ client: v })} />
      </Field>
      <FieldGrid two>
        <Field label={t('PO Token')} changed={ch('poToken', hidden)} hint={t('Given as is, or as “web.gvs+TOKEN”. Made in a browser where YouTube plays; lasts a few hours to a few days.')}>
          <input type="password" className="st-mono" value={y.poToken} autoComplete="off" placeholder={t('Optional')} spellCheck={false} onFocus={(e) => y.poToken === MASK && e.target.select()} onChange={(e) => set({ poToken: e.target.value })} />
        </Field>
        <Field label={t('Visitor data')} changed={ch('visitorData')} hint={t('Only without cookies.')}>
          <input className="st-mono" value={y.visitorData} placeholder={t('Optional')} spellCheck={false} onChange={(e) => set({ visitorData: e.target.value })} />
        </Field>
      </FieldGrid>
      <Field label={t('Proxy')} changed={ch('proxy', hidden)} hint={t('YouTube refuses some addresses (data centres especially): through a proxy, it sees another one. For YouTube only.')}>
        <input className="st-mono" value={y.proxy} placeholder="socks5://user:password@host:1080" spellCheck={false} onFocus={(e) => y.proxy === MASK && e.target.select()} onChange={(e) => set({ proxy: e.target.value })} />
      </Field>
      <p className="st-muted">{t('The settings apply from the next reading of each live.')}</p>
    </Modal>
  );
}
