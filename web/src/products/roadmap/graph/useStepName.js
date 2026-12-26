import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { COMPOSER } from '../copy.js';

// The name of the step a panel stands for, and when the person lets go of that panel. The name is a field at all times, so
// nothing in the panel moves as the field is left, and the press that leaves it lands where it was aimed. The field shows
// the step's name until the person types; what they typed is saved as they leave it or as the panel is taken away, and Escape
// gives it up. They let go of the panel as the focus leaves the whole of it, once the step has a name. The panel can hold
// the focus itself: Safari gives a button none when it is pressed.
export function useStepName({ node, onRename, onLeave }) {
  const fieldRef = useRef(null);
  const panelRef = useRef(null);

  // The step's name, and one just saved before the step carries it.
  const [name, setName] = useState(node.label);
  useEffect(() => { setName(node.label); }, [node.label]);

  // What the person typed and has not saved, null where there is nothing: at hand at once, and drawn.
  const typedRef = useRef(null);
  const [typed, setTyped] = useState(null);
  const type = (text) => {
    typedRef.current = text;
    setTyped(text);
  };
  const shown = typed ?? name;

  // Answers whether the step has a name; a name refused stays in the field.
  const saveName = () => {
    const given = typedRef.current?.trim() ?? '';
    if (given === '' || given === name) {
      type(null);
      return name !== '';
    }
    if (onRename(node.id, given) === null) return false;
    setName(given);
    type(null);
    return true;
  };

  // A finger's tap on the canvas takes the panel away before the field is left.
  const saveNameRef = useRef(null);
  saveNameRef.current = saveName;
  useEffect(() => () => { saveNameRef.current(); }, []);

  // Before the panel is first drawn, so the first letter typed at the sight of the field is the field's. The panel still stands
  // off the room's edge then, and a focus that scrolled to it would move the canvas.
  useLayoutEffect(() => { (node.label ? panelRef : fieldRef).current.focus({ preventScroll: true }); }, []);

  useLayoutEffect(() => {
    const field = fieldRef.current;
    field.style.height = 'auto';
    field.style.height = `${field.scrollHeight + field.offsetHeight - field.clientHeight}px`;
  });

  return {
    field: {
      ref: fieldRef,
      className: 'st-step-name',
      rows: 1,
      value: shown,
      placeholder: COMPOSER.namePlaceholder,
      onChange: (event) => type(event.target.value.replace(/\s*\n\s*/g, ' ')),
      onKeyDown: (event) => {
        event.stopPropagation(); // typing never reaches the ⌘Z / ⌫ / Esc shortcuts
        if (event.key !== 'Enter' && event.key !== 'Escape') return;
        event.preventDefault();
        if (event.key === 'Escape') type(null);
        event.currentTarget.blur();
      },
    },
    panel: {
      ref: panelRef,
      className: 'st-step-panel',
      tabIndex: -1,
      onBlur: (event) => {
        const named = saveName();
        if (named && !event.currentTarget.contains(event.relatedTarget)) onLeave();
      },
    },
  };
}
