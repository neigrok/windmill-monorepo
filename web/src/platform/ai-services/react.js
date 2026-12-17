import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';

// The answers and the standing ask, drawn as they change.
export function useAiServiceAnswers(aiServices) {
  return useSyncExternalStore(aiServices.subscribe, aiServices.getSnapshot);
}

// The signal for the asks a component raises: it aborts as the component unmounts, which takes its standing ask down.
export function useAskSignal() {
  const lifetime = useRef(null);

  useEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller;
    return () => controller.abort();
  }, []);

  return useCallback(() => lifetime.current?.signal ?? AbortSignal.abort(), []);
}

// Whether a room that asks as it opens holds its input: from the device copy's word until the ask is answered or not needed.
export function useOpeningAsk(aiServices, use) {
  const [held, setHeld] = useState(() => aiServices.asksAt(use) !== null);

  useEffect(() => {
    const leaving = new AbortController();
    aiServices.ask(use, { signal: leaving.signal }).then(() => {
      if (!leaving.signal.aborted) setHeld(false);
    });
    return () => leaving.abort();
  }, [aiServices, use]);

  return held;
}
