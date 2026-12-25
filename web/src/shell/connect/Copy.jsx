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

// `label` is the word it shows ("Copy URL"); `name`, where the page gives one, is what it is called to a screen reader and
// speech, the label first and then whose it is ("Copy URL for Claude"). `compact` draws the glyph alone, with the label as
// its tooltip, where a phone's row has no room for the words. `onCopied` hears each copy that reached the clipboard.
export function CopyButton({ text, label = t('shell.connect.copy'), name = null, compact = false, onCopied = null, onRefused = null }) {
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
  const word = copied ? t('shell.connect.copied') : label;
  const called = copied ? word : name ?? (compact ? label : null);
  return (
    <>
      {compact
        ? <Tooltip label={word}>
          <button type="button" className={copied ? 'wm-copy is-glyph is-copied' : 'wm-copy is-glyph'} aria-label={called} onClick={copy}>{glyph}</button>
        </Tooltip>
        : <button type="button" className={copied ? 'wm-copy is-copied' : 'wm-copy'} aria-label={called ?? undefined} onClick={copy}>{glyph}{word}</button>}
      <span className="wm-copy-status" role="status">{copied ? t('shell.copy.done') : ''}</span>
    </>
  );
}

// One thing to copy: its label (a path, a kind of text) and Copy in the head, the text in the system monospace below. A
// command leads with a dim ❯ that is not copied. `copyLabel` is Copy's word where plain Copy says too little (Copy URL), and
// `copyName` its name to a screen reader. `refusedElsewhere` counts the times a Copy of the same text outside the block
// was refused: each time the block offers its text by hand and takes the focus.
export function CodeBlock({ label, code, command = false, copyLabel, copyName = null, refusedElsewhere = 0, onCopied = null }) {
  const byHand = useCopyByHand();
  useEffect(() => { if (refusedElsewhere) byHand.offer({ focus: true }); }, [refusedElsewhere]);
  return (
    <figure ref={byHand.frame} className="wm-code" tabIndex={-1}>
      <figcaption className="wm-code-head">
        <span>{label}</span>
        <CopyButton text={code} label={copyLabel} name={copyName} onCopied={onCopied} onRefused={byHand.offer} />
      </figcaption>
      <pre className="wm-code-body">{command && <span className="wm-code-prompt" aria-hidden="true">❯</span>}<code ref={byHand.text}>{words(code)}</code></pre>
      {byHand.offered && <p className="wm-code-refused" role="alert">{t('shell.copy.refused')}</p>}
    </figure>
  );
}

// The code with each word kept whole where a line has room for it: a browser would break `--url` after its hyphens.
function words(code) {
  return code.split(/(\s+)/).map((part, index) => (index % 2 ? part : <span key={index} className="wm-code-word">{part}</span>));
}

// A sentence to copy, such as a prompt to try in an AI tool: the sentence, and Copy under it, called `name`.
export function CopyCard({ text, name = null, onCopied = null }) {
  const byHand = useCopyByHand();
  return (
    <figure ref={byHand.frame} className="wm-copy-card" tabIndex={-1}>
      <p ref={byHand.text}>{text}</p>
      <div><CopyButton text={text} name={name} onCopied={onCopied} onRefused={byHand.offer} /></div>
      {byHand.offered && <p className="wm-code-refused" role="alert">{t('shell.copy.refused')}</p>}
    </figure>
  );
}

// What a clipboard that refuses leaves: the text selected for copying by hand, and a line that says so. Offered for a Copy
// elsewhere, the frame takes the focus first, so the selection stands where the person is.
function useCopyByHand() {
  const frame = useRef(null);
  const text = useRef(null);
  const [offered, setOffered] = useState(false);
  const offer = ({ focus = false } = {}) => {
    setOffered(true);
    if (focus) frame.current?.focus();
    const range = document.createRange();
    range.selectNodeContents(text.current);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
  };
  return { frame, text, offered, offer };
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
