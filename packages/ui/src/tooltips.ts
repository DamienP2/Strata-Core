/*
 * Infobulles dessinées pour toute l'appli (C : une flèche vers l'élément) : tout élément qui a un
 * `title` ou un `data-tip` l'affiche au-dessus de lui (dessous s'il n'y a pas la place), au survol
 * ou au focus clavier. Le title passe dans `data-tip` le temps du survol (le navigateur n'affiche
 * alors plus rien) ; un élément sans nom visible le garde comme aria-label. Il est remis après :
 * React peut alors le changer ou le retirer. `data-keys` : un raccourci à droite du texte.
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
  /** Les title pris aux éléments survolés, à leur rendre (`named` : posé aussi en aria-label). */
  const taken = new Map<HTMLElement, { text: string; named: boolean }>();

  /** Rend son title à un élément ; React lui en a donné un autre entre-temps : le sien reste. */
  const giveBack = (el: HTMLElement) => {
    const was = taken.get(el);
    if (!was) return;
    taken.delete(el);
    if (el.dataset.tip === was.text) delete el.dataset.tip;
    if (was.named && el.getAttribute('aria-label') === was.text) el.removeAttribute('aria-label');
    if (!el.hasAttribute('title')) el.setAttribute('title', was.text);
  };
  /** Rend leur title aux éléments quittés : ceux qui ne contiennent pas `at` (la souris y est). */
  const leave = (at: Node | null) => {
    for (const el of [...taken.keys()]) if (!at || !el.contains(at)) giveBack(el);
  };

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
      giveBack(el);
      const named = !el.getAttribute('aria-label') && !el.textContent?.trim();
      el.dataset.tip = t;
      el.removeAttribute('title');
      if (named) el.setAttribute('aria-label', t);
      taken.set(el, { text: t, named });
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
      leave(e.target as Node);
      const el = owner(e.target);
      if (!el) return hide();
      arm(el, DELAY);
    },
    true,
  );
  document.addEventListener(
    'pointerout',
    (e) => {
      const to = e.relatedTarget as Node | null;
      if (target && !target.contains(to)) hide();
      leave(to);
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
  document.addEventListener(
    'focusout',
    () => {
      hide();
      // Encore survolé : rendu quand la souris le quitte (sinon l'infobulle du navigateur sortirait).
      for (const el of [...taken.keys()]) if (!el.matches(':hover')) giveBack(el);
    },
    true,
  );
  for (const ev of ['pointerdown', 'wheel', 'blur', 'scroll'] as const) window.addEventListener(ev, hide, { capture: true, passive: true });
  window.addEventListener('keydown', (e) => e.key === 'Escape' && hide(), { capture: true });
  document.addEventListener('pointerleave', hide);
}
