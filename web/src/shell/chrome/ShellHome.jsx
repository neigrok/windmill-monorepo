// Home is today: the date, then one row for each open room with the one thing to do there, which the room says itself.

import React, { Suspense } from 'react';
import { ErrorBoundary } from '../../design-system/index.js';
import { capitalized, dateParts } from '../../platform/i18n/index.js';
import { useToday } from '../../platform/localDay.js';
import { useSeatReplica } from '../../platform/sync/react.js';
import { useAuth } from '../auth/AuthProvider.jsx';
import { PRODUCTS } from '../products.js';
import { InstallChip } from '../pwa/InstallChip.jsx';
import { HeldRoomRow, RoomRow } from '../RoomRow.jsx';
import { t } from '../i18n/app/index.js';

function TodayHeading() {
  const today = useToday();
  const [year, month, day] = today.split('-').map(Number);
  const spelled = dateParts(new Date(year, month - 1, day), { weekday: 'long', day: 'numeric', month: 'long' });
  return <h1 className="wm-home-date">{capitalized(t('shell.home.date', { weekday: spelled.weekday, day: spelled.day, month: spelled.month }))}</h1>;
}

export function ShellHome() {
  const { status } = useAuth();
  const replica = useSeatReplica();
  // Until the shell says who is here, the browser's own copy may be about to give way to an account's, so no room speaks.
  const isSeatKnown = status !== 'loading' || replica?.state === 'bound';
  const open = PRODUCTS.filter((product) => product.shell?.status === 'open');
  return (
    <div className="wm-home">
      <TodayHeading />
      <ul className="wm-home-rooms" role="list">
        {open.map(({ id, label, switchHash, shell: { HomeRow } }) => (isSeatKnown
          ? (
            <ErrorBoundary key={id} fallback={<RoomRow href={switchHash} line={label} />}>
              <Suspense fallback={<HeldRoomRow />}><HomeRow /></Suspense>
            </ErrorBoundary>
          )
          : <HeldRoomRow key={id} />))}
      </ul>
      <InstallChip />
    </div>
  );
}

export default ShellHome;
