// How a conversation on screen follows its newest words, one way in every product's Coach.

import { useLayoutEffect, useRef } from 'react';

const AT_END = 1;
const NEAR_END = 44;

// Whether the reader is at the end, where new words are followed, or has scrolled back to read, where only they move the page.
export class ReaderPlace {
  #follows = true;
  #top = 0;

  get follows() { return this.#follows; }

  scrolled({ scrollTop, scrollHeight, clientHeight }) {
    const gap = scrollHeight - clientHeight - scrollTop;
    const headsBack = scrollTop < this.#top;
    this.#top = scrollTop;

    if (gap <= AT_END) this.#follows = true;
    else if (headsBack) this.#follows = false;
    else if (gap <= NEAR_END) this.#follows = true;
  }
}

// `findScroller` finds what scrolls the conversation. A conversation opened, or a question just asked, starts at the end.
export function useFollowEnd(findScroller, { conversation, asked }, changes) {
  const place = useRef(null);

  useLayoutEffect(() => {
    const scroller = findScroller();
    if (!scroller) return undefined;

    const reader = new ReaderPlace();
    const onScroll = () => reader.scrolled(scroller);
    place.current = reader;
    scroller.addEventListener('scroll', onScroll, { passive: true });
    return () => scroller.removeEventListener('scroll', onScroll);
  }, [conversation, asked]);

  useLayoutEffect(() => {
    const scroller = findScroller();
    if (scroller && place.current?.follows) scroller.scrollTop = scroller.scrollHeight;
  }, [conversation, asked, ...changes]);
}
