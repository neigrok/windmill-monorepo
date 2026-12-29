// The land on the brand root's first screen: a field per open product, each one link to that product's page. A door draws
// its own field inside its link, so the whole field answers the pointer and a press, and the fields lie over one another in
// reading order. A curve is stretched to the land's width (brandLanding.css sets where it stands and how far it climbs) and
// runs past both sides and the foot, where the section cuts it. Colours are the land's roles in styles/tokens/looks.css.

import React from 'react';
import { Icon } from '../../design-system';
import { followed } from './SiteChrome.jsx';
import { t } from '../i18n/entry/index.js';

const Curves = ({ height, className = '', children }) => (
  <svg className={`front-field ${className}`.trimEnd()} viewBox={`0 0 1440 ${height}`} preserveAspectRatio="none" aria-hidden="true" focusable="false">{children}</svg>
);

const FIELDS = {
  roadmap: (
    <Curves height={385}>
      <path className="front-pane-far" d="M-60 385H0C480 385 900 320 1440 0L1500 -36V6000H-60Z" />
      <path className="front-pane-near front-thin" d="M-60 386H0C480 388 980 348 1440 85L1500 51V6000H-60Z" />
      <path className="front-thin" d="M-60 386H0C480 390 1040 378 1440 170L1500 139V6000H-60Z" />
    </Curves>
  ),
  journal: (
    <>
      <Curves height={285}>
        <path d="M-60 285H0C480 285 960 205 1440 0L1500 -26V6000H-60Z" />
      </Curves>
      <span className="front-disc"><img src="/brand-mark.svg" alt="" width={356} height={369} /></span>
    </>
  ),
  gym: (
    <>
      <Curves height={198}>
        <path d="M-60 198H0C400 198 800 0 1150 0C1270 0 1370 20 1440 44L1500 63V6000H-60Z" />
      </Curves>
      <Curves height={228} className="front-pane-foot">
        <path className="front-thin" d="M160 648L760 228C960 88 1220 -4 1440 0H1500V6000H160Z" />
      </Curves>
    </>
  ),
};

export function FrontLand({ products }) {
  return (
    <ul className="front-land" aria-label={t('shell.brandLanding.tools')}>
      {products.map(({ id, label, landing: { href, root } }) => (
        <li key={id} className={`front-door front-${id}`}>
          <a href={href} onClick={followed('front', 'tools', 'landing', id)}>
            {FIELDS[id]}
            <span className="front-door-words">
              <span className="front-door-verb">{root.verb}</span>{' '}
              <span className="front-door-room">
                <span className="front-door-name">{t('shell.brandLanding.toolName', { product: label })}</span>{' '}
                <span className="front-door-kind">{root.kind}<Icon name="arrow-right" size={16} strokeWidth={2.2} /></span>
              </span>
            </span>
          </a>
        </li>
      ))}
    </ul>
  );
}
