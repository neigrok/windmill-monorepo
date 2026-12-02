// Copying text for an AI tool: the one Copy button both account pages draw, and the code block that holds what it copies.
// Copy says Copied for a beat and says it again to a screen reader; a clipboard that refuses says so under the block, and the
// text stands selected for copying by hand. Styled by connect.css.

import React, { useEffect, useRef, useState } from 'react';
import { Check, Copy as CopyGlyph } from 'lucide-react';
import { t } from '../i18n/settings/index.js';
import './connect.css';

const COPIED_FOR_MS = 1500;

export function CopyButton({ text, label = t('shell.connect.copy'), onRefused = null }) {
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
    beat.current = setTimeout(() => setCopied(false), COPIED_FOR_MS);
  };

  return (
    <>
      <button type="button" className={copied ? 'wm-copy is-copied' : 'wm-copy'} onClick={copy}>
        {copied ? <Check size={16} aria-hidden="true" /> : <CopyGlyph size={16} aria-hidden="true" />}
        {copied ? t('shell.connect.copied') : label}
      </button>
      <span className="wm-copy-status" role="status">{copied ? t('shell.copy.done') : ''}</span>
    </>
  );
}

// One thing to copy: its label (a path, a kind of text) and Copy in the head, the text in the system monospace below. A
// command leads with a dim ❯ that is not copied.
export function CodeBlock({ label, code, command = false }) {
  const text = useRef(null);
  const [refused, setRefused] = useState(false);
  const selectText = () => {
    setRefused(true);
    const range = document.createRange();
    range.selectNodeContents(text.current);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
  };
  return (
    <figure className="wm-code">
      <figcaption className="wm-code-head">
        <span>{label}</span>
        <CopyButton text={code} onRefused={selectText} />
      </figcaption>
      <pre className="wm-code-body">{command && <span className="wm-code-prompt" aria-hidden="true">❯</span>}<code ref={text}>{code}</code></pre>
      {refused && <p className="wm-code-refused" role="alert">{t('shell.copy.refused')}</p>}
    </figure>
  );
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
