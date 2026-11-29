// La sonde en temps réel : le MP4 fragmenté du Core (/api/analyze/live.mp4) joué dans une balise
// vidéo par MediaSource, comme LiveCut. Le son part tout seul : les navigateurs le refusent tant
// qu'on n'a rien touché à la page, la vidéo démarre alors muette et le son revient au premier
// clic ou à la première touche. La lecture est toujours à vitesse normale (jamais accélérée : le
// son ne saute pas) ; elle se recale d'un saut seulement si le retard reste au-dessus de 1,5 s
// pendant plusieurs secondes (un vrai trou), pas pour un paquet arrivé en retard.
import { useEffect, useRef, useState, type RefObject } from 'react';

export type LiveState = 'connecting' | 'playing' | 'waiting';

const TARGET = 0.5;

export function useLive(video: RefObject<HTMLVideoElement | null>, url: string | null, sound: { muted: boolean; volume: number }): { state: LiveState; lag: number | null; blocked: boolean } {
  const [state, setState] = useState<LiveState>('connecting');
  const [lag, setLag] = useState<number | null>(null);
  const [blocked, setBlocked] = useState(false);
  const want = useRef(sound);
  want.current = sound;

  // Le volume et le muet, appliqués aussitôt.
  useEffect(() => {
    const v = video.current;
    if (!v) return;
    v.volume = Math.min(1, Math.max(0, sound.volume)) ** 2;
    if (!blocked) v.muted = sound.muted;
  }, [video, sound.muted, sound.volume, blocked]);

  // Le son refusé : il revient au premier geste.
  useEffect(() => {
    if (!blocked) return;
    const wake = () => {
      const v = video.current;
      if (!v) return;
      v.muted = want.current.muted;
      v.play().then(() => setBlocked(false), () => {});
    };
    addEventListener('pointerdown', wake, true);
    addEventListener('keydown', wake, true);
    return () => {
      removeEventListener('pointerdown', wake, true);
      removeEventListener('keydown', wake, true);
    };
  }, [blocked, video]);

  useEffect(() => {
    const v = video.current;
    if (!v || !url) return;
    let dead = false;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let ctl: AbortController | null = null;
    let objectUrl = '';
    const start = () => {
      v.muted = want.current.muted;
      v.play().then(
        () => setBlocked(false),
        () => {
          // Pas encore de geste sur la page : muette d'abord.
          v.muted = true;
          setBlocked(!want.current.muted);
          v.play().catch(() => {});
        },
      );
    };
    const again = () => {
      if (dead) return;
      setState('waiting');
      retry = setTimeout(() => void run(), 1500);
    };
    const run = async () => {
      setState('connecting');
      ctl = new AbortController();
      let res: Response;
      try {
        res = await fetch(url, { credentials: 'same-origin', cache: 'no-store', signal: ctl.signal });
      } catch {
        return again();
      }
      if (dead) return;
      const codecs = res.headers.get('x-codecs') ?? '';
      if (!res.ok || !res.body || !codecs) return again();
      const kind = codecs.includes('avc1') ? 'video' : 'audio';
      const mime = `${kind}/mp4; codecs="${codecs}"`;
      const MS: typeof MediaSource | undefined = (window as unknown as { ManagedMediaSource?: typeof MediaSource }).ManagedMediaSource ?? window.MediaSource;
      if (!MS || !MS.isTypeSupported(mime)) return again();
      const ms = new MS();
      if (objectUrl) URL.revokeObjectURL(objectUrl);
      objectUrl = URL.createObjectURL(ms);
      v.disableRemotePlayback = true;
      v.src = objectUrl;
      await new Promise((r) => ms.addEventListener('sourceopen', r, { once: true }));
      if (dead) return;
      const sb = ms.addSourceBuffer(mime);
      const queue: Uint8Array[] = [];
      // Le plus petit retard sur les 4 dernières secondes : c'est lui qui dit si la latence a
      // vraiment grossi (le retard instantané monte et descend avec les paquets).
      let lowest = Infinity;
      let since = performance.now();
      const pump = () => {
        if (sb.updating || !queue.length) return;
        try {
          sb.appendBuffer(queue.shift() as BufferSource);
        } catch {
          queue.length = 0;
        }
      };
      sb.addEventListener('updateend', () => {
        const b = sb.buffered;
        if (b.length) {
          const s0 = b.start(0);
          const end = b.end(b.length - 1);
          if (v.currentTime - s0 > 20) {
            sb.remove(s0, v.currentTime - 5);
            return;
          }
          const l = end - v.currentTime;
          lowest = Math.min(lowest, l);
          const now = performance.now();
          let jump = v.currentTime < s0 || l > 6;
          if (now - since > 4000) {
            jump ||= lowest > 1.5;
            lowest = Infinity;
            since = now;
          }
          if (jump) {
            v.currentTime = Math.max(s0, end - TARGET);
            lowest = Infinity;
            since = now;
          }
          v.playbackRate = 1;
          setLag(Math.round(l * 1000) / 1000);
          if (v.paused && l > 0.1) start();
          setState('playing');
        }
        pump();
      });
      const reader = res.body.getReader();
      for (;;) {
        let chunk: ReadableStreamReadResult<Uint8Array>;
        try {
          chunk = await reader.read();
        } catch {
          break;
        }
        if (chunk.done || dead) break;
        queue.push(chunk.value);
        pump();
      }
      again();
    };
    void run();
    return () => {
      dead = true;
      clearTimeout(retry);
      ctl?.abort();
      v.removeAttribute('src');
      v.load();
      if (objectUrl) URL.revokeObjectURL(objectUrl);
      setLag(null);
    };
  }, [video, url]);

  return { state, lag, blocked };
}
