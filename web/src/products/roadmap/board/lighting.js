// The step a pointer or the keyboard stands on lights the steps around it on the Board: what it needs first and what comes
// right after it. The lights stand outside React's tree of cards, and each card reads only its own, so moving from step to
// step draws again only the cards whose light changed.

import { createContext, useContext, useSyncExternalStore } from 'react';

const UNLIT = new Map();

export class Lighting {
  #board;
  #pointed = null;
  #focused = null;
  #at = null;
  #lights = UNLIT;
  #listeners = new Set();

  constructor(board) {
    this.#board = board;
  }

  // The latest of the two hands lights the Board, and one that lets go leaves it to the other.
  point(id) {
    if (id === this.#pointed) return;
    this.#pointed = id;
    this.#light(id ?? this.#focused);
  }

  focus(id) {
    if (id === this.#focused) return;
    this.#focused = id;
    this.#light(id ?? this.#pointed);
  }

  // A step that left its column is no longer under the hand that stood on it there.
  follow(board) {
    const previous = this.#board;
    const standing = (id) => (id !== null && board.columnOf(id) === previous.columnOf(id) ? id : null);
    this.#board = board;
    this.#pointed = standing(this.#pointed);
    this.#focused = standing(this.#focused);
    this.#light(standing(this.#at));
  }

  // 'here' for the step stood on, 'needed' or 'after' for one around it, null for every other.
  lightOf(id) {
    return this.#lights.get(id) ?? null;
  }

  subscribe = (listener) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  #light(id) {
    this.#at = id;
    if (id === null) {
      this.#lights = UNLIT;
    } else {
      const { needed, after } = this.#board.around(id);
      this.#lights = new Map([...after.map((step) => [step, 'after']), ...needed.map((step) => [step, 'needed']), [id, 'here']]);
    }
    for (const listener of this.#listeners) listener();
  }
}

// The Board's lights, none where nothing lights: on a phone, and under a proposal's Preview.
export const Lights = createContext(null);

const unlit = () => null;
const neverChanges = () => unlit;

export function useLight(id) {
  const lights = useContext(Lights);
  return useSyncExternalStore(lights?.subscribe ?? neverChanges, () => lights?.lightOf(id) ?? null, unlit);
}
