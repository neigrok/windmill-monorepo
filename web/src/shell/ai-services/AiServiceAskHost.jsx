import React, { Suspense, lazy, useSyncExternalStore } from 'react';
import { aiServicesOf } from '../../platform/ai-services/aiServices.js';
import { API_BASE } from '../apiBase.js';

const AiServiceAsk = lazy(() => import('./AiServiceAsk.jsx').then((module) => ({ default: module.AiServiceAsk })));

// The ask a use raised before Coach, Talk or Echoes uses an AI service, over whichever page raised it: one at a time, the
// dialog's code and copy loaded when the first one stands. The shell mounts it once beside its pages, over the page's one
// store; a test host hands it the store it plays.
export function AiServiceAskHost({ services = aiServicesOf(API_BASE) }) {
  const { asking } = useSyncExternalStore(services.subscribe, services.getSnapshot, services.getSnapshot);
  if (asking === null) return null;

  return (
    <Suspense fallback={null}>
      <AiServiceAsk key={asking.feature} ask={asking} onAnswer={(choice) => services.answer(choice)} />
    </Suspense>
  );
}
