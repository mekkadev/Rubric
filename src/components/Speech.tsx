/* The line of directions shown while the live system voice is reading aloud.
 * It exists only while a voice is speaking. */

import { useLang } from "../hooks/useLang";
import type { SpeechState } from "../hooks/useSpeech";
import { Button, Stepper } from "./ui";
import "../styles/speech.css";

/** Characters of the sentence the line carries before it trails off. */
const OPENING = 64;

export interface SpeechProps {
  speech: SpeechState;
  /** The book's language, for the sentence shown. */
  lang?: string | null;
}

/** Mirrors the range useSpeech clamps to; stated here so the stepper's ends go
 * muted rather than pressing to no effect. Keep the two equal. */
const RATE = { min: 120, max: 320, step: 10 };

export function Speech({ speech, lang = null }: SpeechProps) {
  const { t } = useLang();
  if (!speech.speaking) return null;

  /* The hook offers one step at a time, so a value further off is walked to. */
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
