// The parts every settings section is built from, the shell's and each product's alike: a section (its title, one line of
// purpose, then its groups), a framed group of rows, a row (label and purpose left, its control right or, where the two
// cannot share a line, under them, an inset hairline under all but the last), and the small controls a row holds. Every outcome a row reports stands in the row, in view:
// the page has no toast. Styled by settings.css.

import React from 'react';
import { Check, ChevronDown, ChevronRight, ChevronUp, ExternalLink as ExternalGlyph, Plus } from 'lucide-react';
import { useAuth } from '../auth/AuthProvider.jsx';
import { useSeatReplica } from '../../platform/sync/react.js';
import './settings.css';

// `loading` until the shell settles who is here; `signed-in`, an account it has settled; `browsers-own`, nobody signed in
// over the browser's own copy, the anon replica; `signed-out`, nobody signed in over any other copy or none yet, as a lapsed
// session's, whose copy is still the account's and is drawn nowhere on the page.
export function useSettingsSeat() {
  const { user, status } = useAuth();
  const replica = useSeatReplica();
  if (status === 'loading') return 'loading';
  if (status === 'signed-in' && user) return 'signed-in';
  return replica?.state === 'anon' ? 'browsers-own' : 'signed-out';
}

// A section is its anchor (`id`, which the rail and an address such as /app/settings#roadmap name), its title and purpose,
// then what it holds: one Group, or several with a GroupLabel above each.
export function Section({ id, title, purpose, children }) {
  return (
    <section id={id} className="wm-settings-section" aria-labelledby={`${id}-title`}>
      <header className="wm-settings-section-head">
        <h2 id={`${id}-title`} tabIndex={-1}>{title}</h2>
        {purpose && <p>{purpose}</p>}
      </header>
      {children}
    </section>
  );
}

// A group whose rows are items of one kind (`list`) is a list, each row in its own item.
export function Group({ list = false, children }) {
  if (list) return <ul className="wm-settings-group">{children}</ul>;
  return <div className="wm-settings-group">{children}</div>;
}

// `id` names a group an address or another control points at.
export function GroupLabel({ id, label, count = null }) {
  return (
    <h3 id={id} className="wm-settings-group-label">
      <span>{label}</span>
      {count != null && <span className="wm-settings-count">{count}</span>}
    </h3>
  );
}

// A row whose label names what it sets, with one line of purpose (`description`), an outcome line (`note`) and its
// `control` on the right. `mark` is a Lucide glyph in a tile, only where it identifies a thing: a device, a tool, a key.
// With `href` the whole row is a link; with `onClick` and `expanded` it is a disclosure that opens rows under it.
// `labelId` names the label for a control the row labels. `wideDescription` is for a description that is a sentence rather
// than a line, as Plan's: on a phone it takes the row's full width under the label and the control.
export function Row({ label, labelId, description = null, note = null, control = null, mark: Mark = null, href = null, onClick = null, expanded, wideDescription = false }) {
  const Frame = href ? 'a' : onClick ? 'button' : 'div';
  // A pressed row holds phrasing content alone; a still one may hold a list in its description.
  const Block = Frame === 'div' ? 'div' : 'span';
  const className = ['wm-settings-row', Frame !== 'div' && 'is-pressable', wideDescription && 'has-wide-description'].filter(Boolean).join(' ');
  return (
    <Frame className={className}
      {...(Frame === 'button' ? { type: 'button', 'aria-expanded': expanded, onClick } : {})}
      {...(Frame === 'a' ? { href } : {})}>
      {Mark && <span className="wm-settings-mark" aria-hidden="true"><Mark size={16} /></span>}
      <Block className="wm-settings-row-text">
        <span className="wm-settings-label" id={labelId}>{label}</span>
        {description && <Block className="wm-settings-description">{description}</Block>}
        {note}
      </Block>
      {control && <span className="wm-settings-control">{control}</span>}
    </Frame>
  );
}

// What a row reads as its value, with the chevron that says what pressing the row does: `right` goes somewhere, `down`
// opens rows under it, `up` closes them.
const CHEVRONS = { right: ChevronRight, down: ChevronDown, up: ChevronUp };

export function Value({ children, chevron = null }) {
  const Chevron = CHEVRONS[chevron];
  return (
    <span className="wm-settings-value">
      {children}
      {Chevron && <Chevron size={16} aria-hidden="true" />}
    </span>
  );
}

// A row's outcome, in the row and spoken politely: `saved` with its check, or `failed` with the reason.
export function Note({ tone, children }) {
  return (
    <span className={`wm-settings-note is-${tone}`} role="status">
      {tone === 'saved' && <Check size={14} aria-hidden="true" />}
      {children}
    </span>
  );
}

// A fact a row states rather than a control it offers: an olive dot and its words.
export function Fact({ children }) {
  return <span className="wm-settings-fact"><span className="wm-settings-dot" aria-hidden="true" />{children}</span>;
}

export function Tag({ tone = 'quiet', children }) {
  return <span className={`wm-settings-tag is-${tone}`}>{children}</span>;
}

// The row a group grows by, in link ink: a destination with `href`, or with `onClick` a form that opens in its place, which
// takes the focus back with `autoFocus` as it returns.
export function AddRow({ label, href = null, onClick = null, expanded, autoFocus = false }) {
  const glyph = <Plus size={16} aria-hidden="true" />;
  if (href) return <a className="wm-settings-add" href={href}>{glyph}{label}</a>;
  return <button type="button" className="wm-settings-add" aria-expanded={expanded} autoFocus={autoFocus} onClick={onClick}>{glyph}{label}</button>;
}

export function ExternalLink({ href, onClick, children }) {
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" onClick={onClick} className="wm-settings-link">
      <span>{children}</span>
      <ExternalGlyph size={14} aria-hidden="true" />
    </a>
  );
}

export function RetryButton({ onClick, children }) {
  return <button type="button" className="wm-settings-link" onClick={onClick}>{children}</button>;
}
