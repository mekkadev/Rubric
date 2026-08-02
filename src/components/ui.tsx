/* The control vocabulary. Everything pressable in Rubric is built from here.
 *
 * For three versions every action in this application was a word in ink, and a
 * word in ink looks like prose because it is prose. DESIGN §6b is the answer:
 * the type stays, the paper stays, the words stay — no glyphs appear — and a
 * thing you can press now has a boundary that says so.
 *
 * ---- Which tone goes where -----------------------------------------------
 *
 *   primary    The one action the screen exists for: Add the book, Start
 *              reading aloud, Import. Filled with --ink, set in --paper. At
 *              most one on a screen; two primaries mean the screen has not
 *              decided what it is for.
 *
 *   secondary  A real action that is not the main one: Cancel, Choose a file,
 *              Open the catalogue. Outlined in --ink, set in --ink. Use this
 *              when in doubt — it is the default tone.
 *
 *   quiet      An action that lives inside a row of a list, where a screen full
 *              of outlined ink would be louder than the list: Remove, Clear,
 *              Copy. Outlined in --rule, set in --ink-muted, and it takes full
 *              ink under the pointer.
 *
 * ---- What to reach for ----------------------------------------------------
 *
 *   Button     Anything that does something once.
 *   Field      Anything typed into. Search is the same field shaped for a query.
 *   Toggle     One setting with two states, both of them named in words. Pass
 *              the two words the reader should read — "one page" / "two pages",
 *              never "off" / "on" if the setting has better words than that.
 *   Choice     Three to six named options, one of them in hand. Beyond six use
 *              rows; below three use a Toggle.
 *   Stepper    A number with a unit. Press, hold an arrow key, or drag across
 *              the value.
 *   Row        A line of a list that leads somewhere, with an optional control
 *              at its end that does not swallow the row's own press.
 *   Group      A titled block of rows: the furniture heading and the hairlines.
 *
 * ---- Rules these components already keep for you --------------------------
 *
 *   Every control shows rest, hover, pressed and focused; pressed moves down
 *   one pixel; focus is a 2px --ink ring at 2px offset. Nothing is shorter than
 *   --control-height. Disabled is muted ink with the boundary kept, never a
 *   control that has quietly disappeared. The vermilion and the four marker
 *   inks belong to the reader's marks and appear nowhere in this file.
 *
 * Labels are words. If you find yourself wanting an icon, DESIGN §9 has already
 * answered: there are none. */

import {
  forwardRef,
  useId,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type ForwardedRef,
  type HTMLAttributes,
  type InputHTMLAttributes,
  type KeyboardEvent,
  type PointerEvent,
  type ReactElement,
  type ReactNode,
  type Ref,
} from "react";
import "../styles/ui.css";

/** Horizontal pixels of drag that move a Stepper by one step. Short enough that
 * a whole range is one comfortable gesture, long enough to land on a value. */
const DRAG_PX = 7;

const join = (...parts: (string | false | null | undefined)[]): string =>
  parts.filter(Boolean).join(" ");

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** Values land on the grid the step implies, clear of the drift that repeated
 * addition of 0.05 accumulates. */
const quantise = (value: number, step: number) =>
  Number((Math.round(value / step) * step).toFixed(4));

/* ---- Button -------------------------------------------------------------- */

export type Tone = "primary" | "secondary" | "quiet";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** See the note at the top of this file. Secondary when unsaid. */
  tone?: Tone;
  /** The work is running. The button says so in a word and refuses further
   * presses; nothing spins, because DESIGN §7 has no animation for waiting. */
  busy?: boolean;
  /** The word said while busy. Say what is happening: "Importing", "Rendering",
   * "Fetching the voice". */
  busyLabel?: string;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    tone = "secondary",
    busy = false,
    busyLabel = "Working",
    type = "button",
    disabled,
    className,
    children,
    ...rest
  },
  ref,
) {
  return (
    <button
      {...rest}
      ref={ref}
      type={type}
      className={join("ui-button", className)}
      data-tone={tone}
      disabled={disabled || busy}
      aria-busy={busy || undefined}
    >
      {busy ? busyLabel : children}
    </button>
  );
});

