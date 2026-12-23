import React from 'react';
import { useAuth } from '../../shell/auth/AuthProvider.jsx';
import { resumeOf, resumeSummary, useYourRoadmaps } from './resume.js';
import { t } from './i18n/app/index.js';

const KIND_DOT = {
  terracotta: 'var(--kind-terracotta)',
  olive: 'var(--kind-olive)',
  gold: 'var(--kind-gold)',
  brick: 'var(--kind-brick)',
  sky: 'var(--kind-sky)',
  plum: 'var(--kind-plum)',
};

export function HomeCard() {
  const { status } = useAuth();
  const trees = useYourRoadmaps(status === 'signed-in').list;

  const newest = trees?.length ? trees[0] : null;
  const resume = newest ? resumeOf(newest) : null;
  const progress = newest && <span className="wm-rhc-count">{`${newest.done ?? 0}/${newest.total ?? 0}`}</span>;

  return (
    <>
      <style>{CSS}</style>
      <a className="wm-rhc" href={newest ? `#/app/${newest.id}` : '#/app/start'}>
        <span className="wm-rhc-head">
          <span className="wm-rhc-dot" style={{ background: KIND_DOT[newest?.dominantKind] ?? KIND_DOT.terracotta }} aria-hidden="true" />
          {t('roadmap.product.name')}
        </span>
        {newest ? (
          <span className="wm-rhc-body">
            {resumeSummary(resume, progress)}
          </span>
        ) : (
          <span className="wm-rhc-body">{t('roadmap.landing.firstTreeInBrowser')}</span>
        )}
        <span className="wm-rhc-link">{newest ? t('roadmap.home.resume', { name: resume.shortName }) : t('roadmap.home.start')}</span>
      </a>
    </>
  );
}

export default HomeCard;

const CSS = `
  .wm-rhc { display:flex; flex-direction:column; gap:8px; text-align:left; box-sizing:border-box;
            background:var(--surface-card); border:1px solid var(--border-subtle); border-radius:var(--radius-frame);
            padding:20px 22px; box-shadow:var(--shadow-sm); text-decoration:none; cursor:pointer;
            transition:box-shadow 150ms var(--ease-standard), transform 150ms var(--ease-standard); }
  .wm-rhc:hover { box-shadow:var(--shadow-md); }
  .wm-rhc:active { transform:scale(0.97); }
  .wm-rhc-head { display:flex; align-items:center; gap:9px; font-family:var(--font-text);
                 font-weight:700; font-size:17px; color:var(--text-primary); }
  .wm-rhc-dot { width:10px; height:10px; border-radius:50%; flex:none; }
  .wm-rhc-body { font-family:var(--font-text); font-size:14px; line-height:1.5; color:var(--text-secondary); }
  .wm-rhc-count { font-family:var(--font-text); font-variant-numeric: tabular-nums; color:var(--text-primary); }
  .wm-rhc-link { font-weight:700; font-size:13.5px; color:var(--text-link); }

  @media (prefers-reduced-motion: reduce) { .wm-rhc { transition:none; } .wm-rhc:active { transform:none; } }
`;
