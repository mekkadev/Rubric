/* The line of furniture that shows while a rendered book is being listened to.
 *
 * It is a line of directions at the foot of a page, not a transport bar: no
 * scrubber, no waveform, no elapsed and remaining, no icons. The antecedent is
 * the row of instructions under a stave — Pause, Back, Forward, Slower, Faster,
 * Sleep, Stop — and the sentence being spoken set beside them in the ink's own
 * muted tone, so a listener glancing at the page can see where the voice is
 * without reading instead of listening.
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

import { useEffect, useState } from "react";
import { Speech } from "./Speech";
import { SLEEPS, type NarrationState } from "../hooks/useNarration";
import type { SpeechState } from "../hooks/useSpeech";
import "../styles/listening.css";

export interface ListeningProps {
  narration: NarrationState;
  /** The live system voice, for a book whose audio has not been rendered. Left
   * out where the machine has no voice either, and then nothing is drawn. */
  speech?: SpeechState;
  /** The book's language, for the sentence shown. */
  lang?: string | null;
}

export function Listening({ narration, speech, lang = null }: ListeningProps) {
  /** Whether the sleep is being chosen. It is a momentary thing and belongs to
   * this line, not to the reading. */
  const [choosing, setChoosing] = useState(false);
  const running = narration.rendered && narration.listening;

  useEffect(() => {
    if (!running) setChoosing(false);
  }, [running]);

  // Nothing rendered for this chapter: the live voice, if there is one.
  if (!running) return speech ? <Speech speech={speech} lang={lang} /> : null;

  return (
    <div className="listening" role="group" aria-label="Listening">
      <p className="listening__line" lang={lang ?? undefined}>
        {narration.sentence?.text ?? ""}
      </p>

      <div className="listening__actions">
        {choosing ? (
          <>
            <span className="furniture listening__aside">Sleep in</span>
            {SLEEPS.map((minutes) => (
              <button
                key={minutes}
                type="button"
                className="furniture listening__action"
                onClick={() => {
                  narration.sleepAfter(minutes);
                  setChoosing(false);
                }}
              >
                <span className="tnum">{minutes}</span> minutes
              </button>
            ))}
            <button
              type="button"
              className="furniture listening__action"
              onClick={() => {
                narration.sleepAfter(null);
                setChoosing(false);
              }}
            >
              Not at all
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className="furniture listening__action"
              onClick={() => (narration.paused ? narration.resume() : narration.pause())}
            >
              {narration.paused ? "Resume" : "Pause"}
            </button>
            {/* Whole sentences, which is what a listener loses and wants back —
              * and it is the same span the page is washing. */}
            <button
              type="button"
              className="furniture listening__action"
              onClick={() => narration.step(-1)}
            >
              Back
            </button>
            <button
              type="button"
              className="furniture listening__action"
              onClick={() => narration.step(1)}
            >
              Forward
            </button>
            <button
              type="button"
              className="furniture listening__action"
              onClick={narration.slower}
            >
              Slower
            </button>
            <span className="furniture listening__rate tnum" aria-label="Speed">
              {narration.rate.toFixed(1)}
            </span>
            <button
              type="button"
              className="furniture listening__action"
              onClick={narration.faster}
            >
              Faster
            </button>
            <button
              type="button"
              className="furniture listening__action"
              onClick={() => setChoosing(true)}
            >
              {narration.sleep === null ? (
                "Sleep"
              ) : (
                <>
                  Sleep in <span className="tnum">{narration.sleep}</span>{" "}
                  {narration.sleep === 1 ? "minute" : "minutes"}
                </>
              )}
            </button>
            {/* The reader turned a page themselves, so the page stopped
              * following. It comes back when they say so and not before. */}
            {!narration.following && (
              <button
                type="button"
                className="furniture listening__action"
                onClick={narration.follow}
              >
                Follow
              </button>
            )}
            <button
              type="button"
              className="furniture listening__action"
              onClick={narration.stop}
            >
              Stop
            </button>
          </>
        )}
      </div>
    </div>
  );
}
