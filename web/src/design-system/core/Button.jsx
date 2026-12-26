import React from 'react';

// `href` draws the same button as an anchor — a destination that looks like the action it is — and
// `full` gives it the width of its column, for the one button a narrow screen puts under the thumb.
// `ariaBusy` is for the button that stays tappable while the request it fired is in the air. `held` is a button that
// waits on something its form says, such as a bound: it keeps its focus and its look at 45%, and a press does nothing.
// Each size carries its own type, so it measures what the library draws wherever it sits, 36, 46 and 55 px: its line,
// the padding around it and the 1 px border, which the library draws inside the padding.
export function Button({
  children,
  variant = 'primary',
  size = 'md',
  icon = null,
  disabled = false,
  onClick,
  type = 'button',
  href = null,
  full = false,
  ariaLabel = null,
  ariaBusy = false,
  held = false,
  describedBy = null,
}) {
  const sizes = {
    sm: { padding: '7px 14px', fontSize: 'var(--text-sm)', lineHeight: 'var(--leading-sm)', gap: '6px' },
    md: { padding: '10px 20px', fontSize: 'var(--text-base)', lineHeight: 'var(--leading-base)', gap: '8px' },
    lg: { padding: '13px 26px', fontSize: 'var(--text-lg)', lineHeight: 'var(--leading-lg)', gap: '10px' },
  };
  const variants = {
    primary: {
      background: 'var(--color-brand)',
      color: 'var(--text-on-accent)',
      border: '1px solid transparent',
      hoverBg: 'var(--color-brand-hover)',
      activeBg: 'var(--color-brand-active)',
      shadow: 'var(--shadow-sm)',
    },
    secondary: {
      background: 'var(--surface-card)',
      color: 'var(--text-primary)',
      border: '1px solid var(--border-default)',
      hoverBg: 'var(--surface-hover)',
      activeBg: 'var(--neutral-200)',
      shadow: 'var(--shadow-xs)',
    },
    ghost: {
      background: 'transparent',
      color: 'var(--text-primary)',
      border: '1px solid transparent',
      hoverBg: 'var(--surface-hover)',
      activeBg: 'var(--neutral-200)',
      shadow: 'none',
    },
    danger: {
      background: 'var(--color-danger)',
      color: 'var(--text-on-accent)',
      border: '1px solid transparent',
      hoverBg: 'var(--color-danger-hover)',
      activeBg: 'var(--color-danger-hover)',
      shadow: 'var(--shadow-sm)',
    },
  };
  const s = sizes[size];
  const v = variants[variant];
  const [hover, setHover] = React.useState(false);
  const [active, setActive] = React.useState(false);
  const [focused, setFocused] = React.useState(false);

  const resting = disabled || held;
  const boxShadow = disabled
    ? 'none'
    : focused
    ? (v.shadow === 'none' ? 'var(--focus-ring)' : `${v.shadow}, var(--focus-ring)`)
    : v.shadow;

  // A disabled anchor keeps no href — the only way an anchor stops being a destination — and says so.
  const Frame = href ? 'a' : 'button';
  const frameProps = href
    ? { href: disabled ? undefined : href, role: 'link', 'aria-disabled': disabled ? 'true' : undefined }
    : { type, disabled };

  return (
    <Frame
      {...frameProps}
      aria-label={ariaLabel ?? undefined}
      aria-busy={ariaBusy ? 'true' : undefined}
      aria-disabled={held ? 'true' : frameProps['aria-disabled']}
      aria-describedby={describedBy ?? undefined}
      onClick={held ? (event) => event.preventDefault() : disabled ? undefined : onClick}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => { setHover(false); setActive(false); }}
      onMouseDown={() => setActive(true)}
      onMouseUp={() => setActive(false)}
      onFocus={() => setFocused(true)}
      onBlur={() => setFocused(false)}
      style={{
        display: full ? 'flex' : 'inline-flex',
        width: full ? '100%' : undefined,
        boxSizing: 'border-box',
        textDecoration: 'none',
        alignItems: 'center',
        justifyContent: 'center',
        gap: s.gap,
        padding: s.padding,
        fontSize: s.fontSize,
        lineHeight: s.lineHeight,
        fontFamily: 'var(--font-text)',
        fontWeight: 500,
        borderRadius: 'var(--radius-pill)',
        border: v.border,
        background: disabled ? 'var(--neutral-200)' : active && !held ? v.activeBg : hover && !held ? v.hoverBg : v.background,
        color: disabled ? 'var(--text-tertiary)' : v.color,
        boxShadow,
        opacity: held ? 0.45 : undefined,
        cursor: resting ? 'not-allowed' : 'pointer',
        transition: `background var(--duration-fast) var(--ease-standard), transform var(--duration-fast) var(--ease-standard), box-shadow var(--duration-fast) var(--ease-standard)`,
        transform: active && !resting ? 'scale(0.97)' : 'scale(1)',
      }}
    >
      {icon && <span style={{ display: 'inline-flex', width: '1.1em', height: '1.1em' }}>{icon}</span>}
      {children}
    </Frame>
  );
}
