/* The whole icon set, drawn by one hand.
 *
 * Every mark here is written out as path data on a 24-unit grid, stroked at 1.5
 * units in currentColor with round caps and round joins, and filled with
 * nothing. That is the entire specification, and it is what makes eight
 * separate drawings read as one set rather than as eight borrowed glyphs. No
 * icon package is used and none should be: a package brings a second hand, a
 * second stroke weight and a second idea of what a 24-unit grid is for.
 *
 * There are only as many marks as the rail needs. An icon earns its place when
 * it stands for a place you go — the library, the log, the catalogues, the
 * quotations — or for an errand that has no room for its word. Everything else
 * in this application is still a word: the actions on the hero, the controls in
 * the settings, the entries in the index. A glyph never replaces a word that
 * fits.
 *
 * Each mark carries its name beside it in the rail, as a tooltip and as its
 * accessible label, so a reader who does not recognise a drawing is never left
 * guessing at it. */

/** A circle as path data, so the whole set is one array of `d` strings. */
const ring = (cx: number, cy: number, r: number): string =>
  `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${r * 2} 0a${r} ${r} 0 1 0 ${-r * 2} 0`;

export type IconName =
  /** The application's own mark: a rubricator's paragraph sign. */
  | "mark"
  | "library"
  | "log"
  | "catalogues"
  | "quotations"
  | "find"
  | "import"
  | "settings";

const PATHS: Record<IconName, readonly string[]> = {
  // A pilcrow. The mark a rubricator drew in vermilion to open a paragraph,
  // which is where this application got its name.
  mark: ["M17.5 4.5v15", "M13 4.5v15", "M17.5 4.5h-7a3.75 3.75 0 0 0 0 7.5H13"],

  // Volumes standing on a shelf.
  library: [
    "M4 20.25h16",
    "M6.5 20.25V8.75h3v11.5",
    "M11 20.25V6.25h3v14",
    "M15.5 20.25v-9.5h3v9.5",
  ],

  // The reading log is minutes kept, so it is a clock.
  log: [ring(12, 12, 7.75), "M12 7.25V12l3.25 2"],

  // Catalogues come from elsewhere: a globe, with its meridian.
  catalogues: [
    ring(12, 12, 7.75),
    "M4.25 12h15.5",
    "M12 4.25c2.4 2.15 3.75 4.85 3.75 7.75S14.4 17.6 12 19.75C9.6 17.6 8.25 14.9 8.25 12S9.6 6.4 12 4.25Z",
  ],

  // Two quotation marks, which is what the page holds.
  quotations: [
    "M10 8.5H6.5a2 2 0 0 0-2 2v3.25H10V10.5c0 3.4-1.4 5.5-3.9 6.5",
    "M19.5 8.5H16a2 2 0 0 0-2 2v3.25h5.5V10.5c0 3.4-1.4 5.5-3.9 6.5",
  ],

  find: [ring(10.5, 10.5, 6), "M14.85 14.85 19.5 19.5"],

  // A book coming down into the library.
  import: [
    "M12 4v10.25",
    "M8.25 10.75 12 14.5l3.75-3.75",
    "M4.5 16.25v2a1.75 1.75 0 0 0 1.75 1.75h11.5a1.75 1.75 0 0 0 1.75-1.75v-2",
  ],

  // Settings are things set to a value, so: sliders.
  settings: [
    "M4 6.5h5",
    "M13 6.5h7",
    ring(11, 6.5, 2),
    "M4 12h11",
    "M19 12h1",
    ring(17, 12, 2),
    "M4 17.5h3",
    "M11 17.5h9",
    ring(9, 17.5, 2),
  ],
};

export interface IconProps {
  name: IconName;
  className?: string;
}

/** One mark of the set. It takes its colour from the type around it and its
 * size from the box it is put in, so a rail button and a heading can carry the
 * same drawing without either of them restating the other's measurements. */
export function Icon({ name, className }: IconProps) {
  return (
    <svg
      className={className ? `icon ${className}` : "icon"}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {PATHS[name].map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}
