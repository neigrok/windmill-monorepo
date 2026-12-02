// Mint-and-reveal panel for a personal MCP key. The server keeps only the token's hash, so the
// reveal after a mint is the only moment it exists in the clear. `door` is the page it stands on, settings or connect.

import React, { useEffect, useRef, useState } from 'react';
import { Button, Input } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { createMcpKey } from '../auth/McpKeyClient.js';
import { reportWriteFailure } from '../settings/reportWriteFailure.js';
import { t } from '../i18n/settings/index.js';

const MCP_URL = 'https://windmill.works/mcp';

export function McpKeyPanel({ door, signedIn, onRequireSignIn, onMinted, compact = false }) {
  const [name, setName] = useState('');
  const [minted, setMinted] = useState(null); // { id, name, token, createdMs } after a mint
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(null);
  const [copied, setCopied] = useState(false);
  const [copyFailed, setCopyFailed] = useState(false);
  const copiedTimer = useRef(null);

  useEffect(() => () => clearTimeout(copiedTimer.current), []);

  const generate = async () => {
    if (!signedIn) { onRequireSignIn?.(); return; }
    setBusy(true);
    setError(null);
    try {
      const key = await createMcpKey(name.trim() || undefined);
      track('api_key_mint', { outcome: 'minted', door });
      setMinted(key);
      onMinted?.();
    } catch (e) {
      if (e?.status === 401) {
        track('api_key_mint', { outcome: 'lapsed', door });
        if (onRequireSignIn) onRequireSignIn();
        else setError(t('shell.mcpKey.sessionExpired'));
        return;
      }
      track('api_key_mint', { outcome: 'failed', door });
      reportWriteFailure('account-key-mint', e);
      setError(t('shell.mcpKey.generateFailed'));
    } finally {
      setBusy(false);
    }
  };

  const header = minted ? `Authorization: Bearer ${minted.token}` : '';

  const copy = async () => {
    if (!(await copyText(header))) {
      setCopyFailed(true);
      clearTimeout(copiedTimer.current);
      copiedTimer.current = setTimeout(() => setCopyFailed(false), 2500);
      return;
    }
    setCopied(true);
    clearTimeout(copiedTimer.current);
    copiedTimer.current = setTimeout(() => setCopied(false), 1500);
  };

  const done = () => {
    setMinted(null);
    setName('');
    setError(null);
    setCopied(false);
    setCopyFailed(false);
  };

  if (minted) {
    return (
      <div style={{ marginTop: compact ? 0 : 10 }}>
        <p style={honesty}>{t('shell.mcpKey.shownOnce')}</p>

        <div style={well}>
          <div style={wellHead}>
            <span style={wellLang}>{minted.name ? t('shell.mcpKey.headerNamed', { name: minted.name }) : t('shell.mcpKey.header')}</span>
            <button type="button" style={copied ? copyBtnOk : copyBtn} onClick={copy}>
              {copied ? t('shell.connect.copied') : copyFailed ? t('shell.mcpKey.pressCopy') : t('shell.connect.copy')}
            </button>
          </div>
          <pre style={wellPre}>{header}</pre>
        </div>

        <p style={usage}>{t('shell.mcpKey.usage', { url: MCP_URL })}</p>

        <div style={{ marginTop: 10 }}>
          <Button variant="ghost" size="sm" onClick={done}>{t('shell.common.done')}</Button>
        </div>
      </div>
    );
  }

  return (
    <div style={{ marginTop: compact ? 0 : 10 }}>
      <div style={{ maxWidth: 320 }}>
        <Input
          label={t('shell.mcpKey.nameLabel')}
          placeholder={t('shell.mcpKey.namePlaceholder')}
          value={name}
          onChange={(e) => { setName(e.target.value); if (error) setError(null); }}
        />
      </div>
      <div style={{ marginTop: 10 }}>
        <Button variant="secondary" size="sm" disabled={busy} onClick={generate}>
          {busy ? t('shell.mcpKey.generating') : t('shell.mcpKey.generate')}
        </Button>
      </div>
      {error && <p style={errorLine}>{error}</p>}
    </div>
  );
}

export default McpKeyPanel;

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

const honesty = { fontSize: 'var(--text-xs)', lineHeight: 1.5, color: 'var(--text-secondary)', margin: '0 0 8px' };
const usage = { fontSize: 'var(--text-xs)', lineHeight: 1.5, color: 'var(--text-tertiary)', margin: '8px 2px 0', wordBreak: 'break-word' };
const errorLine = { fontSize: 'var(--text-xs)', color: 'var(--color-danger)', margin: '8px 0 0' };

const well = { background: 'var(--neutral-900)', borderRadius: 'var(--radius-surface)', overflow: 'hidden' };
const wellHead = { display: 'flex', alignItems: 'center', gap: 8, padding: '8px 8px 0 12px' };
const wellLang = { flex: 1, fontFamily: 'var(--font-text)', fontSize: '9px', fontWeight: 700, letterSpacing: '.07em', color: 'var(--neutral-500)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' };
const copyBtn = {
  fontFamily: 'var(--font-text)', fontSize: '10px', fontWeight: 800, color: 'var(--neutral-0)',
  background: 'transparent', border: '1px solid var(--neutral-500)', borderRadius: 'var(--radius-pill)',
  padding: '5px 13px', cursor: 'pointer', flex: 'none',
};
const copyBtnOk = { ...copyBtn, background: 'var(--accent-olive-500)', borderColor: 'var(--accent-olive-500)' };
const wellPre = {
  margin: 0, padding: '9px 12px 12px', fontFamily: 'var(--font-code)', fontSize: '11px', lineHeight: 1.65,
  color: 'var(--neutral-0)', whiteSpace: 'pre-wrap', wordBreak: 'break-all',
};
