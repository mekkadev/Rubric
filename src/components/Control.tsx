/* One row of the specimen sheet.
 *
 * A row is a line of type: the name of a setting at the left, its value at the
 * right, a hairline between it and the next. It answers to whatever the reader
 * tries first — clicking the row, dragging across it, or the arrow keys once it
 * has focus. There is no slider, no menu and no pill; the value is the word. */

import { useRef, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import "../styles/settings.css";

/** Horizontal pixels of drag that move a number by one step. Short enough that
 * the whole of a range is a comfortable gesture, long enough to hit a value. */
const DRAG_PX = 7;

interface Shared {
  label: string;
  /** A gloss under the label, where the label alone is not specific enough. */
  note?: string;
}

export interface NumberRow extends Shared {
  kind: "number";
  value: number;
  min: number;
  max: number;
  step: number;
  /** Both what the row shows and what a screen reader is told. */
  format: (value: number) => string;
  onChange: (value: number) => void;
}

export interface ChoiceRow<T> extends Shared {
  kind: "choice";
  value: T;
  /** `display` is shown in place of `label` when the value is its own example. */
  options: readonly { value: T; label: string; display?: ReactNode }[];
  onChange: (value: T) => void;
}

export interface SwitchRow extends Shared {
  kind: "switch";
  value: boolean;
  /** What the row reads when off, and when on. */
  labels: readonly [string, string];
  display?: readonly [ReactNode, ReactNode];
  onChange: (value: boolean) => void;
}

export type ControlProps<T> = NumberRow | ChoiceRow<T> | SwitchRow;

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** Values land on the grid the step implies, and stay clear of the drift that
 * repeated addition of 0.05 accumulates. */
const quantise = (value: number, step: number) =>
  Number((Math.round(value / step) * step).toFixed(4));

export function Control<T>(props: ControlProps<T>) {
  const drag = useRef<{ x: number; from: number; moved: boolean } | null>(null);

  const at =
    props.kind === "choice"
      ? Math.max(
          0,
          props.options.findIndex((option) => option.value === props.value),
        )
      : 0;

  const setNumber = (next: number) => {
    if (props.kind !== "number") return;
    props.onChange(clamp(quantise(next, props.step), props.min, props.max));
  };

  const step = (delta: number) => {
    if (props.kind === "number") {
      setNumber(props.value + delta * props.step);
      return;
    }
    if (props.kind === "choice") {
      const count = props.options.length;
      const option = props.options[(at + delta + count) % count];
      if (option) props.onChange(option.value);
      return;
    }
    props.onChange(delta > 0);
  };

  const toEnd = (end: -1 | 1) => {
    if (props.kind === "number") {
      props.onChange(end < 0 ? props.min : props.max);
      return;
    }
    if (props.kind === "choice") {
      const option = props.options[end < 0 ? 0 : props.options.length - 1];
      if (option) props.onChange(option.value);
      return;
    }
    props.onChange(end > 0);
  };

  /** What a plain click does: one place forward, and round to the start again
   * so the whole range is reachable with a mouse alone. */
  const advance = () => {
    if (props.kind === "switch") {
      props.onChange(!props.value);
      return;
    }
    if (props.kind === "choice") {
      step(1);
      return;
    }
    const next = quantise(props.value + props.step, props.step);
    props.onChange(next > props.max ? props.min : next);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowUp":
      case "ArrowRight":
        step(1);
        break;
      case "ArrowDown":
      case "ArrowLeft":
        step(-1);
        break;
      case "Home":
        toEnd(-1);
        break;
      case "End":
        toEnd(1);
        break;
      case "Enter":
      case " ":
        advance();
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (props.kind !== "number" || event.button !== 0) return;
    event.currentTarget.focus();
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, from: props.value, moved: false };
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const held = drag.current;
    if (!held || props.kind !== "number") return;
    const steps = Math.round((event.clientX - held.x) / DRAG_PX);
    if (steps !== 0) held.moved = true;
    // Measured from where the drag began, so a drag out and back returns the
    // value it started from rather than accumulating rounding.
    setNumber(held.from + steps * props.step);
  };

  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const held = drag.current;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (held && !held.moved) advance();
  };

  const display: ReactNode =
    props.kind === "number"
      ? props.format(props.value)
      : props.kind === "switch"
        ? (props.display?.[props.value ? 1 : 0] ?? props.labels[props.value ? 1 : 0])
        : (props.options[at]?.display ?? props.options[at]?.label ?? "");

  const spoken =
    props.kind === "number"
      ? props.format(props.value)
      : props.kind === "choice"
        ? (props.options[at]?.label ?? "")
        : props.labels[props.value ? 1 : 0];

  return (
    <div
      className="control"
      data-kind={props.kind}
      tabIndex={0}
      role={props.kind === "switch" ? "switch" : "spinbutton"}
      aria-label={props.note ? `${props.label}, ${props.note}` : props.label}
      aria-checked={props.kind === "switch" ? props.value : undefined}
      aria-valuenow={
        props.kind === "number" ? props.value : props.kind === "choice" ? at + 1 : undefined
      }
      aria-valuemin={
        props.kind === "number" ? props.min : props.kind === "choice" ? 1 : undefined
      }
      aria-valuemax={
        props.kind === "number"
          ? props.max
          : props.kind === "choice"
            ? props.options.length
            : undefined
      }
      aria-valuetext={props.kind === "switch" ? undefined : spoken}
      onKeyDown={onKeyDown}
      onClick={props.kind === "number" ? undefined : advance}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
    >
      <span className="control__label">
        {props.label}
        {props.note && <span className="control__note">{props.note}</span>}
      </span>
      <span className="control__value tnum">{display}</span>
    </div>
  );
}
