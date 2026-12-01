import React from 'react';
import { t } from './i18n/app/index.js';

export function HomeCard() {
  return (
    <>
      <style>{CSS}</style>
      <a className="wm-ghc" href="#/gym">
        <span className="wm-ghc-head">
          <span className="wm-ghc-dot" aria-hidden="true" />
          {t('gym.product.name')}
        </span>
        <span className="wm-ghc-body">{t('gym.home.body')}</span>
        <span className="wm-ghc-link">{t('gym.home.link')}</span>
      </a>
    </>
  );
}

export default HomeCard;

// The card stands on the /app home, outside the room's skin, so it writes the gym ramp's roles out: its name the Subhead,
// its line the Body, its door the Label.
const CSS = `
  .wm-ghc { display:flex; flex-direction:column; gap:8px; text-align:left; box-sizing:border-box;
            background:var(--surface-card); border:1px solid var(--border-subtle); border-radius:var(--radius-frame);
            padding:20px 22px; box-shadow:var(--shadow-sm); text-decoration:none; cursor:pointer;
            transition:box-shadow 150ms var(--ease-standard), transform 150ms var(--ease-standard); }
  .wm-ghc:hover { box-shadow:var(--shadow-md); }
  .wm-ghc:active { transform:scale(0.97); }
  .wm-ghc-head { display:flex; align-items:center; gap:9px; font:500 16px/24px var(--font-text); color:var(--text-primary); }
  .wm-ghc-dot { width:10px; height:10px; border-radius:50%; flex:none; background:var(--kind-sky, #5F8494); }
  .wm-ghc-body { font:400 14px/20px var(--font-text); color:var(--text-secondary); }
  .wm-ghc-link { font:500 14px/20px var(--font-text); color:var(--text-link); }

  @media (prefers-reduced-motion: reduce) { .wm-ghc { transition:none; } .wm-ghc:active { transform:none; } }
`;
