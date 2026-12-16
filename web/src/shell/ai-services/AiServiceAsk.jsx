import React, { useId, useLayoutEffect, useRef } from 'react';
import { ExternalLink, MessagesSquare, Mic, Quote } from 'lucide-react';
import { Button } from '../../design-system';
import { t } from '../i18n/index.js';
import './aiServiceAsk.css';

const FEATURES = {
  coach: { Icon: MessagesSquare, title: () => t('shell.aiServices.ask.coachTitle'), name: () => t('shell.aiServices.coach'), shares: () => t('shell.aiServices.coachShares') },
  talk: { Icon: Mic, title: () => t('shell.aiServices.ask.talkTitle'), name: () => t('shell.aiServices.talk'), shares: () => t('shell.aiServices.talkShares') },
  echoes: { Icon: Quote, title: () => t('shell.aiServices.ask.echoesTitle'), name: () => t('shell.aiServices.echoes'), shares: () => t('shell.aiServices.echoesShares') },
};
const CHOICES = { ask: ['turn_on', 'not_now', 'dismissed'], blocking: ['turn_on', 'leave_off'] };

// The ask a use raised (docs/design/web/ai-consent.md): a modal <dialog> in the top layer, centred from 640px and a bottom
// sheet below, naming the one feature that asks, what it shares, and the privacy policy. It closes with the person's choice as
// its return value, which `onAnswer` hears once, and the browser hands focus back to what held it. An ask closes on Escape and
// on its backdrop as dismissed; the blocking ask closes only on its two buttons, and opens again where the browser closed it
// on Escape regardless. A close the browser queued before the dialog opened again answers nothing.
export function AiServiceAsk({ ask, onAnswer }) {
  const dialog = useRef(null);
  const heading = useRef(null);
  const leaving = useRef(false);
  const titleId = useId();
  const lineId = useId();
  const blocking = ask.kind === 'blocking';
  const { Icon, title, name, shares } = FEATURES[ask.feature];

  useLayoutEffect(() => {
    const node = dialog.current;
    leaving.current = false;
    node.showModal();
    heading.current.focus();
    return () => {
      leaving.current = true;
      if (node.open) node.close();
    };
  }, []);

  const close = (choice) => dialog.current.close(choice);
  const closed = () => {
    const node = dialog.current;
    if (leaving.current || node.open) return;
    const choice = node.returnValue || 'dismissed';
    node.returnValue = '';
    if (CHOICES[ask.kind].includes(choice)) {
      onAnswer(choice);
      return;
    }
    node.showModal();
    heading.current.focus();
  };

  return (
    <dialog ref={dialog} className="wm-ai-ask" aria-labelledby={titleId} aria-describedby={lineId}
      onCancel={(event) => {
        event.preventDefault();
        if (!blocking) close('dismissed');
      }}
      onClose={closed}
      onClick={(event) => { if (!blocking && event.target === event.currentTarget) close('dismissed'); }}>
      <div className="wm-ai-ask-body">
        <div className="wm-ai-ask-head">
          <h2 ref={heading} id={titleId} className="wm-ai-ask-title" tabIndex={-1}>{title()}</h2>
          <p id={lineId} className="wm-ai-ask-line">{t('shell.aiServices.ask.line')}</p>
        </div>
        <ul className="wm-ai-ask-features">
          <li className="wm-ai-ask-feature">
            <Icon size={16} aria-hidden="true" />
            <span className="wm-ai-ask-feature-text">
              <span className="wm-ai-ask-feature-name">{name()}</span>
              <span className="wm-ai-ask-feature-shares">{shares()}</span>
            </span>
          </li>
        </ul>
        <a className="wm-ai-ask-privacy" href="/privacy.html#processors" target="_blank" rel="noopener">
          {t('shell.aiServices.privacy')}<ExternalLink size={16} aria-hidden="true" />
        </a>
        <div className="wm-ai-ask-answers">
          {blocking
            ? <Button variant="secondary" full onClick={() => close('leave_off')}>{t('shell.aiServices.ask.leaveOff')}</Button>
            : <Button variant="secondary" full onClick={() => close('not_now')}>{t('shell.aiServices.ask.notNow')}</Button>}
          <Button full onClick={() => close('turn_on')}>{t('shell.aiServices.ask.turnOn')}</Button>
        </div>
      </div>
    </dialog>
  );
}
