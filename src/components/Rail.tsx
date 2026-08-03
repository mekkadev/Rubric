/* The rail: everything in the application that is not a book. Above, the places
 * you go, one of them marked as current; below, the three errands, which take
 * you nowhere and so are never marked. Every button carries its name twice — as
 * a tooltip and as its accessible label, from the same string. */

import { useLang } from "../hooks/useLang";
import { Icon, type IconName } from "./Icon";
import "../styles/shell.css";

/** A place in the application. Whichever one is showing is the one marked. */
export type Place = "library" | "log" | "catalogues" | "quotations";

/** Something the rail does to the page you are already on. */
export type Errand = "find" | "import" | "settings";

/* A key, not a word: it is read out and it is the tooltip. */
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
      {/* The same string the label carries, hidden from a reader who is
        * listening since the button already said it. */}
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