/* ---- Field and Search ---------------------------------------------------- */

export interface FieldProps extends InputHTMLAttributes<HTMLInputElement> {
  /** Printed above the field and tied to it. Omit it only where the field's
   * name is already said next to it, and then pass `aria-label`. */
  label?: string;
  /** A line under the field, for what the label cannot say in two words. */
  hint?: string;
  /** A line under the field when what was typed cannot be used. The field's
   * boundary goes to full ink; no colour is used, because the one saturated
   * colour in this application belongs to the reader. */
  error?: string;
}

/** The label, the hint and the error line — everything around the input, which
 * Field and Search share. */
function FieldShell({
  id,
  label,
  hint,
  hintId,
  error,
  errorId,
  disabled,
  className,
  children,
}: {
  id: string;
  label?: string;
  hint?: string;
  hintId: string;
  error?: string;
  errorId: string;
  disabled?: boolean;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={join("ui-field", className)}
      data-disabled={disabled || undefined}
      data-invalid={error ? true : undefined}
    >
      {label && (
        <label className="furniture ui-field__label" htmlFor={id}>
          {label}
        </label>
      )}
      {children}
      {hint && (
        <p className="ui-field__hint" id={hintId}>
          {hint}
        </p>
      )}
      {error && (
        <p className="ui-field__error" id={errorId}>
          {error}
        </p>
      )}
    </div>
  );
}

const describedBy = (
  hint: string | undefined,
  hintId: string,
  error: string | undefined,
  errorId: string,
): string | undefined =>
  join(hint ? hintId : "", error ? errorId : "").trim() || undefined;

export const Field = forwardRef<HTMLInputElement, FieldProps>(function Field(
  { label, hint, error, id, className, disabled, ...rest },
  ref,
) {
  const auto = useId();
  const fieldId = id ?? `${auto}field`;
  const hintId = `${auto}hint`;
  const errorId = `${auto}error`;

  return (
    <FieldShell
      id={fieldId}
      label={label}
      hint={hint}
      hintId={hintId}
      error={error}
      errorId={errorId}
      disabled={disabled}
      className={className}
    >
      <input
        {...rest}
        ref={ref}
        id={fieldId}
        className="ui-field__input"
        disabled={disabled}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy(hint, hintId, error, errorId)}
      />
    </FieldShell>
  );
});

export interface SearchProps extends Omit<FieldProps, "type" | "onSubmit"> {
  /** Return was pressed. The current text is handed over. */
  onSubmit?: (query: string) => void;
  /** Offered as a word beside the field, and bound to Escape. Omit it and no
   * word appears. */
  onClear?: () => void;
  /** The word on that control, when "Clear" is not what this search clears. */
  clearLabel?: string;
}

export const Search = forwardRef<HTMLInputElement, SearchProps>(function Search(
  {
    label,
    hint,
    error,
    id,
    className,
    disabled,
    onSubmit,
    onClear,
    clearLabel = "Clear",
    onKeyDown,
    ...rest
  },
  ref,
) {
  const auto = useId();
  const fieldId = id ?? `${auto}search`;
  const hintId = `${auto}hint`;
  const errorId = `${auto}error`;

  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented) return;
    if (event.key === "Enter" && onSubmit) {
      onSubmit(event.currentTarget.value);
      event.preventDefault();
    } else if (event.key === "Escape" && onClear) {
      onClear();
      event.preventDefault();
    }
  };

  return (
    <FieldShell
      id={fieldId}
      label={label}
      hint={hint}
      hintId={hintId}
      error={error}
      errorId={errorId}
      disabled={disabled}
      className={join("ui-field--search", className)}
    >
      <span className="ui-search__line">
        <input
          {...rest}
          ref={ref}
          id={fieldId}
          type="search"
          className="ui-field__input ui-search__input"
          disabled={disabled}
          aria-label={label ? undefined : (rest["aria-label"] ?? "Search")}
          aria-invalid={error ? true : undefined}
          aria-describedby={describedBy(hint, hintId, error, errorId)}
          onKeyDown={keys}
        />
        {onClear && (
          <Button tone="quiet" onClick={onClear} disabled={disabled}>
            {clearLabel}
          </Button>
        )}
      </span>
    </FieldShell>
  );
});

