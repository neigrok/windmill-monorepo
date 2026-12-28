// Edge pill pointing at off-screen new arrivals; clicking it asks the scene to glide there.

import { t } from '../i18n/index.js';

const EDGE_INSET = 20; // screen px
const LINGER_MS = 4200; // quiet ms before an unclicked chevron fades

export class ArrivalChevron {
  constructor(canvas, { onReveal, theme }) {
    this.pill = document.createElement('div');
    this.pill.style.cssText = [
      'position:absolute', 'left:0', 'top:0', 'z-index:12',
      'display:flex', 'align-items:center', 'gap:5px',
      'padding:5px 10px', 'border-radius:var(--radius-pill)',
      'border:1px solid var(--kind-gold)',
      'box-shadow:0 0 14px var(--kind-gold-glow)',
      'font-size:11px', 'font-weight:600', 'line-height:1', 'white-space:nowrap',
      'cursor:pointer', 'user-select:none',
      'opacity:0', 'pointer-events:none',
      'transition:opacity 220ms ease', 'will-change:transform,opacity',
    ].join(';');
    this.count = document.createElement('span');
    this.arrow = document.createElement('span');
    this.arrow.textContent = '➤';
    this.arrow.style.cssText = 'display:inline-block;font-size:10px;will-change:transform';
    this.pill.append(this.count, this.arrow);
    this.setTheme(theme);
    this.pill.addEventListener('click', () => {
      const target = this.target;
      this.clear();
      if (target) onReveal(target.x, target.y);
    });
    canvas.parentElement.appendChild(this.pill);
    this.target = null; // { x, y, count } — world-space centroid
    this.fadeTimer = null;
  }

  announce(nodes) {
    let x = 0;
    let y = 0;
    for (const node of nodes) { x += node.x; y += node.y; }
    const count = (this.target?.count ?? 0) + nodes.length;
    this.target = { x: x / nodes.length, y: y / nodes.length, count };
    this.count.textContent = t('roadmap.scene.arrivedSteps', { count });
    this.pill.style.opacity = '1';
    this.pill.style.pointerEvents = 'auto';
    clearTimeout(this.fadeTimer);
    this.fadeTimer = setTimeout(() => this.clear(), LINGER_MS);
  }

  setTheme(theme) {
    this.pill.style.background = theme.CHIP.bg;
    this.pill.style.color = theme.CHIP.ink;
    this.arrow.style.color = theme.CHIP.arrow;
  }

  clear() {
    this.target = null;
    this.pill.style.opacity = '0';
    this.pill.style.pointerEvents = 'none';
    clearTimeout(this.fadeTimer);
  }

  update(camera) {
    if (!this.target) return;
    const sx = (this.target.x - camera.x) * camera.zoom + camera.viewportWidth / 2;
    const sy = (this.target.y - camera.y) * camera.zoom + camera.viewportHeight / 2;
    const w = camera.viewportWidth;
    const h = camera.viewportHeight;
    if (sx >= 0 && sx <= w && sy >= 0 && sy <= h) { this.clear(); return; }
    const dx = sx - w / 2;
    const dy = sy - h / 2;
    const tx = dx !== 0 ? (dx > 0 ? w - EDGE_INSET - w / 2 : EDGE_INSET - w / 2) / dx : Infinity;
    const ty = dy !== 0 ? (dy > 0 ? h - EDGE_INSET - h / 2 : EDGE_INSET - h / 2) / dy : Infinity;
    const reach = Math.min(tx, ty);
    this.pill.style.transform = `translate(${w / 2 + dx * reach}px, ${h / 2 + dy * reach}px) translate(-50%, -50%)`;
    this.arrow.style.transform = `rotate(${Math.atan2(dy, dx)}rad)`;
  }

  dispose() {
    clearTimeout(this.fadeTimer);
    this.pill.remove();
  }
}
