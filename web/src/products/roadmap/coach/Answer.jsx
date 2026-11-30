// A Coach answer's words, rendered from the Markdown the prompt asks for (board 07.1): each paragraph or list a bubble of
// its own, with bold, emphasis, code and links. A link to `?step=<id>` is a step of the conversation's roadmap and opens it
// in the room in place; any other address is a web link under the room's own rule for one, and words where it breaks it.

import React from 'react';
import { SAFE_URL } from '../domain/roadmapRules.js';

const STEP_LINK = '?step=';
const INLINE = /\[([^\]\n]+)\]\(([^)\s]+)\)|\*\*([^*\n]+)\*\*|`([^`\n]+)`|\*([^*\n]+)\*|\b_([^_\n]+)_\b/g;
const BULLET = /^\s*[-*]\s+/;
const NUMBER = /^\s*\d+[.)]\s+/;
const HEADING = /^#{1,6}\s+/;

// The answer as blocks: `{ list: null | 'bullets' | 'numbers', lines }`, a heading a paragraph of its own in bold.
export function answerBlocks(text) {
  return text.split(/\n\s*\n/).flatMap((paragraph) => {
    const blocks = [];
    for (const line of paragraph.split('\n').filter((each) => each.trim() !== '')) {
      const heading = HEADING.test(line);
      const list = heading ? null : BULLET.test(line) ? 'bullets' : NUMBER.test(line) ? 'numbers' : null;
      const words = heading ? `**${line.replace(HEADING, '').replace(/\*\*/g, '')}**` : line.replace(list === 'bullets' ? BULLET : NUMBER, '');
      const last = blocks.at(-1);
      if (last && last.list === list && !heading && !last.heading) last.lines.push(words);
      else blocks.push({ list, heading, lines: [words] });
    }
    return blocks;
  });
}

// A step link's id as it was written, or null where its percent-escapes do not decode: such a link names no step.
function stepIdOf(escaped) {
  try { return decodeURIComponent(escaped); }
  catch { return null; }
}

// One line's words as nodes. `step` answers a step link: `canOpen(id)` whether the room holds the step, `open(id)` opens it.
function inline(text, step, path = '') {
  const nodes = [];
  let from = 0;
  for (const match of text.matchAll(INLINE)) {
    const [whole, label, address, strong, code, starred, underlined] = match;
    if (match.index > from) nodes.push(text.slice(from, match.index));
    const key = `${path}${match.index}`;
    if (label !== undefined && address.startsWith(STEP_LINK)) {
      const id = stepIdOf(address.slice(STEP_LINK.length));
      nodes.push(id !== null && step.canOpen(id)
        ? <button key={key} type="button" className="st-coach-step-link" onClick={() => step.open(id)}>{label}</button>
        : <span key={key}>{label}</span>);
    } else if (label !== undefined) {
      nodes.push(SAFE_URL.test(address)
        ? <a key={key} className="st-coach-web-link" href={address} target="_blank" rel="noopener noreferrer">{label}</a>
        : <span key={key}>{label}</span>);
    } else if (strong !== undefined) nodes.push(<strong key={key}>{inline(strong, step, `${key}.`)}</strong>);
    else if (code !== undefined) nodes.push(<code key={key}>{code}</code>);
    else nodes.push(<em key={key}>{inline(starred ?? underlined, step, `${key}.`)}</em>);
    from = match.index + whole.length;
  }
  if (from < text.length) nodes.push(text.slice(from));
  return nodes;
}

export function Answer({ text, step }) {
  return answerBlocks(text).map((block, index) => {
    if (block.list === null) {
      return (
        <p key={index} className="st-coach-bubble st-coach-bubble--coach">
          {block.lines.map((line, at) => <React.Fragment key={at}>{at > 0 && <br />}{inline(line, step)}</React.Fragment>)}
        </p>
      );
    }
    const List = block.list === 'numbers' ? 'ol' : 'ul';
    return (
      <List key={index} className="st-coach-bubble st-coach-bubble--coach st-coach-bubble--list">
        {block.lines.map((line, at) => <li key={at}>{inline(line, step)}</li>)}
      </List>
    );
  });
}