/* ---- Toggle -------------------------------------------------------------- */

export interface ToggleProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "onChange" | "value"> {
  checked: boolean;
  onChange: (next: boolean) => void;
  /** The two words the reader reads, off first: ["one page", "two pages"].
   * "off" / "on" is what a switch says when nobody wrote it a sentence. */
  words: readonly [string, string];
  /** What the toggle is about. Always the accessible name; printed beside the
   * capsule as well when `showLabel` is set. */
  label: string;
  showLabel?: boolean;
}

export const Toggle = forwardRef<HTMLButtonElement, ToggleProps>(function Toggle(
  { checked, onChange, words, label, showLabel = false, disabled, className, ...rest },
  ref,
) {
  const word = words[checked ? 1 : 0];

  return (
    <span className={join("ui-toggle", className)}>
      {showLabel && <span className="furniture ui-toggle__label">{label}</span>}
      <button
        {...rest}
        ref={ref}
        type="button"
        className="ui-toggle__button"
        aria-pressed={checked}
        aria-label={`${label}, ${word}`}
        disabled={disabled}
        onClick={() => onChange(!checked)}
      >
        {/* The capsule is drawn, not written: it is the one place in this
          * application where a shape says what a word cannot. Hidden from the
          * reader who is listening, since the word beside it says the same. */}
        <span className="ui-toggle__capsule" aria-hidden="true">
          <span className="ui-toggle__knob" />
        </span>
        <span className="ui-toggle__word">{word}</span>
      </button>
    </span>
  );
});

/* ---- Choice -------------------------------------------------------------- */

export interface ChoiceOption<T> {
  value: T;
  label: string;
  disabled?: boolean;
}

export interface ChoiceProps<T> {
  value: T;
  options: readonly ChoiceOption<T>[];
  onChange: (value: T) => void;
  /** The accessible name of the set; printed above it when `showLabel` is set. */
  label: string;
  showLabel?: boolean;
  disabled?: boolean;
  className?: string;
}

function ChoiceInner<T>(
  { value, options, onChange, label, showLabel = false, disabled, className }: ChoiceProps<T>,
  ref: ForwardedRef<HTMLDivElement>,
) {
  const chips = useRef<(HTMLButtonElement | null)[]>([]);
  const chosen = Math.max(
    0,
    options.findIndex((option) => option.value === value),
  );
  const [at, setAt] = useState(chosen);
  const here = clamp(at, 0, Math.max(0, options.length - 1));

  /** The arrows move the focus and choose nothing; Return chooses. A reader
   * stepping through a set should not be committing to every option they pass
   * over — this one changes the page under them. */
  const move = (delta: number) => {
    const count = options.length;
    if (count === 0) return;
    for (let step = 1; step <= count; step += 1) {
      const next = (here + delta * step + count * count) % count;
      if (!options[next]?.disabled) {
        setAt(next);
        chips.current[next]?.focus();
        return;
      }
    }
  };

  const toEnd = (end: -1 | 1) => {
    const count = options.length;
    if (count === 0) return;
    const from = end < 0 ? 0 : count - 1;
    for (let step = 0; step < count; step += 1) {
      const next = end < 0 ? from + step : from - step;
      if (!options[next]?.disabled) {
        setAt(next);
        chips.current[next]?.focus();
        return;
      }
    }
  };

  const choose = (index: number) => {
    const option = options[index];
    if (!option || option.disabled) return;
    setAt(index);
    onChange(option.value);
  };

  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowRight":
      case "ArrowDown":
        move(1);
        break;
      case "ArrowLeft":
      case "ArrowUp":
        move(-1);
        break;
      case "Home":
        toEnd(-1);
        break;
      case "End":
        toEnd(1);
        break;
      case "Enter":
        choose(here);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  return (
    <div className={join("ui-choice", className)}>
      {showLabel && <span className="furniture ui-choice__label">{label}</span>}
      <div
        ref={ref}
        className="ui-choice__set"
        role="radiogroup"
        aria-label={label}
        aria-disabled={disabled || undefined}
        onKeyDown={keys}
      >
        {options.map((option, index) => {
          const isChosen = option.value === value;
          return (
            <button
              key={String(option.label) + String(index)}
              ref={(node) => {
                chips.current[index] = node;
              }}
              type="button"
              className="ui-choice__chip"
              role="radio"
              aria-checked={isChosen}
              tabIndex={index === here ? 0 : -1}
              disabled={disabled || option.disabled}
              onClick={() => choose(index)}
              onFocus={() => setAt(index)}
            >
              {option.label}
            </button>
          );
        })}
      </div>
    </div>
  );
}

