import React, { useId, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { BookOpen, ChevronRight, Plus } from 'lucide-react';
import { track } from '../../../telemetry/beacon.js';
import { Tooltip } from '../../../design-system';
import { GUIDE, guideLabel } from '../copy.js';
import { t } from '../i18n/index.js';
import { guideExcerpt, hasGuide } from './GuideDraft.js';
import { useArrivalFade } from './useGuide.js';
import './guide.css';

// The guide's door on the tree. `door` names it: `menu`, the owner's row at the foot of the title menu from 744px;
// `icon`, the icon after the title from 744px where no title menu holds the guide: a visitor's, shown once the author
// wrote one, which on phones is the reader's row below the head, and an owner's in a sub-roadmap, Add guide with a plus
// until there is a guide to read; `sheet`, the owner's row in the Roadmap sheet on phones.
export function GuideEntry({ guide, band, view, door }) {
  const [tooltip, setTooltip] = useState(false);
  const phone = band === 'phone';
  const written = hasGuide(guide.text);
  const above = guide.above.length;
  const unknown = guide.aboveUnread;
  const reads = written || above > 0 || unknown;
  const title = reads ? (guide.owner ? GUIDE.title : GUIDE.authorsNote) : GUIDE.add;
  const firstLine = guideExcerpt(guide.text);
  const name = written ? guideLabel({ owner: guide.owner, excerpt: firstLine }) : title;
  const label = unknown ? t('roadmap.guide.parentUnknownLabel')
    : above > 0 ? t('roadmap.guide.parentsLabel', { label: written ? name : GUIDE.title, count: above }) : name;
  const excerpt = useRef(null);
  const aboveId = useId();
  useArrivalFade(excerpt, guide.arrival);
  const seen = useRef(guide.arrival);
  useLayoutEffect(() => {
    if (seen.current === guide.arrival) return;
    seen.current = guide.arrival;
    if (phone || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const entry = guide.entry.current;
    entry?.classList.remove('st-switcher-flash');
    if (entry) void entry.offsetWidth;
    entry?.classList.add('st-switcher-flash');
  }, [guide.arrival, phone]);
  const open = (event) => {
    const keyboard = event.detail === 0;
    track('roadmap_guide', { step: 'open', door, view, role: guide.owner ? 'owner' : 'reader', above: guide.aboveUnread ? 'unread' : above > 0 ? 'some' : 'none' });
    if (reads) {
      guide.open(null, keyboard);
      return;
    }
    track('roadmap_guide', { step: 'edit', via: 'add' });
    flushSync(() => guide.open({ offset: 0 }, keyboard));
  };

  if (door === 'sheet') {
    const sheetLabel = unknown ? t('roadmap.guide.parentUnknownLabel')
      : above > 0 ? t('roadmap.guide.parentsLabel', { label: GUIDE.title, count: above }) : title;
    const line = unknown ? t('roadmap.guide.unknownPhone')
      : above > 0 ? t('roadmap.guide.parentsPhone', { count: above }) : title;
    return (
      <button ref={guide.entry} type="button" className="st-guide-sheet-entry" aria-label={sheetLabel}
        aria-haspopup="dialog" aria-expanded={Boolean(guide.opened)} onClick={open}>
        <BookOpen size={20} strokeWidth={2} aria-hidden />
        <span>{line}</span>
        <ChevronRight size={20} strokeWidth={2} aria-hidden />
      </button>
    );
  }

  if (door === 'menu') {
    const detail = unknown ? (written ? t('roadmap.guide.unknownExcerpt', { excerpt: firstLine }) : null)
      : above > 0 ? (written ? t('roadmap.guide.parentsExcerpt', { count: above, excerpt: firstLine }) : t('roadmap.guide.parentsCount', { count: above }))
      : written ? firstLine : null;
    return (
      <button ref={guide.entry} type="button" role="menuitem" className="st-guide-menu-row" aria-label={label} aria-haspopup="dialog" onClick={open}>
        <BookOpen size={16} aria-hidden />
        <span className="st-guide-menu-row-text">
          <span className="st-guide-menu-row-title">{title}</span>
          {detail && <span ref={excerpt} className="st-guide-menu-row-detail">{detail}</span>}
        </span>
      </button>
    );
  }

  if (phone) {
    const Glyph = reads ? BookOpen : Plus;
    return (
      <button ref={guide.entry} type="button" className="st-guide-row" aria-label={unknown ? label : name} aria-describedby={!unknown && above > 0 ? aboveId : undefined}
        aria-haspopup="dialog" onClick={open}>
        <Glyph size={20} strokeWidth={1.67} aria-hidden />
        <span className="st-guide-row-text">
          <span className="st-guide-row-heading">
            <span className="st-guide-row-title">{title}</span>
            {!unknown && above > 0 && <span id={aboveId} className="st-guide-row-above">{t('roadmap.guide.aboveCount', { count: above })}</span>}
          </span>
          {written && <span ref={excerpt} className="st-guide-row-excerpt">{guide.text}</span>}
        </span>
        <ChevronRight size={20} strokeWidth={1.67} aria-hidden />
      </button>
    );
  }

  if (!written && !guide.owner) return null;
  const words = reads ? GUIDE.title : GUIDE.add;
  const Glyph = reads ? BookOpen : Plus;
  const tooltipShown = tooltip && !guide.opened;
  return (
    <span className="st-guide-icon-seat" onMouseEnter={() => setTooltip(true)} onMouseLeave={() => setTooltip(false)}
      onFocus={() => setTooltip(true)} onBlur={() => setTooltip(false)}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || !tooltipShown) return;
        event.preventDefault();
        event.stopPropagation();
        setTooltip(false);
      }}>
      <Tooltip label={words} side="bottom" open={tooltipShown}>
        <button ref={guide.entry} type="button" className="st-guide-icon" aria-label={words}
          aria-haspopup="dialog" aria-expanded={Boolean(guide.opened)} onClick={open}>
          <Glyph size={16} aria-hidden />
        </button>
      </Tooltip>
    </span>
  );
}
