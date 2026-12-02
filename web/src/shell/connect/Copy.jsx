// Copying text for an AI tool: the one Copy button both account pages draw, the code block that holds what it copies, and a
// card for a sentence to copy. Copy says Copied for a beat and says it again to a screen reader; a clipboard that refuses
// says so under the block or the card, and the text stands selected for copying by hand. Copy works signed out: it copies
// only what the page shows. Styled by connect.css.

import React, { useEffect, useRef, useState } from 'react';
import { Check, Copy as CopyGlyph } from 'lucide-react';
import { Tooltip } from '../../design-system';
import { t } from '../i18n/settings/index.js';
import './connect.css';

const COPIED_FOR_MS = 1500;

// `label` names what it copies ("Copy URL"); `compact` draws the glyph alone, the label its name and its tooltip, where a
// phone's row has no room for the words. `onCopied` hears each copy that reached the clipboard.
export function CopyButton({ text, label = t('shell.connect.copy'), compact = false, onCopied = null, onRefused = null }) {
  const [copied, setCopied] = useState(false);
  const beat = useRef(null);
  useEffect(() => () => clearTimeout(beat.current), []);

  const copy = async () => {
    clearTimeout(beat.current);
    if (!(await copyText(text))) {
      setCopied(false);
      onRefused?.();
      return;
    }
    setCopied(true);
    onCopied?.();
    beat.current = setTimeout(() => setCopied(false), COPIED_FOR_MS);
  };

  const glyph = copied ? <Check size={16} aria-hidden="true" /> : <CopyGlyph size={16} aria-hidden="true" />;
  const name = copied ? t('shell.connect.copied') : label;
  return (
    <>
      {compact
        ? <Tooltip label={name}>
          <button type="button" className={copied ? 'wm-copy is-glyph is-copied' : 'wm-copy is-glyph'} aria-label={name} onClick={copy}>{glyph}</button>
        </Tooltip>
        : <button type="button" className={copied ? 'wm-copy is-copied' : 'wm-copy'} onClick={copy}>{glyph}{name}</button>}
      <span className="wm-copy-status" role="status">{copied ? t('shell.copy.done') : ''}</span>
    </>
  );
}

// One thing to copy: its label (a path, a kind of text) and Copy in the head, the text in the system monospace below. A
// command leads with a dim ❯ that is not copied. `copyLabel` is Copy's word where plain Copy says too little (Copy URL).
export function CodeBlock({ label, code, command = false, copyLabel, onCopied = null }) {
  const byHand = useCopyByHand();
  return (
    <figure className="wm-code">
      <figcaption className="wm-code-head">
        <span>{label}</span>
        <CopyButton text={code} label={copyLabel} onCopied={onCopied} onRefused={byHand.offer} />
      </figcaption>
      <pre className="wm-code-body">{command && <span className="wm-code-prompt" aria-hidden="true">❯</span>}<code ref={byHand.text}>{code}</code></pre>
      {byHand.offered && <p className="wm-code-refused" role="alert">{t('shell.copy.refused')}</p>}
    </figure>
  );
}

// A sentence to copy, such as a prompt to try in an AI tool: the sentence, and Copy under it.
export function CopyCard({ text, onCopied = null }) {
  const byHand = useCopyByHand();
  return (
    <figure className="wm-copy-card">
      <p ref={byHand.text}>{text}</p>
      <div><CopyButton text={text} onCopied={onCopied} onRefused={byHand.offer} /></div>
      {byHand.offered && <p className="wm-code-refused" role="alert">{t('shell.copy.refused')}</p>}
    </figure>
  );
}

// What a clipboard that refuses leaves: the text selected for copying by hand, and a line that says so.
function useCopyByHand() {
  const text = useRef(null);
  const [offered, setOffered] = useState(false);
  const offer = () => {
    setOffered(true);
    const range = document.createRange();
    range.selectNodeContents(text.current);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
  };
  return { text, offered, offer };
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    let copied = false;
    try { copied = document.execCommand('copy'); } catch { copied = false; }
    area.remove();
    return copied;
  }
}