/** Generic, and still forwards its ref to the group. */
export const Choice = forwardRef(ChoiceInner) as <T>(
  props: ChoiceProps<T> & { ref?: Ref<HTMLDivElement> },
) => ReactElement;

/* ---- Stepper ------------------------------------------------------------- */

export interface StepperProps {
  value: number;
  min: number;
  max: number;
  /** One press of a control, one arrow key, one notch of a drag. */
  step?: number;
  onChange: (value: number) => void;
  /** The accessible name; printed above the control when `showLabel` is set. */
  label: string;
  showLabel?: boolean;
  /** Set beside the figure, in the muted ink: "px", "characters", "words a
   * minute". Left off where the number speaks for itself. */
  unit?: string;
  /** How the figure itself is set. Numbers only — the unit is its own word. */
  format?: (value: number) => string;
  /** What a reader who is listening is told: "nineteen pixels". Falls back to
   * the figure and the unit read together. */
  describe?: (value: number) => string;
  /** The words on the two controls. Say what the reader is asking for, not
   * which way the number goes: "Slower" / "Faster", "Narrower" / "Wider". */
  less?: string;
  more?: string;
  disabled?: boolean;
  className?: string;
}

export const Stepper = forwardRef<HTMLDivElement, StepperProps>(function Stepper(
  {
    value,
    min,
    max,
    step = 1,
    onChange,
    label,
    showLabel = false,
    unit,
    format,
    describe,
    less = "Less",
    more = "More",
    disabled,
    className,
  },
  ref,
) {
  const drag = useRef<{ x: number; from: number } | null>(null);

  const set = (next: number) => onChange(clamp(quantise(next, step), min, max));
  const by = (steps: number) => set(value + steps * step);

  const figure = format ? format(value) : String(value);
  const spoken = describe ? describe(value) : unit ? `${figure} ${unit}` : figure;

  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (disabled) return;
    switch (event.key) {
      case "ArrowUp":
      case "ArrowRight":
        by(1);
        break;
      case "ArrowDown":
      case "ArrowLeft":
        by(-1);
        break;
      case "PageUp":
        by(10);
        break;
      case "PageDown":
        by(-10);
        break;
      case "Home":
        onChange(min);
        break;
      case "End":
        onChange(max);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  const grab = (event: PointerEvent<HTMLDivElement>) => {
    if (disabled || event.button !== 0) return;
    event.currentTarget.focus();
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, from: value };
  };

  const pull = (event: PointerEvent<HTMLDivElement>) => {
    const held = drag.current;
    if (!held) return;
    // Measured from where the drag began, so a drag out and back returns the
    // value it started from rather than accumulating rounding.
    set(held.from + Math.round((event.clientX - held.x) / DRAG_PX) * step);
  };

  const drop = (event: PointerEvent<HTMLDivElement>) => {
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  };

  return (
    <div ref={ref} className={join("ui-stepper", className)}>
      {showLabel && <span className="furniture ui-stepper__label">{label}</span>}
      <div className="ui-stepper__set" data-disabled={disabled || undefined}>
        <button
          type="button"
          className="ui-stepper__button"
          aria-label={`${less}, ${label}`}
          disabled={disabled || value <= min}
          onClick={() => by(-1)}
        >
          {less}
        </button>
        <div
          className="ui-stepper__value"
          role="spinbutton"
          tabIndex={disabled ? -1 : 0}
          aria-label={label}
          aria-valuenow={value}
          aria-valuemin={min}
          aria-valuemax={max}
          aria-valuetext={spoken}
          aria-disabled={disabled || undefined}
          onKeyDown={keys}
          onPointerDown={grab}
          onPointerMove={pull}
          onPointerUp={drop}
          onPointerCancel={drop}
        >
          <span className="ui-stepper__figure tnum">{figure}</span>
          {unit && <span className="ui-stepper__unit">{unit}</span>}
        </div>
        <button
          type="button"
          className="ui-stepper__button"
          aria-label={`${more}, ${label}`}
          disabled={disabled || value >= max}
          onClick={() => by(1)}
        >
          {more}
        </button>
      </div>
    </div>
  );
});

