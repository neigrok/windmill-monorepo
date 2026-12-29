import React, { useEffect, useId, useRef } from 'react';
import { createPortal } from 'react-dom';
import { Dialog } from '../../../design-system';
import { Sheet } from '../board/BoardControls.jsx';
import { useComposerViewport } from '../step/composerFocus.js';
import './folders.css';

// One form or question over the page: a dialog from 744px and a sheet over the keyboard on a phone, in one `role`
// (`alertdialog` for a question about what is lost). It owns the focus: the control in `first`, a ref, takes it as the
// dialog opens, as the window crosses 744px and as another question is `asked` in its place, and what opened it takes it
// back once it closes, or the control at `opener`, a selector, where the page has drawn that one again. `instead` stands in
// its place meanwhile, as the question about a draft does.
export function AdaptiveDialog({ phone, role = 'dialog', title, titleClass = 'st-folder-dialog-title', sheetClass, width, first, opener = null, asked = null, instead = null, actions, onClose, children }) {
  const openedBy = useRef(document.activeElement);
  const met = useRef(false);
  const titleId = useId();
  const viewport = useComposerViewport(phone);
  const standing = instead === null;

  useEffect(() => {
    if (!standing) return;
    const control = first.current.querySelector('input, button');
    control.focus({ preventScroll: true });
    if (!met.current) control.select?.();
    met.current = true;
  }, [phone, asked, standing]);

  useEffect(() => () => {
    requestAnimationFrame(() => {
      if (document.activeElement !== document.body) return;
      const control = openedBy.current.isConnected || opener === null ? openedBy.current : document.querySelector(opener);
      control?.focus({ preventScroll: true });
    });
  }, []);

  if (!standing) return createPortal(<div className={`st-folder-discard${phone ? ' is-phone' : ''}`}>{instead}</div>, document.body);
  if (phone) {
    return (
      <Sheet key={asked} host={document.body} variant="menu" className={`st-folder-sheet ${sheetClass}`} style={viewport.style} role={role}
        title={<span className={titleClass}>{title}</span>} onClose={onClose}>
        {children}
        {actions}
      </Sheet>
    );
  }
  return createPortal(
    <Dialog key={asked} open role={role} width={width} onClose={onClose} labelledBy={titleId} footer={actions}
      header={<h2 id={titleId} className={titleClass}>{title}</h2>}>
      {children}
    </Dialog>,
    document.body,
  );
}
