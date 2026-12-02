// The one confirm on the settings page, for every act that cannot be taken back: an alertdialog whose title names the act
// and the thing, a body saying what happens, Cancel (focused first) and a danger button repeating the verb. Escape and Cancel
// close it; while the act runs both wait, the focus staying where it is, and a failure keeps it open with the reason.
// `armed` false holds the act until the body's own condition is met (the typed email of Close account).
//
// It stands in the document, not the page: the shell's room contains its layout, which would hold a fixed scrim to the
// room's scrolled top and pull the page there as the dialog takes focus (dialog-scroll-jump-under-containment).

import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Button } from '../../design-system';
import { useDialogFocus } from '../../design-system/feedback/Dialog.jsx';
import { t } from '../i18n/settings/index.js';

export function ConfirmDialog({ title, act, busyAct, onConfirm, onCancel, busy = false, failure = null, armed = true, wide = false, children }) {
  const card = useRef(null);
  const ids = useId();
  const close = () => { if (!busy) onCancel(); };
  const onKeyDown = useDialogFocus({ open: true, cardRef: card, onClose: close });
  useFocusAfterAct();
  // Cancel takes the focus as the dialog opens, so an Enter pressed in haste keeps everything.
  useLayoutEffect(() => { card.current.querySelector('[data-cancel] button')?.focus(); }, []);

  return createPortal(
    <div className="wm-confirm-scrim" onClick={close}>
      <div ref={card} className={wide ? 'wm-confirm is-wide' : 'wm-confirm'} role="alertdialog" aria-modal="true"
        aria-labelledby={`${ids}-title`} aria-describedby={`${ids}-body`} tabIndex={-1}
        onKeyDown={onKeyDown} onClick={(event) => event.stopPropagation()}>
        <h2 id={`${ids}-title`}>{title}</h2>
        <div id={`${ids}-body`} className="wm-confirm-body">
          {children}
          {failure && <p className="wm-confirm-failed" role="alert">{failure}</p>}
        </div>
        <div className="wm-confirm-foot">
          <span data-cancel="" style={{ display: 'contents' }}>
            <Button variant="ghost" size="sm" held={busy} onClick={close}>{t('shell.common.cancel')}</Button>
          </span>
          <Button variant="danger" size="sm" disabled={!armed} ariaBusy={busy} onClick={() => { if (!busy) onConfirm(); }}>
            {busy ? busyAct : act}
          </Button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

export default ConfirmDialog;

// The dialog hands the focus back to its opener as it closes. An act that took the opener's row away hands it instead to the
// control that came after it in its section (the next row's, or the group's add row), else to the nearest before it (the
// row the rows opened from), else to the section's heading.
const CONTROLS = 'a[href], button, input, select, textarea, [tabindex="0"]';

function useFocusAfterAct() {
  const [place] = useState(() => {
    const opener = document.activeElement;
    const section = opener?.closest?.('.wm-settings-section');
    if (!section) return null;
    const controls = [...section.querySelectorAll(CONTROLS)];
    const at = controls.indexOf(opener);
    return { opener, section, after: controls.slice(at + 1), before: controls.slice(0, Math.max(at, 0)).reverse() };
  });
  useEffect(() => () => {
    if (!place || place.opener.isConnected) return;
    const standing = (control) => control.isConnected && !control.disabled && control.getClientRects().length > 0;
    const next = place.after.find(standing) ?? place.before.find(standing) ?? place.section.querySelector('h2');
    next?.focus();
  }, [place]);
}
