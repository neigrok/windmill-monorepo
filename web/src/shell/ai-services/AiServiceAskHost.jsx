import React, { Suspense, lazy } from 'react';
import { pageAiServices } from '../../platform/ai-services/aiServices.js';
import { useAiServiceAnswers } from '../../platform/ai-services/react.js';
import { API_BASE } from '../apiBase.js';

const AiServiceAsk = lazy(() => import('./AiServiceAsk.jsx').then((module) => ({ default: module.AiServiceAsk })));

// The standing ask over whichever page raised it, mounted once beside the shell's pages; its code loads with the first ask.
export function AiServiceAskHost({ aiServices = pageAiServices(API_BASE) }) {
  const { asking } = useAiServiceAnswers(aiServices);
  if (asking === null) return null;

  return (
    <Suspense fallback={null}>
      <AiServiceAsk key={asking.feature} ask={asking} onAnswer={(choice) => aiServices.answer(choice)} />
    </Suspense>
  );
}
