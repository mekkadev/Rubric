/* The line of furniture that shows while the book is being read aloud.
 *
 * It exists only while a voice is speaking, and it says only what a reader
 * needs while listening: where the voice has got to, and the four things they
 * might want to do about it. No transport, no waveform, no icons — the
 * antecedent is the line of directions at the foot of a page of music, not a
 * media player. */

import type { SpeechState } from "../hooks/useSpeech";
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

export function Speech({ speech, lang = null }: SpeechProps) {
  if (!speech.speaking) return null;
  const pace = `${speech.rate} words a minute`;

  return (
    <div className="speech" role="group" aria-label="Reading aloud">
      <p className="speech__line" lang={speech.voice?.lang ?? lang ?? undefined}>
        {opening(speech.sentence?.text ?? "")}
      </p>
      <div className="speech__actions">
        <button
          className="speech__action furniture"
          onClick={() => (speech.paused ? speech.resume() : speech.pause())}
        >
          {speech.paused ? "Resume" : "Pause"}
        </button>
        <button className="speech__action furniture" title={pace} onClick={speech.faster}>
          Faster
        </button>
        <button className="speech__action furniture" title={pace} onClick={speech.slower}>
          Slower
        </button>
        <button className="speech__action furniture" onClick={speech.stop}>
          Stop
        </button>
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
