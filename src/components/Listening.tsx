/* The line of furniture that shows while a rendered book is being listened to.
 *
 * It is a line of directions at the foot of a page, not a transport bar: no
 * scrubber, no waveform, no elapsed and remaining, no icons. The antecedent is
 * the row of instructions under a stave — Pause, Back, Forward, Slower, Faster,
 * Sleep, Stop — and the sentence being spoken set beside them in the ink's own
 * muted tone, so a listener glancing at the page can see where the voice is
 * without reading instead of listening.
 *
 * The directions are controls now. They were seven words in the muted ink, and
 * a listener reaching for Pause had to work out which of them could be pressed
 * and which was the speed telling them what the other two were doing. Under
 * DESIGN §6b every direction here is a quiet Button, the speed is a Stepper —
 * the figure between the two words that change it, which is what it always
 * was, with the boundary it always needed — and the sleep is a Choice of
 * minutes.
 *
 * A book that has not been rendered has no line of its own: the live system
 * voice keeps the one it already had, and this stands aside for it.
 *
 * Speed is a number because a number is what a listener judges: 1.0 is the
 * voice's own pace and 1.4 is half again. Pitch is held while it changes,
 * which is the whole reason a rendered voice can be sped up at all.
 *
 * Sleep asks for a number of minutes and then, at the end of them, fades out
 * over a few seconds. It does not cut: being woken by a book stopping is worse
 * than not having set a sleep. */

import { useEffect, useMemo, useState } from "react";
import { Speech } from "./Speech";
import { useLang } from "../hooks/useLang";
import { SLEEPS, type NarrationState } from "../hooks/useNarration";
import type { SpeechState } from "../hooks/useSpeech";
import { Button, Choice, Stepper } from "./ui";
import "../styles/listening.css";

/** The speed the hook will actually hold, mirrored from useNarration's own
 * RATE. The hook offers a step in either direction rather than a value to set,
 * so the Stepper's range has to be stated here as well; a stepper whose figure
 * could be dragged past what the hook will keep would show a number the voice
 * is not speaking at. */
const RATE = { min: 0.5, max: 3, step: 0.1 };

export interface ListeningProps {
  narration: NarrationState;
  /** The live system voice, for a book whose audio has not been rendered. Left
   * out where the machine has no voice either, and then nothing is drawn. */
  speech?: SpeechState;
  /** The book's language, for the sentence shown. */
  lang?: string | null;
}

export function Listening({ narration, speech, lang = null }: ListeningProps) {
  const { t } = useLang();
  /** Whether the sleep is being chosen. It is a momentary thing and belongs to
   * this line, not to the reading. */
  const [choosing, setChoosing] = useState(false);
  const running = narration.rendered && narration.listening;

  /** The minutes a sleep may be set for, and the way out of setting one. Null
   * is no sleep at all, which is also what clears one already set. */
  const sleepChips = useMemo<readonly { value: number | null; label: string }[]>(
    () => [
      ...SLEEPS.map((minutes) => ({
        value: minutes as number | null,
        label: t("listening.sleepMinutes", { count: minutes }),
      })),
      { value: null, label: t("listening.notAtAll") },
    ],
    [t],
  );

  useEffect(() => {
    if (!running) setChoosing(false);
  }, [running]);

  // Nothing rendered for this chapter: the live voice, if there is one.
  if (!running) return speech ? <Speech speech={speech} lang={lang} /> : null;

  /* The hook keeps the speed itself and offers one step in either direction,
   * which is what the two words on the Stepper ask for. A drag across the
   * figure asks for a value, so it is walked there a step at a time — the
   * clamping and the remembering stay where they belong, in the hook. */
  const setRate = (next: number) => {
    const steps = Math.round((next - narration.rate) / RATE.step);
    for (let taken = 0; taken < Math.abs(steps); taken += 1) {
      if (steps > 0) narration.faster();
      else narration.slower();
    }
  };

  return (
    <div className="listening" role="group" aria-label={t("listening.label")}>
      <p className="listening__line" lang={lang ?? undefined}>
        {narration.sentence?.text ?? ""}
      </p>

      <div className="listening__actions">
        {choosing ? (
          <>
            {/* The set says its own name over it, so the chips can be minutes
              * and nothing has to be repeated on each of them. */}
            <Choice
              className="listening__sleep"
              label={t("listening.sleepIn")}
              showLabel
              value={narration.sleep}
              options={sleepChips}
              onChange={(minutes) => {
                narration.sleepAfter(minutes);
                setChoosing(false);
              }}
            />
            {/* Out of the question without answering it. A listener who opened
              * this to look at it should not have to re-set the sleep they
              * already have to get their directions back. */}
            <Button tone="quiet" onClick={() => setChoosing(false)}>
              {t("action.done")}
            </Button>
          </>
        ) : (
          <>
            <Button
              tone="quiet"
              onClick={() => (narration.paused ? narration.resume() : narration.pause())}
            >
              {narration.paused ? t("action.resume") : t("action.pause")}
            </Button>
            {/* Whole sentences, which is what a listener loses and wants back —
              * and it is the same span the page is washing. */}
            <Button tone="quiet" onClick={() => narration.step(-1)}>
              {t("listening.back")}
            </Button>
            <Button tone="quiet" onClick={() => narration.step(1)}>
              {t("listening.forward")}
            </Button>
            {/* The speed, between the two words that change it. It is the same
              * arrangement the line always had; what it lacked was the
              * boundary that says the figure can be pressed and dragged. */}
            <Stepper
              className="listening__speed"
              label={t("listening.speed")}
              value={narration.rate}
              min={RATE.min}
              max={RATE.max}
              step={RATE.step}
              less={t("action.slower")}
              more={t("action.faster")}
              format={(rate) => rate.toFixed(1)}
              describe={(rate) => t("listening.speedSpoken", { rate: rate.toFixed(1) })}
              onChange={setRate}
            />
            <Button tone="quiet" onClick={() => setChoosing(true)}>
              {narration.sleep === null
                ? t("listening.sleep")
                : t("listening.sleepSet", { count: narration.sleep })}
            </Button>
            {/* The reader turned a page themselves, so the page stopped
              * following. It comes back when they say so and not before. */}
            {!narration.following && (
              <Button tone="quiet" onClick={narration.follow}>
                {t("listening.follow")}
              </Button>
            )}
            <Button tone="quiet" onClick={narration.stop}>
              {t("action.stop")}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}
