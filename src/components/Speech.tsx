/* The line of furniture that shows while the book is being read aloud.
 *
 * It exists only while a voice is speaking, and it says only what a reader
 * needs while listening: where the voice has got to, and the four things they
 * might want to do about it. No transport, no waveform, no icons — the
 * antecedent is the line of directions at the foot of a page of music, not a
 * media player. */

import { useLang } from "../hooks/useLang";
import type { SpeechState } from "../hooks/useSpeech";
import { Button, Stepper } from "./ui";
import "../styles/speech.css";

/** Characters of the sentence the line carries before it trails off. Enough
 * for the reader to see which sentence is being spoken, not enough to read
 * instead of listening. */
const OPENING = 64;

export interface SpeechProps {
  speech: SpeechState;
  /** The book's language, for the sentence shown. */
  lang?: string | null;
}

/** What the hook lets the pace be, and by how much. It clamps to the same
 * figures itself; they are stated here so the two ends of the stepper can go
 * muted at the ends of the range rather than press to no effect. */
const RATE = { min: 120, max: 320, step: 10 };

export function Speech({ speech, lang = null }: SpeechProps) {
  const { t } = useLang();
  if (!speech.speaking) return null;

  /* The hook offers one step at a time, so a value asked for further away is
   * walked to. The clamping stays in useSpeech, which owns the range. */
  const setRate = (next: number) => {
    const steps = Math.round((next - speech.rate) / RATE.step);
    for (let i = 0; i < Math.abs(steps); i += 1) {
      if (steps > 0) speech.faster();
      else speech.slower();
    }
  };

  return (
    <div className="speech" role="group" aria-label={t("speech.label")}>
      <p className="speech__line" lang={speech.voice?.lang ?? lang ?? undefined}>
        {opening(speech.sentence?.text ?? "")}
      </p>
      <div className="speech__actions">
        <Button
          tone="quiet"
          onClick={() => (speech.paused ? speech.resume() : speech.pause())}
        >
          {speech.paused ? t("action.resume") : t("action.pause")}
        </Button>
        <Stepper
          label={t("speech.pace")}
          value={speech.rate}
          min={RATE.min}
          max={RATE.max}
          step={RATE.step}
          less={t("action.slower")}
          more={t("action.faster")}
          describe={(value) => t("unit.wordsAMinute", { count: value })}
          onChange={setRate}
        />
        <Button tone="quiet" onClick={speech.stop}>
          {t("action.stop")}
        </Button>
      </div>
    </div>
  );
}

/** The first words of the sentence, cut at a word and marked as cut. */
function opening(text: string): string {
  const line = text.replace(/\s+/g, " ").trim();
  if (line.length <= OPENING) return line;
  const cut = line.lastIndexOf(" ", OPENING);
  return `${line.slice(0, cut > OPENING / 2 ? cut : OPENING).trimEnd()}…`;
}