/* ---- Row and Group ------------------------------------------------------- */

export interface RowProps extends Omit<HTMLAttributes<HTMLDivElement>, "onSelect" | "title"> {
  /** The line itself. */
  title: ReactNode;
  /** A second line under it, in the muted ink. */
  note?: ReactNode;
  /** Set against the trailing edge, before any control: a folio, a count, the
   * value of the setting this row leads to. */
  value?: ReactNode;
  /** A control at the end of the row. Its presses are its own; the row's press
   * happens only where the row itself was pressed. */
  trailing?: ReactNode;
  /** Where the row leads. Without it the row is a line of a list and nothing
   * more — no hover fill, no boundary, nothing to press. */
  onSelect?: () => void;
  disabled?: boolean;
  /** The row the reader is presently in. Marked with ink and weight, never with
   * the vermilion: this is not a trace of the reader. */
  selected?: boolean;
  /** The accessible name, where `title` is not a plain string. */
  label?: string;
}

export const Row = forwardRef<HTMLDivElement, RowProps>(function Row(
  { title, note, value, trailing, onSelect, disabled, selected, label, className, ...rest },
  ref,
) {
  const body = (
    <>
      <span className="ui-row__text">
        <span className="ui-row__title">{title}</span>
        {note && <span className="ui-row__note">{note}</span>}
      </span>
      {value !== undefined && <span className="ui-row__value tnum">{value}</span>}
    </>
  );

  return (
    <div
      {...rest}
      ref={ref}
      className={join("ui-row", className)}
      data-leads={onSelect ? true : undefined}
      data-selected={selected || undefined}
      data-disabled={disabled || undefined}
    >
      {onSelect ? (
        <button
          type="button"
          className="ui-row__lead"
          aria-label={label}
          aria-current={selected || undefined}
          disabled={disabled}
          onClick={onSelect}
        >
          {body}
        </button>
      ) : (
        <div className="ui-row__lead ui-row__lead--still">{body}</div>
      )}
      {trailing && (
        // A press on the control at the end is that control's, not the row's.
        // The two are siblings, so nothing bubbles; this guards the row against
        // a caller who has hung a handler on the row itself.
        <div className="ui-row__trailing" onClick={(event) => event.stopPropagation()}>
          {trailing}
        </div>
      )}
    </div>
  );
});

export interface GroupProps extends HTMLAttributes<HTMLElement> {
  /** The furniture heading over the block. */
  title?: string;
  /** A sentence under the heading, where the block needs one. */
  note?: string;
  children: ReactNode;
}

export const Group = forwardRef<HTMLElement, GroupProps>(function Group(
  { title, note, className, children, ...rest },
  ref,
) {
  return (
    <section {...rest} ref={ref} className={join("ui-group", className)}>
      {title && <h2 className="furniture ui-group__title">{title}</h2>}
      {note && <p className="ui-group__note">{note}</p>}
      <div className="ui-group__rows">{children}</div>
    </section>
  );
});
