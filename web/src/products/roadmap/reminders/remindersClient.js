import { API_BASE } from '../../../shell/apiBase.js';
import { t } from '../i18n/settings/index.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';

export async function fetchReminders() {
  try {
    const response = await fetch(`${API_BASE}/v1/reminders`, { credentials: 'include' });
    if (!response.ok) return null;
    // { armed, enabled, timezone, slotDow, slotMinute, suppressed }
    return await response.json();
  } catch {
    return null;
  }
}

// The status the server answered, 204 once saved; 0 where the request never reached it.
export async function saveReminders(patch) {
  try {
    const response = await fetch(`${API_BASE}/v1/reminders`, {
      method: 'PATCH',
      credentials: 'include',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(patch),
    });
    return response.status;
  } catch {
    return 0;
  }
}

// This browser's IANA zone, or '' when the runtime won't name one.
export function browserTimezone() {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || '';
  } catch {
    return '';
  }
}

// null means the request is not worth sending: the server would file the row as enabled-but-never-due.
export function reminderPatch(enabled, timezone) {
  if (!enabled) return { enabled: false };
  const zone = (timezone ?? '').trim();
  if (!zone) return null;
  return { enabled: true, timezone: zone };
}

// The slot's wall-clock time in the formatting locale, read in UTC so no zone moves it.
const CLOCK = new Intl.DateTimeFormat(FORMAT_LOCALE, { hour: 'numeric', minute: '2-digit', timeZone: 'UTC' });

// slotDow is 1=Mon..7=Sun and slotMinute is minutes past local midnight; out of range falls back to the standing slot.
export function describeSchedule({ slotDow, slotMinute }) {
  const dow = Number(slotDow);
  const day = Number.isInteger(dow) && dow >= 1 && dow <= 7 ? dow : 2;
  const minutes = Number.isInteger(slotMinute) && slotMinute >= 0 && slotMinute < 1440 ? slotMinute : 540;
  return t('roadmap.reminders.schedule', { day, clock: CLOCK.format(Date.UTC(2000, 0, 1, Math.floor(minutes / 60), minutes % 60)) });
}
