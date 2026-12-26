// Pointer input reaches the canvas outside the selected-step bar, Fork and the camera controls. The camera is I.08's from
// 744px, a pill in the bottom-right corner, and I.10's on a phone, at the right thumb above a reader's Fork pill.

import React, { useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, ZoomIn, ZoomOut } from 'lucide-react';
import { Button, Icon, Tooltip } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { KIND_CSS } from '../theme.js';
import { DOCK_WIDTH, TABLET_PANEL_WIDTH } from './viewport.js';
import { useCoveredLayer } from '../step/composerFocus.js';
import { DeviceLine } from '../room/DeviceLine.jsx';
import { COLUMN_TITLES, DISPLAY, FORK_OFFER, OPEN_STEP, RECOLOR, formatCount, openTreeLabel, reasonLine, treeLine, upNextCount } from '../copy.js';
import { OpeningGlyph } from '../OpeningMarks.jsx';
import { useTreeDoor } from '../room/useTreeVisit.js';
import { Sheet } from '../board/BoardControls.jsx';
import { MenuList, RoomMenu } from '../RoomMenu.jsx';
import { t } from '../i18n/index.js';
import './graph.css';

const SAFE_BOTTOM = 'env(safe-area-inset-bottom, 0px)';
// The reader's Fork this tree pill, above the bottom safe area; whatever must clear it reads its geometry here.
export const FORK_PILL = { bottom: 18, height: 50 };
// The camera from 744px, as I.08 draws it, and on a phone: its height and its seat above the bottom edge, or above the
// Fork pill where a reader has one.
export const GRAPH_CAMERA_SIZE = { width: 245, height: 42 };
const PHONE_CAMERA = { bottom: 28, height: 46, gap: 8 };
export const phoneCameraBottom = (forkPill) => (forkPill ? FORK_PILL.bottom + FORK_PILL.height + PHONE_CAMERA.gap : PHONE_CAMERA.bottom);
export const phoneChromeHeight = (forkPill) => phoneCameraBottom(forkPill) + PHONE_CAMERA.height;

