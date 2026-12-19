/*
 * Infobulles dessinées pour toute l'appli (C : une flèche vers l'élément) : tout élément qui a un
 * `title` ou un `data-tip` l'affiche au-dessus de lui (dessous s'il n'y a pas la place), au survol
 * ou au focus clavier. Le title passe dans `data-tip` au premier survol (le navigateur n'affiche
 * alors plus rien) ; un élément sans nom visible le garde comme aria-label. `data-keys` : un
 * raccourci à droite du texte.
 */

const DELAY = 380;

export function installTooltips() {
  if (typeof document === 'undefined' || document.getElementById('st-tip')) return;
  const tip = document.createElement('div');
  tip.id = 'st-tip';
  tip.className = 'st-tip';
  tip.setAttribute('role', 'tooltip');
  document.body.appendChild(tip);

  let target: HTMLElement | null = null;
  let timer = 0;
  let shown = false;

  const place = () => {
    if (!target) return;
    const pad = 8;
    const r = target.getBoundingClientRect();
    const w = tip.offsetWidth;
    const h = tip.offsetHeight;
    const cx = r.left + r.width / 2;
    let left = Math.round(cx - w / 2);
    left = Math.max(pad, Math.min(left, window.innerWidth - pad - w));
    let top = r.top - h - 8;
    const above = top >= pad;
    if (!above) top = r.bottom + 8;
    tip.classList.toggle('above', above);
    tip.classList.toggle('below', !above);
    tip.style.setProperty('--ax', `${Math.round(Math.max(10, Math.min(w - 10, cx - left)))}px`);
    tip.style.transform = `translate(${left}px, ${Math.round(top)}px)`;
  };
  const hide = () => {
    window.clearTimeout(timer);
    target = null;
    if (shown) {
      shown = false;
      tip.classList.remove('on');
    }
  };
  const show = () => {
    if (!target || !target.isConnected) return hide();
    const text = target.dataset.tip;
    if (!text) return;
    tip.textContent = text;
    const keys = target.dataset.keys;
    if (keys) {
      const k = document.createElement('span');
      k.className = 'st-keycap';
      k.textContent = keys;
      tip.appendChild(k);
    }
    shown = true;
    tip.classList.add('on');
    place();
  };

  /** L'infobulle de l'élément, à la place de son title. */
  const tipOf = (el: HTMLElement): string | undefined => {
    const t = el.getAttribute('title');
    if (t) {
      el.dataset.tip = t;
      el.removeAttribute('title');
      if (!el.getAttribute('aria-label') && !el.textContent?.trim()) el.setAttribute('aria-label', t);
    }
    return el.dataset.tip;
  };
  const owner = (start: EventTarget | null): HTMLElement | null => {
    let el = start as HTMLElement | null;
    // L'élément le plus proche qui a une infobulle (les title des SVG restent ceux du navigateur).
    while (el && el !== document.body && !(el instanceof HTMLElement && (el.hasAttribute('title') || el.dataset.tip))) el = el.parentElement;
    return el && el !== document.body ? el : null;
  };
  const arm = (el: HTMLElement, delay: number) => {
    if (el === target) return;
    hide();
    if (!tipOf(el)) return;
    target = el;
    timer = window.setTimeout(show, delay);
  };

  document.addEventListener(
    'pointerover',
    (e) => {
      if (e.pointerType === 'touch') return;
      const el = owner(e.target);
      if (!el) return hide();
      arm(el, DELAY);
    },
    true,
  );
  document.addEventListener(
    'pointerout',
    (e) => {
      if (target && !target.contains(e.relatedTarget as Node)) hide();
    },
    true,
  );
  // Au clavier : l'infobulle de l'élément qui prend le focus.
  document.addEventListener(
    'focusin',
    (e) => {
      const el = e.target as HTMLElement;
      if (!(el instanceof HTMLElement) || !el.matches(':focus-visible')) return;
      const o = owner(el);
      if (o) arm(o, 0);
    },
    true,
  );
  document.addEventListener('focusout', hide, true);
  for (const ev of ['pointerdown', 'wheel', 'blur', 'scroll'] as const) window.addEventListener(ev, hide, { capture: true, passive: true });
  window.addEventListener('keydown', (e) => e.key === 'Escape' && hide(), { capture: true });
  document.addEventListener('pointerleave', hide);
}
