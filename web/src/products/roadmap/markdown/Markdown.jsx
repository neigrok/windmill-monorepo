// A text in the roadmap's Markdown (step page, P.10), drawn from the tree `parseMarkdown` reads: each block and inline type
// it allows has its element below, and nothing else is ever drawn, nor any HTML. A web link opens apart under `SAFE_URL`; a
// link to `?step=<id>` asks `step` (`{ canOpen(id), open(id) }`) and is words where no adapter is given, the room does not
// hold the step or its id does not decode. The host sets the size and the line height through `className`: `Markdown`
// draws the text in one root, and a host that frames each block apart, as Coach's bubbles do, reads the text with
// `useMarkdownBlocks` and draws each block as a `MarkdownBlock`.

import React, { useEffect, useMemo } from 'react';
import { parseMarkdown } from './markdown.js';
import { SAFE_URL } from '../domain/roadmapRules.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import './md.css';

const STEP_LINK = '?step=';

export function Markdown({ source, className = '', step = null }) {
  const blocks = useMarkdownBlocks(source);
  return <div className={className ? `md ${className}` : 'md'}>{blocksOf(blocks, step)}</div>;
}

// One block in a root of its own, framed by the host's `className`.
export function MarkdownBlock({ block, className = '', step = null }) {
  return <div className={className ? `${className} md` : 'md'}>{BLOCKS[block.type]?.(block, step) ?? null}</div>;
}

// The text's blocks, read once for each text. Where reading throws, its lines as written in one paragraph, and the failure
// reported without them.
export function useMarkdownBlocks(source) {
  const { blocks, failure } = useMemo(() => {
    try {
      return { blocks: parseMarkdown(source), failure: null };
    } catch (thrown) {
      const lines = String(source ?? '').split('\n').flatMap((line, index) => (index === 0 ? [] : [{ type: 'break' }]).concat({ type: 'text', text: line }));
      return { blocks: [{ type: 'paragraph', inlines: lines }], failure: thrown };
    }
  }, [source]);
  useEffect(() => {
    if (failure) reportRoadmapFailure('roadmap-markdown-parse', failure);
  }, [failure]);
  return blocks;
}

const BLOCKS = {
  paragraph: (block, step) => <p>{inlinesOf(block.inlines, step)}</p>,
  heading: (block, step) => (block.level === 1 ? <h3>{inlinesOf(block.inlines, step)}</h3> : <h4>{inlinesOf(block.inlines, step)}</h4>),
  list: (block, step) => {
    const List = block.ordered ? 'ol' : 'ul';
    return (
      <List start={block.ordered && block.start !== 1 ? block.start : undefined}>
        {block.items.map((item, index) => <li key={index}>{item.map((part, at) => (
          <React.Fragment key={at}>{part.type === 'paragraph' ? inlinesOf(part.inlines, step) : BLOCKS[part.type]?.(part, step) ?? null}</React.Fragment>
        ))}</li>)}
      </List>
    );
  },
  quote: (block, step) => <blockquote>{blocksOf(block.blocks, step)}</blockquote>,
  code: (block) => <pre><code>{block.text}</code></pre>,
  rule: () => <hr />,
};

const INLINES = {
  text: (inline) => inline.text,
  strong: (inline, step) => <strong>{inlinesOf(inline.children, step)}</strong>,
  em: (inline, step) => <em>{inlinesOf(inline.children, step)}</em>,
  strike: (inline, step) => <del>{inlinesOf(inline.children, step)}</del>,
  code: (inline) => <code>{inline.text}</code>,
  break: () => <br />,
  link: (inline, step) => {
    const words = inlinesOf(inline.children, step);
    if (inline.href.startsWith(STEP_LINK)) {
      const id = stepIdOf(inline.href.slice(STEP_LINK.length));
      if (id === null || !step?.canOpen(id)) return words;
      return <button type="button" className="md-step-link" onClick={() => step.open(id)}>{words}</button>;
    }
    if (!SAFE_URL.test(inline.href)) return words;
    return <a href={inline.href} target="_blank" rel="noopener noreferrer">{words}</a>;
  },
};

function blocksOf(blocks, step) {
  return blocks.map((block, index) => <React.Fragment key={index}>{BLOCKS[block.type]?.(block, step) ?? null}</React.Fragment>);
}

function inlinesOf(inlines, step) {
  return inlines.map((inline, index) => <React.Fragment key={index}>{INLINES[inline.type]?.(inline, step) ?? null}</React.Fragment>);
}

// A step link's id as it was written, or null where its percent-escapes do not decode: such a link names no step.
function stepIdOf(escaped) {
  try {
    return decodeURIComponent(escaped);
  } catch {
    return null;
  }
}