export function GraphChrome({
  onFork,
  deviceLine = null,
  guide = null,
  ctaEcho = false,
  onFocus,
  onShowAll,
  next = null,
  view = 'tree',
  band = 'phone',
  rowBottom = 0,
  onZoomIn,
  onZoomOut,
  cameraRight = 24,
  cameraBottom = 24,
  onTopBottom,
  step = null,
  onOpenStep = null,
  onBarBottom,
}) {
  const [pressed, setPressed] = useState(false);
  const nudgeRef = useRef(null);
  const barRef = useRef(null);

  const appear = 'wm-fade-in-up var(--duration-fast) var(--ease-soft)';
  const canvasView = view === 'tree';
  const phone = band === 'phone';
  const phoneGraph = phone && canvasView;
  const nudge = phoneGraph && Boolean(deviceLine || guide);
  const showStep = phoneGraph && Boolean(step);
  const forkPill = Boolean(onFork) && !showStep && phone;
  const opening = step?.opening ?? null;
  const openTree = useTreeDoor(step, 'bar');

  useLayoutEffect(() => {
    if (!onBarBottom) return undefined;
    const bar = barRef.current;
    if (!showStep || !bar) {
      onBarBottom(0);
      return undefined;
    }
    const measure = () => onBarBottom(bar.getBoundingClientRect().height);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(bar, { box: 'border-box' });
    return () => {
      observer.disconnect();
      onBarBottom(0);
    };
  }, [showStep, onBarBottom]);

  useLayoutEffect(() => {
    if (!onTopBottom && !nudge) return undefined;
    const measure = () => {
      const nudged = nudgeRef.current;
      onTopBottom?.(Math.max(rowBottom, nudged ? nudged.offsetTop + nudged.offsetHeight : 0));
    };
    measure();
    const observer = new ResizeObserver(measure);
    if (nudgeRef.current) observer.observe(nudgeRef.current, { box: 'border-box' });
    window.addEventListener('resize', measure);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [onTopBottom, nudge, canvasView, rowBottom]);

  return (
    <div
      className="st-graph-chrome"
      style={{ position: 'absolute', inset: 0, pointerEvents: 'none', zIndex: 20 }}
    >
      {/* Fork CTA — the share page's one verb; absent on your own trees */}
      {forkPill && (
      <button
        type="button"
        className={ctaEcho ? 'wm-cta-echo' : undefined}
        onClick={onFork}
        onPointerDown={() => setPressed(true)}
        onPointerUp={() => setPressed(false)}
        onPointerLeave={() => setPressed(false)}
        onPointerCancel={() => setPressed(false)}
        style={{
          position: 'absolute',
          bottom: `calc(${SAFE_BOTTOM} + ${FORK_PILL.bottom}px)`,
          left: '50%',
          transform: `translateX(-50%) scale(${pressed ? 0.97 : 1})`,
          pointerEvents: 'auto',
          display: 'inline-flex',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 8,
          height: FORK_PILL.height,
          padding: '0 22px',
          border: 'none',
          borderRadius: 'var(--radius-pill)',
          background: 'var(--color-brand)',
          color: 'var(--text-on-accent)',
          fontFamily: 'var(--font-text)',
          fontWeight: 700,
          fontSize: 'var(--text-base)',
          boxShadow: 'var(--shadow-md)',
          cursor: 'pointer',
          transition: 'transform var(--duration-fast) var(--ease-standard)',
          animation: appear,
        }}
      >
        <Icon name="git-branch-plus" size={18} />
        {FORK_OFFER}
      </button>
      )}

      {showStep && (
        <div ref={barRef} className="st-graph-step-bar" data-graph-step-bar="">
          <div className={`st-graph-step-heading${opening ? ' st-graph-step-heading--tree' : ''}`}>
            {opening && <span className={`st-graph-step-glyph st-graph-step-glyph--${opening.face}`}><OpeningGlyph face={opening.face} size={20} /></span>}
            {(onFork || openTree) && onOpenStep ? (
              <button type="button" className="st-graph-step-title" onClick={() => onOpenStep(step.id)}>
                {step.title}
              </button>
            ) : <span className="st-graph-step-title">{step.title}</span>}
            <span className="st-graph-step-state">{(opening && treeLine(opening, COLUMN_TITLES[step.state])) ?? COLUMN_TITLES[step.state]}</span>
          </div>
          <button type="button" className="st-graph-step-primary" data-graph-step-primary=""
            onClick={onFork ?? openTree ?? (() => onOpenStep?.(step.id))}>
            {onFork ? FORK_OFFER : openTree ? openTreeLabel(opening) : OPEN_STEP}
          </button>
        </div>
      )}

      {nudge && (
        <div ref={nudgeRef} className="st-roadmap-device-nudge" style={{ top: rowBottom }}>
          {deviceLine && <DeviceLine {...deviceLine} />}
          {guide}
        </div>
      )}

      {phoneGraph && (
        <div className="st-graph-camera st-graph-camera--phone" role="group" aria-label={t('roadmap.camera.label')}
          style={{ bottom: `calc(${SAFE_BOTTOM} + ${phoneCameraBottom(forkPill)}px)` }}>
          <FocusSplit next={next} band={band} onFocus={onFocus} />
          <span className="st-graph-camera-divider" aria-hidden />
          <button type="button" className="st-graph-camera-action" aria-keyshortcuts="0" onClick={onShowAll}>{t('roadmap.camera.allSteps')}</button>
        </div>
      )}

      {canvasView && !phone && (
        <div className="st-graph-camera" role="group" aria-label={t('roadmap.camera.label')}
          style={{ right: cameraRight, bottom: cameraBottom }}>
          <Named label={t('roadmap.camera.zoomOut')} keys="Meta+-" shown={band === 'desktop'}>
            <button type="button" className="st-graph-camera-zoom" aria-label={t('roadmap.camera.zoomOut')} onClick={onZoomOut}>
              <ZoomOut size={16} strokeWidth={1.33333} aria-hidden />
            </button>
          </Named>
          <Named label={t('roadmap.camera.zoomIn')} keys="Meta+=" shown={band === 'desktop'}>
            <button type="button" className="st-graph-camera-zoom" aria-label={t('roadmap.camera.zoomIn')} onClick={onZoomIn}>
              <ZoomIn size={16} strokeWidth={1.33333} aria-hidden />
            </button>
          </Named>
          <span className="st-graph-camera-divider" aria-hidden />
          <FocusSplit next={next} band={band} onFocus={onFocus} />
          <button type="button" className="st-graph-camera-action" aria-keyshortcuts="0" onClick={onShowAll}>{t('roadmap.camera.allSteps')}</button>
        </div>
      )}

    </div>
  );
}

// A camera control's tooltip, where the room shows tooltips.
function Named({ label, keys, shown, children }) {
  return shown ? <Tooltip label={label} keys={keys}>{children}</Tooltip> : children;
}

// Focus ⌄ (I.08, I.10): Focus frames the frontier (F); ⌄ lists the up-next steps, a menu from 744px and a sheet on a phone,
// and choosing one glides the camera to it. Opening, choosing and closing tell `roadmap_whats_next`.
function FocusSplit({ next, band, onFocus }) {
  const phone = band === 'phone';
  const opener = useRef(null);
  const [host, setHost] = useState(null);
  const told = (step) => track('roadmap_whats_next', { step, count: countBucket(next.count), band });
  const rows = next?.count > 0 ? next.cards.map((card) => ({
    id: card.id, role: 'menuitem', label: card.step.label, hue: card.step.color, detail: reasonLine(card),
    run: () => {
      told('pick');
      if (phone) {
        setHost(null);
        opener.current.focus();
      }
      next.onOpen(card.id);
    },
  })) : [];
  const sections = [{ id: 'next', heading: next ? upNextCount(next) : null, rows }];
  const focus = (
    <Named label={t('roadmap.camera.focus')} keys="F" shown={band === 'desktop'}>
      <button type="button" className={`st-graph-camera-action${rows.length > 0 ? ' st-graph-focus-main' : ''}`} aria-keyshortcuts="F" onClick={onFocus}>
        {t('roadmap.camera.focus')}
      </button>
    </Named>
  );
  if (rows.length === 0) return <span className="st-graph-focus">{focus}</span>;
  if (phone) {
    return (
      <span className="st-graph-focus">
        {focus}
        <button ref={opener} type="button" className="st-graph-focus-more" aria-label={DISPLAY.upNext} aria-haspopup="dialog" aria-expanded={host !== null}
          onClick={() => {
            told('open');
            setHost(opener.current.closest('.st-root') ?? document.body);
          }}>
          <ChevronDown size={16} strokeWidth={1.33333} aria-hidden />
        </button>
        {host && (
          <Sheet host={host} variant="menu" title={upNextCount(next)} onClose={() => {
            told('close');
            setHost(null);
            opener.current.focus();
          }}>
            <MenuList label={DISPLAY.upNext} sections={[{ ...sections[0], heading: null }]} />
          </Sheet>
        )}
      </span>
    );
  }
  return (
    <span className="st-graph-focus">
      {focus}
      <RoomMenu label={DISPLAY.upNext} sections={sections} place="above" onOpen={() => told('open')} onClose={() => told('close')}
        opener={({ open, ...wiring }) => (
          <button type="button" className="st-graph-focus-more" aria-label={DISPLAY.upNext} {...wiring}>
            <ChevronDown size={16} strokeWidth={1.33333} aria-hidden />
          </button>
        )} />
    </span>
  );
}

// The Graph's right-hand seat: one tenant at a time, keyed so its entrance replays.
export function GraphDock({ open, top, tablet = false, tenant, children }) {
  const layerRef = useRef(null);
  useCoveredLayer(layerRef, !open);
  return (
    <div className="st-dock-seat">
      <aside ref={layerRef} className={`st-detail-panel ${tablet ? 'st-detail-panel--tablet' : ''} ${open ? 'st-detail-panel--open' : ''}`}
        style={{ width: tablet ? TABLET_PANEL_WIDTH : DOCK_WIDTH, top }}>
        <div className="st-dock-tenant" key={tenant}>{children}</div>
      </aside>
    </div>
  );
}

export function GraphSelectionBar({ stepCount, linkCount, choice, onPreviewKind, onRestoreKind, onRecolor, onMarkDone, onPreviewDelete, onClearDelete, onDelete }) {
  return (
    <div className="st-selection-bar" role="status">
      <span className="st-selection-count">{t('roadmap.bulk.selected', { count: stepCount + linkCount, shown: formatCount(stepCount + linkCount) })}</span>
      {stepCount > 0 && (
        <div className="st-step-kinds" role="group" aria-label={RECOLOR.steps}>
          {choice.kinds.map((kind) => (
            <button
              key={kind.id}
              type="button"
              className={`st-step-swatch ${kind.hue === choice.shared ? 'st-step-swatch--current' : ''}`}
              style={{ background: KIND_CSS[kind.hue].base }}
              title={kind.label}
              aria-label={RECOLOR.selection(kind.label)}
              onPointerEnter={() => onPreviewKind(kind.hue)}
              onPointerLeave={onRestoreKind}
              onClick={() => onRecolor(kind.hue)}
            />
          ))}
        </div>
      )}
      {stepCount > 0 && (
        <button type="button" className="st-selection-done" onClick={onMarkDone}>{t('roadmap.graph.markAllDone')}</button>
      )}
      {onDelete && (
        <span className="st-selection-delete" onPointerEnter={onPreviewDelete} onPointerLeave={onClearDelete}>
          <Button variant="danger" size="sm" onClick={onDelete}>{t('roadmap.common.delete')}</Button>
        </span>
      )}
    </div>
  );
}

// The desktop editor's Graph of a roadmap with no steps.
export function EmptyGraphCard({ onAddFirstStep }) {
  return (
    <div style={{ position: 'absolute', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', zIndex: 15, pointerEvents: 'none' }}>
      <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 'var(--space-4)', padding: 'var(--space-6) var(--space-7)', background: 'var(--surface-card)', border: '1px solid var(--border-subtle)', borderRadius: 'var(--radius-frame)', boxShadow: 'var(--shadow-md)', pointerEvents: 'auto', textAlign: 'center' }}>
        <div style={{ fontFamily: 'var(--font-text)', fontWeight: 700, fontSize: 'var(--text-lg)', color: 'var(--text-primary)' }}>{t('roadmap.graph.emptyTitle')}</div>
        <p style={{ margin: 0, fontSize: 'var(--text-sm)', color: 'var(--text-secondary)' }}>{t('roadmap.graph.emptyBody')}</p>
        <Button onClick={onAddFirstStep}>{t('roadmap.graph.emptyAction')}</Button>
        <p style={{ margin: 0, fontSize: 'var(--text-xs)', color: 'var(--text-tertiary)' }}>{t('roadmap.graph.emptyPaste')}</p>
      </div>
    </div>
  );
}
