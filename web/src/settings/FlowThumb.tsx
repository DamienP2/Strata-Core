// La vignette d'un flux, dans les listes et le choix des sources NDI.
import { useEffect, useRef, useState, type ComponentType } from 'react';
import { Thumb } from '@strata/ui';
import { usePageVisible } from '../poll';

/** Une image toutes les 3 s, seulement visible (à l'écran, l'onglet affiché) ; pas d'image : un nouvel
 * essai après `retry` ms. `url` a déjà un paramètre. */
export function FlowThumb({ url, icon, on, retry = 10000 }: { url: string | null; icon: ComponentType<{ size?: number }>; on: boolean; retry?: number }) {
  const box = useRef<HTMLSpanElement>(null);
  const [seen, setSeen] = useState(false);
  const visible = usePageVisible();
  const [img, setImg] = useState<string | null>(null);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setSeen(e.isIntersecting));
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => {
    if (!url) setImg(null);
    if (!url || !seen || !visible) return;
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const im = new Image();
    const load = () => {
      const u = `${url}&n=${Date.now()}`;
      im.onload = () => {
        if (gone) return;
        setImg(u);
        timer = setTimeout(load, 3000);
      };
      // Pas (encore) d'image : le logo, et un nouvel essai plus tard.
      im.onerror = () => {
        if (gone) return;
        setImg(null);
        timer = setTimeout(load, retry);
      };
      im.src = u;
    };
    load();
    return () => {
      gone = true;
      clearTimeout(timer);
      im.onload = im.onerror = null;
      im.src = '';
    };
  }, [url, seen, visible, retry]);
  return (
    <span ref={box} className="core-fl-thumb">
      <Thumb big src={url ? img : null} icon={icon} on={on} />
    </span>
  );
}
