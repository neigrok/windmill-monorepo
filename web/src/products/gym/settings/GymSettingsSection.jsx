import React, { useEffect, useId, useRef, useState } from 'react';
import { SegmentedControl, Select, Switch } from '../../../design-system/index.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { useSyncReplica } from '../../../platform/sync/react.js';
import { Group, Note, Row, Section, Value, useSettingsSeat } from '../../../shell/settings/Section.jsx';
import { Preferences, PreferencesValue, restSettings } from '../domain/preferences.js';
import { TrainingLog } from '../domain/trainingReads.js';
import { WorkoutRack } from '../domain/workoutRack.js';
import { failureReason } from '../errors.js';
import { useGymApi } from '../gymRuntime.js';
import { t } from '../i18n/settings/index.js';
import { clockOf } from '../log.js';
import { NOTES_TITLE } from '../notes/notes.js';
import { LB, spellWeightsIn, UNITS, unitSymbol } from '../units.js';
import { useDomainRead } from '../useDomainRead.js';

// Off, then the routine editor's rests (iOS MovementForm.rests), so the default is never a rest a routine cannot show; a
// stored rest outside them, which only another door writes, is offered where it falls.
const RESTS = Object.freeze([30, 60, 90, 120, 150, 180, 240, 300]);
const OFF = 'off';
const SAVED = 'saved';
const SAVED_FOR_MS = 1600;

// Notes in the gym's room, by the /app path the room stands on and the hash it reads its place from.
const NOTES = '/app/gym#/gym/notes';

// Gym's section of Settings (WD10), on the copy of the seat the tab draws: the account's signed in, the browser's own
// signed out. It draws nothing until that copy is ready, so a bound replica's first pull never shows a fresh copy's
// settings as the account's. Each setting applies as it is chosen and writes the copy at once; its row says Saved for a
// beat, or why it did not save until the next change. Notes is the account's, so it is drawn signed in only.
export function GymSettingsSection({ id, title }) {
  const api = useGymApi();
  const read = useDomainRead(settingsOf);
  const seat = useSyncReplica();
  const signedIn = useSettingsSeat() === 'signed-in';
  const ids = useId();
  // A setting's value as the person chose it, drawn while its write is in flight; then the copy's.
  const [chosen, setChosen] = useState({});
  // Under a setting's row: `saved` for its beat, or the sentence its failed write left.
  const [said, setSaid] = useState({});
  const beats = useRef({});
  const binding = useRef(seat?.binding);
  binding.current = seat?.binding;
  useEffect(() => () => Object.values(beats.current).forEach(clearTimeout), []);
  // Another seat's section starts with nothing chosen and nothing said.
  useEffect(() => { setChosen({}); setSaid({}); }, [seat?.binding]);
  const stored = api?.ready ? read.data : null;
  const units = chosen.units ?? stored?.units;
  useEffect(() => { if (units) spellWeightsIn(units); }, [units]);
  if (!stored) return null;
  const shown = { ...stored, ...chosen };

  // One change, said only on the replica it was made on, whose binding a sign-in or a sign-out meanwhile changes, drawing
  // another seat's section. A refusal says its own sentence; any other failure, the gym's reason. Units draws no Saved. beat.
  const change = async (setting, value, save) => {
    const madeOn = binding.current;
    clearTimeout(beats.current[setting]);
    setChosen((held) => ({ ...held, [setting]: value }));
    setSaid((held) => ({ ...held, [setting]: null }));
    const line = await save().then(() => SAVED, (error) => error?.sentence ?? t('gym.settings.notSaved', { reason: failureReason(error) }));
    setChosen((held) => (held[setting] === value ? without(held, setting) : held));
    if (binding.current !== madeOn) return;
    if (line !== SAVED) {
      setSaid((held) => ({ ...held, [setting]: line }));
      return;
    }
    if (setting === 'units') return;
    setSaid((held) => ({ ...held, [setting]: SAVED }));
    beats.current[setting] = setTimeout(() => setSaid((held) => (held[setting] === SAVED ? { ...held, [setting]: null } : held)), SAVED_FOR_MS);
  };
  const noteOf = (setting) => {
    const line = said[setting];
    if (line === SAVED) return <Note tone="saved">{t('gym.settings.saved')}</Note>;
    return line ? <Note tone="failed">{line}</Note> : null;
  };

  return (
    <Section id={id} title={title} purpose={t('gym.settings.purpose')}>
      <Group>
        <Row label={t('gym.settings.units')} note={noteOf('units')}
          description={shown.units === LB ? t('gym.settings.typedInKg') : null}
          control={<SegmentedControl label={t('gym.settings.unitsLabel')} value={shown.units}
            options={UNITS.map((unit) => ({ value: unit, label: unitSymbol(unit) }))}
            onChange={(unit) => { if (unit !== shown.units) change('units', unit, () => api.savePreferences({ units: unit })); }} />} />

        <Row label={t('gym.settings.restDefault')} labelId={`${ids}-rest`} note={noteOf('restSeconds')}
          description={stored.workout === null ? t('gym.settings.restDefaultMeta') : t('gym.settings.restDefaultFollowed', { workout: stored.workout })}
          control={<Select compact labelledBy={`${ids}-rest`} value={shown.restSeconds === null ? OFF : String(shown.restSeconds)}
            options={restChoices(shown.restSeconds)}
            onChange={(value) => {
              const restSeconds = value === OFF ? null : Number(value);
              change('restSeconds', restSeconds, () => api.saveRestSetting({ restSeconds }));
            }} />} />

        <Row label={t('gym.settings.restSound')} labelId={`${ids}-sound`} note={noteOf('restSound')}
          description={t('gym.settings.restSoundMeta')}
          control={<Switch labelledBy={`${ids}-sound`} checked={shown.restSound}
            onChange={(restSound) => change('restSound', restSound, () => api.saveRestSetting({ restSound }))} />} />

        {signedIn && <Row as="a" href={NOTES} label={NOTES_TITLE} description={t('gym.settings.notesLine')} control={<Value chevron="right">{t('gym.settings.open')}</Value>} />}
      </Group>
    </Section>
  );
}

export default GymSettingsSection;

// What the section draws from the copy it runs on: the units, the rest settings, and the open workout a new default
// reaches (WD10.6), named as its room names it: one with a movement on Default, which has no rest of its own in the plan or
// is out of it; null while no such workout is open.
function settingsOf(read) {
  const preferences = read.repository(Preferences).find(new Id('prefs', Preferences), 'drawn') ?? new PreferencesValue();
  const rest = restSettings(read);
  const open = new TrainingLog(read).open;
  const rack = open === null ? null : WorkoutRack.of(read, open.id);
  const followsDefault = rack !== null && rack.settled().order.some((movement) => (rack.entry(movement)?.restSeconds ?? null) === null);
  return { units: preferences.units, restSeconds: rest.seconds, restSound: rest.sound,
    workout: followsDefault ? open.name ?? t('gym.workout.untitled') : null };
}

function restChoices(stored) {
  const rests = stored === null || RESTS.includes(stored) ? RESTS : [...RESTS, stored].sort((left, right) => left - right);
  return [{ value: OFF, label: t('gym.settings.restOff') }, ...rests.map((seconds) => ({ value: String(seconds), label: clockOf(seconds * 1000) }))];
}

function without(held, setting) {
  const { [setting]: dropped, ...rest } = held;
  return rest;
}
