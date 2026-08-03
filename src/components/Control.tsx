/* The specimen: a control that is a picture of the thing it sets, for a paper
 * stock and a reading face, which cannot be named in a chip. Its type is in
 * settings.css.
 *
 * Keyboard: one stop for the whole group, the arrows move between specimens and
 * Return chooses — the same bargain Choice strikes, because choosing a stock
 * repaints the whole application and stepping across the row must not. */

import { useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import "../styles/settings.css";

export interface SpecimenItem<T extends string> {
  key: T;
  /** Set under the block, and the mark that fills when it is the one in hand. */
  name: string;
  /** A few words about it, under the name. */
  note: string;
}

export interface SpecimenGroupProps<T extends string> {
  /** The accessible name of the whole set. Never printed. */
  label: string;
  className?: string;
  items: readonly SpecimenItem<T>[];
  value: T;
  onChange: (key: T) => void;
  /** The block above the name: what the specimen is a specimen of. */
  render: (item: SpecimenItem<T>, chosen: boolean) => ReactNode;
  /** Anything the specimen has to be drawn in — the face it names, chiefly. */
  styleFor?: (item: SpecimenItem<T>) => CSSProperties | undefined;
}

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

export function SpecimenGroup<T extends string>({
  label,
  className,
  items,
  value,
  onChange,
  render,
  styleFor,
}: SpecimenGroupProps<T>) {
  const blocks = useRef<(HTMLButtonElement | null)[]>([]);
  const chosen = Math.max(
    0,
    items.findIndex((item) => item.key === value),
  );
  const [at, setAt] = useState(chosen);
  const here = clamp(at, 0, Math.max(0, items.length - 1));

  const move = (to: number) => {
    if (items.length === 0) return;
    const index = (to + items.length) % items.length;
    setAt(index);
    blocks.current[index]?.focus();
  };

  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowRight":
      case "ArrowDown":
        move(here + 1);
        break;
      case "ArrowLeft":
      case "ArrowUp":
        move(here - 1);
        break;
      case "Home":
        move(0);
        break;
      case "End":
        move(items.length - 1);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  return (
    <div className={className} role="radiogroup" aria-label={label} onKeyDown={keys}>
      {items.map((item, index) => {
        const isChosen = item.key === value;
        return (
          <button
            key={item.key}
            ref={(node) => {
              blocks.current[index] = node;
            }}
            type="button"
            role="radio"
            aria-checked={isChosen}
            aria-label={`${item.name}, ${item.note}`}
            className="specimen"
            tabIndex={index === here ? 0 : -1}
            style={styleFor?.(item)}
            onClick={() => {
              setAt(index);
              onChange(item.key);
            }}
            onFocus={() => setAt(index)}
          >
            {render(item, isChosen)}
            <span className="specimen__name">{item.name}</span>
            <span className="specimen__note">{item.note}</span>
          </button>
        );
      })}
    </div>
  );
}
