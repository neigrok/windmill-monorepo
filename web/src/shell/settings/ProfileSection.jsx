// Saving writes PATCH /v1/me then pulls useAuth().refresh() so the seat sees the new name. How you sign in lists the doors
// the server says open the account: the email link every account has, then each provider bound to it.

import React, { useEffect, useState } from 'react';
import { Avatar, Button, Input } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { useAuth } from '../auth/AuthProvider.jsx';
import { listSignInMethods, updateProfile } from '../auth/AccountClient.js';
import { Section, styles } from './Section.jsx';
import { reportWriteFailure } from './reportWriteFailure.js';
import { t } from '../i18n/settings/index.js';

// A door this build has no words for is left unsaid.
const doorLines = {
  email: (method) => t('shell.profile.magicLink', { email: method.email }),
  google: (method) => t('shell.profile.google', { email: method.email }),
  apple: (method) => (method.relay ? t('shell.profile.appleRelay') : t('shell.profile.apple', { email: method.email })),
};

export function ProfileSection() {
  const { user, refresh } = useAuth();
  const [name, setName] = useState(user.name ?? '');
  const [phase, setPhase] = useState('idle'); // idle | saving | saved | error
  const [error, setError] = useState(null);
  const [methods, setMethods] = useState([{ kind: 'email', email: user.email }]);

  useEffect(() => {
    let alive = true;
    listSignInMethods().then((read) => { if (alive) setMethods(read); }).catch(() => { /* the email link stands */ });
    return () => { alive = false; };
  }, []);

  const trimmed = name.trim();
  const dirty = trimmed !== (user.name ?? '').trim();
  const canSave = dirty && trimmed !== '' && phase !== 'saving';
  const displayName = user.name?.trim() || user.email;

  const save = async () => {
    if (!canSave) return;
    setPhase('saving');
    setError(null);
    try {
      await updateProfile({ name: trimmed });
      await refresh();
      track('profile_save', { outcome: 'saved' });
      setPhase('saved');
    } catch (err) {
      const refused = err?.code === 'invalid';
      track('profile_save', { outcome: refused ? 'refused' : 'failed' });
      reportWriteFailure('account-profile-save', err);
      setPhase('error');
      setError(refused ? t('shell.profile.nameRefused') : t('shell.profile.saveFailed'));
    }
  };

  return (
    <Section title={t('shell.profile.title')}>
      <div style={identity}>
        <Avatar name={displayName} size={48} />
        <div style={{ flex: 1, minWidth: 0 }}>
          <p style={styles.fieldLabel}>{t('shell.profile.name')}</p>
          <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
            <div style={{ flex: 1 }}>
              <Input
                value={name}
                placeholder={t('shell.profile.namePlaceholder')}
                onChange={(e) => { setName(e.target.value); if (phase !== 'idle') { setPhase('idle'); setError(null); } }}
              />
            </div>
            <Button variant="secondary" size="sm" disabled={!canSave} onClick={save}>
              {phase === 'saving' ? t('shell.profile.saving') : t('shell.profile.save')}
            </Button>
          </div>
          {phase === 'saved' && <p style={{ ...styles.metaText, color: 'var(--accent-olive-600)' }}>{t('shell.profile.saved')}</p>}
          {phase === 'error' && <p style={{ ...styles.metaText, color: 'var(--color-danger)' }}>{error}</p>}
        </div>
      </div>

      <div style={block}>
        <p style={styles.fieldLabel}>{t('shell.profile.email')}</p>
        <p style={styles.readonly}>{user.email}</p>
      </div>

      <div style={block}>
        <p style={styles.fieldLabel}>{t('shell.profile.signInMethod')}</p>
        <p style={styles.readonly}>
          {methods.filter((method) => doorLines[method.kind]).map((method, index) => (
            <span key={index} style={door}>{doorLines[method.kind](method)}</span>
          ))}
        </p>
      </div>
    </Section>
  );
}

export default ProfileSection;

const identity = { display: 'flex', gap: 14, alignItems: 'flex-start' };
const block = { marginTop: 14 };
const door = { display: 'block' };
