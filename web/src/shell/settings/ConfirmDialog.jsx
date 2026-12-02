// The one confirm on the settings page, for every act that cannot be taken back: an alertdialog whose title names the act
// and the thing, a body saying what happens, Cancel (focused first) and a danger button repeating the verb. Escape and Cancel
// close it; while the act runs both wait, and a failure keeps it open with the reason. `armed` false holds the act until the
// body's own condition is met (the typed email of Close account).
//
// It stands in the document, not the page: the shell's room contains its layout, which would hold a fixed scrim to the
// room's scrolled top and pull the page there as the dialog takes focus (dialog-scroll-jump-under-containment).

import React, { useId, useLayoutEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { Button } from '../../design-system';
import { useDialogFocus } from '../../design-system/feedback/Dialog.jsx';
import { t } from '../i18n/settings/index.js';

export function ConfirmDialog({ title, act, busyAct, onConfirm, onCancel, busy = false, failure = null, armed = true, wide = false, children }) {
  const card = useRef(null);
  const ids = useId();
  const close = () => { if (!busy) onCancel(); };
  const onKeyDown = useDialogFocus({ open: true, cardRef: card, onClose: close });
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
            <Button variant="ghost" size="sm" disabled={busy} onClick={close}>{t('shell.common.cancel')}</Button>
          </span>
          <Button variant="danger" size="sm" disabled={busy || !armed} ariaBusy={busy} onClick={onConfirm}>{busy ? busyAct : act}</Button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

export default ConfirmDialog;
