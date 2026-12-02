// Account: who you are here and how you sign in. Signed in, the name (one explicit Save, "Saved" in the row), the email, the
// doors the server says open the account, Appearance, the plan and the sessions; signed out, the way to sign in and
// Appearance, which is the device's and works either way.

import React, { useEffect, useId, useState } from 'react';
import { Button, Input, SegmentedControl } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { useAuth } from '../auth/AuthProvider.jsx';
import { listSignInMethods, updateProfile } from '../auth/AccountClient.js';
import { useSignInDoor } from '../auth/SignInDoor.jsx';
import { useAppearance } from '../useAppearance.js';
import { PlanRows } from './Plan.jsx';
import { SessionRows } from './Sessions.jsx';
import { Group, Note, Row, Section, Value } from './Section.jsx';
import { writeFailure } from './writeFailure.js';
import { t } from '../i18n/settings/index.js';

// A door this build has no words for is left unsaid.
const DOORS = {
  email: t('shell.profile.emailLink'),
  google: t('shell.profile.google'),
  apple: t('shell.profile.apple'),
};

const APPEARANCES = [
  { value: 'light', label: t('shell.appearance.light'), icon: 'sun' },
  { value: 'dark', label: t('shell.appearance.dark'), icon: 'moon' },
  { value: 'system', label: t('shell.appearance.system'), icon: 'monitor' },
];

export function AccountSection({ seat }) {
  const signedIn = seat === 'signed-in';
  return (
    <Section id="account" title={t('shell.account.label')}
      purpose={signedIn ? t('shell.settings.accountPurpose') : t('shell.settings.accountPurposeSignedOut')}>
      <Group>
        {signedIn ? <>
          <NameRow />
          <EmailRows />
          <AppearanceRow />
          <PlanRows />
          <SessionRows />
        </> : <>
          <SignInRow seat={seat} />
          <AppearanceRow />
        </>}
      </Group>
    </Section>
  );
}

export default AccountSection;

// PATCH /v1/me, then the seat reads the account again so the head shows the new name.
function NameRow() {
  const { user, refresh } = useAuth();
  const field = useId();
  const [name, setName] = useState(user.name ?? '');
  const [phase, setPhase] = useState('idle'); // idle | saving | saved | refused | lapsed | failed
  const trimmed = name.trim();
  const canSave = trimmed !== (user.name ?? '').trim() && trimmed !== '' && phase !== 'saving';

  const save = async () => {
    if (!canSave) return;
    setPhase('saving');
    try {
      await updateProfile({ name: trimmed });
      await refresh();
      track('profile_save', { outcome: 'saved' });
      setPhase('saved');
    } catch (error) {
      const outcome = error?.code === 'invalid' ? 'refused' : writeFailure('account-profile-save', error?.status);
      track('profile_save', { outcome });
      setPhase(outcome);
    }
  };

  const note = {
    saved: <Note tone="saved">{t('shell.profile.saved')}</Note>,
    refused: <Note tone="failed">{t('shell.profile.nameRefused')}</Note>,
    lapsed: <Note tone="failed">{t('shell.settings.lapsed')}</Note>,
    failed: <Note tone="failed">{t('shell.profile.saveFailed')}</Note>,
  }[phase] ?? null;

  return (
    <Row label={<label htmlFor={field}>{t('shell.profile.name')}</label>} note={note} control={<>
      <span className="wm-settings-name-field">
        <Input id={field} value={name} placeholder={t('shell.profile.namePlaceholder')}
          onChange={(event) => { setName(event.target.value); if (phase !== 'saving') setPhase('idle'); }} />
      </span>
      <Button variant="secondary" size="sm" held={!canSave} onClick={save}>
        {phase === 'saving' ? t('shell.profile.saving') : t('shell.profile.save')}
      </Button>
    </>} />
  );
}

// The email, then every door the server reports the account holds: its email link always, then each provider bound to it.
function EmailRows() {
  const { user } = useAuth();
  const [methods, setMethods] = useState([{ kind: 'email' }]);
  useEffect(() => {
    let alive = true;
    listSignInMethods().then((read) => { if (alive) setMethods(read); }).catch(() => { /* the email link stands */ });
    return () => { alive = false; };
  }, []);
  const doors = methods.map((method) => DOORS[method.kind]).filter(Boolean);
  return <>
    <Row label={t('shell.profile.email')} control={<Value>{user.email}</Value>} />
    <Row label={t('shell.profile.signInMethod')} control={<Value>{doors.join(' · ')}</Value>} />
  </>;
}

// The device's look, the same store the account menu's control writes.
function AppearanceRow() {
  const { choice, set } = useAppearance();
  const label = useId();
  const choose = (next) => {
    if (next === choice) return;
    set(next);
    track('settings_appearance', { choice: next });
  };
  return <Row label={t('shell.appearance.label')} labelId={label}
    control={<SegmentedControl labelledBy={label} options={APPEARANCES} value={choice} onChange={choose} />} />;
}

// Signed out, the door opens here and returns to this page. Over the browser's own copy the products' sections run without an
// account; over any other, a lapsed session's, signing in is what brings the rest of the page.
function SignInRow({ seat }) {
  const openSignInDoor = useSignInDoor();
  return <Row label={t('shell.auth.signIn')}
    description={seat === 'browsers-own' ? t('shell.settings.signInLine') : t('shell.settings.signInRestLine')}
    control={<Button variant="secondary" size="sm" onClick={openSignInDoor}>{t('shell.auth.signIn')}</Button>} />;
}
