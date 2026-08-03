/* The line of directions shown while a rendered book is being listened to.
 * Given no rendered audio it stands aside for the live voice's shorter line.
 *
 * Speed is stated as a multiple of the voice's own pace: 1.0 is that pace, 1.4
 * is half again. */

import { useEffect, useMemo, useState } from "react";
import { Speech } from "./Speech";
import { useLang } from "../hooks/useLang";
import { SLEEPS, type NarrationState } from "../hooks/useNarration";
import type { SpeechState } from "../hooks/useSpeech";
import { Button, Choice, Stepper } from "./ui";
import "../styles/listening.css";

/** Mirrors useNarration's own RATE, and must stay equal to it: the hook offers
 * a step rather than a value to set, so the Stepper's range is stated here too,
 * and a wider range here would show a number the voice is not speaking at. */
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
  /** Whether the sleep is being chosen: momentary, and this line's own. */
  const [choosing, setChoosing] = useState(false);
  const running = narration.rendered && narration.listening;

  /** Null is no sleep at all, which is also what clears one already set. */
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

  /* The hook offers one step in either direction, not a value to set, so a drag
   * across the figure is walked there a step at a time. */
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
            <Button tone="quiet" onClick={() => narration.step(-1)}>
              {t("listening.back")}
            </Button>
            <Button tone="quiet" onClick={() => narration.step(1)}>
              {t("listening.forward")}
            </Button>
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
