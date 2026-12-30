// A trial: the drive of a workout's card, against cards that tell strangers too much or nothing.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { APP, phone, PROBE, sdk } from './phone.mjs';

const CARD = 'app/src/main/kotlin/works/windmill/app/outside/WorkoutNotification.kt';
const PUBLIC = '.setPublicVersion(clocked(card, card.routine).build())';
const run = (command, args) => {
  const ended = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 1 << 28, timeout: 1_500_000 });
  return { code: ended.status, text: `${ended.stdout}\n${ended.stderr}` };
};

// The probe over the one before it, and in its own words why not.
const install = (label) => {
  const { code, text } = run(join(sdk, 'platform-tools/adb'), ['install', '-r', PROBE]);
  if (code === 0) return;

  console.log(`==    ${label} is not installed: ${text.trim().replaceAll('\n', ' ').slice(0, 600)}`);
  console.log(`==    room on the phone: ${phone('df -k /data | tail -1')}`);
  phone(`pm uninstall ${APP} || true`);
};
const drive = (label) => {
  install(label);
  const { code, text } = run('node', ['drive/outside.mjs', '--built', '--abi', 'x86_64']);
  const lines = text.split('\n');
  console.log(`== ${label}: ${code === 0 ? 'green' : `red ${code}`}, ${lines.filter((line) => line.startsWith('  ok ')).length} ok`);
  const said = lines.filter((line) => / FAIL |Error|Failure|adb/.test(line));
  for (const line of said.slice(0, 8)) console.log(`==    ${line.trim().slice(0, 420)}`);
};
const built = () => run('./gradlew', ['-q', ':app:assembleProbe', '-Pwindmill.abis=x86_64', '-Pwindmill.sentryDsn=http://probe@127.0.0.1:8971/1']);

const right = readFileSync(CARD, 'utf8');
const mistakes = {
  'as it is, built once more': `${right}\n// A line that changes nothing.\n`,
  'strangers read the set': right.replace(PUBLIC, '.setPublicVersion(clocked(card, card.title).setContentText(card.text).build())'),
  'strangers are given its button': right.replace(PUBLIC, '.setPublicVersion(clocked(card, card.routine).addAction(Design.drawable.add, context.getString(Gym.string.log_set), OutsideReceiver.swiped(context, card)).build())'),
  'the card is for everyone': right.replace('NotificationCompat.VISIBILITY_PRIVATE', 'NotificationCompat.VISIBILITY_PUBLIC'),
  'strangers read nothing at all': right.replace('NotificationCompat.VISIBILITY_PRIVATE', 'NotificationCompat.VISIBILITY_SECRET'),
  'the card has no public face': right.replace(PUBLIC, ''),
};
drive('as it is');
for (const [label, wrong] of Object.entries(mistakes)) {
  if (wrong === right) throw new Error(`${label}: its place is gone`);

  writeFileSync(CARD, wrong);
  const { code, text } = built();
  if (code === 0) drive(label);
  else console.log(`== ${label}: red, it does not build: ${text.slice(-500)}`);
}
writeFileSync(CARD, right);
