/* The rail: a narrow panel down the leading edge, and everything in the
 * application that is not a book.
 *
 * It floats slightly inside the window rather than touching its edges, on a
 * ground a shade darker than the shell around it, so it reads as a panel laid
 * on the shell rather than as a border of it.
 *
 * Two groups, separated by space rather than by a rule. Above: the places you
 * go — the library, the reading log, the catalogues, the quotations — with the
 * one you are on carrying a filled ground and the rest quiet until the pointer
 * finds them. Below, against the foot: the three errands — find, import, set —
 * which take you nowhere and so are never marked as current.
 *
 * Every button is square, holds one mark from src/components/Icon.tsx, and
 * carries its name twice: as a tooltip a moment after the pointer arrives, and
 * as its accessible label, which is the same string. A drawing nobody can name
 * is a drawing nobody can use. */

import { useLang } from "../hooks/useLang";
import { Icon, type IconName } from "./Icon";
import "../styles/shell.css";

/** A place in the application. Whichever one is showing is the one marked. */
export type Place = "library" | "log" | "catalogues" | "quotations";

/** Something the rail does to the page you are already on. */
export type Errand = "find" | "import" | "settings";

/* The name beside each mark is a key, not a word: it is read out, it is the
 * tooltip, and it is the only thing that says what a drawing is. */
const PLACES: readonly { key: Place; name: string; icon: IconName }[] = [
  { key: "library", name: "nav.library", icon: "library" },
  { key: "log", name: "nav.log", icon: "log" },
  { key: "catalogues", name: "nav.catalogues", icon: "catalogues" },
  { key: "quotations", name: "nav.quotations", icon: "quotations" },
];

const ERRANDS: readonly { key: Errand; name: string; icon: IconName }[] = [
  { key: "find", name: "nav.find", icon: "find" },
  { key: "import", name: "nav.import", icon: "import" },
  { key: "settings", name: "nav.settings", icon: "settings" },
];

export interface RailProps {
  /** The place showing beside the rail. */
  at: Place;
  onPlace: (place: Place) => void;
  onErrand: (errand: Errand) => void;
}

function Seat({
  name,
  icon,
  current,
  onPress,
}: {
  name: string;
  icon: IconName;
  current?: boolean;
  onPress: () => void;
}) {
  return (
    <span className="rail__seat">
      <button
        type="button"
        className="rail__button"
        aria-label={name}
        aria-current={current || undefined}
        onClick={onPress}
      >
        <Icon name={icon} />
      </button>
      {/* The same words the label carries, for the reader who is looking rather
        * than listening. Hidden from the reader who is listening, since they
        * have already been told. */}
      <span className="rail__tip" aria-hidden="true">
        {name}
      </span>
    </span>
  );
}

export function Rail({ at, onPlace, onErrand }: RailProps) {
  const { t } = useLang();
  return (
    <nav className="rail" aria-label={t("app.name")}>
      <span className="rail__mark" aria-hidden="true">
        <Icon name="mark" />
      </span>

      <div className="rail__group">
        {PLACES.map((place) => (
          <Seat
            key={place.key}
            name={t(place.name)}
            icon={place.icon}
            current={place.key === at}
            onPress={() => onPlace(place.key)}
          />
        ))}
      </div>

      {/* Space, and no rule. The gap is what says these belong apart. */}
      <span className="rail__space" />

      <div className="rail__group">
        {ERRANDS.map((errand) => (
          <Seat
            key={errand.key}
            name={t(errand.name)}
            icon={errand.icon}
            onPress={() => onErrand(errand.key)}
          />
        ))}
      </div>
    </nav>
  );
}
