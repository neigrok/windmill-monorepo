import React from 'react';
import { ChevronRight } from 'lucide-react';
import './device-line.css';

// The line that tells a person their work is kept only on this device, and opens sign-in.
export function DeviceLine({ text, onSignIn }) {
  return (
    <button type="button" className="board-device-line" onClick={onSignIn}>
      <span>{text}</span>
      <ChevronRight size={16} aria-hidden="true" />
    </button>
  );
}
