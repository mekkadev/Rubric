/* Asking the reading page to move while it is already on screen. App's View
 * union addresses a book by id and nothing finer, so navigating to the book
 * already open re-renders nothing. Writing the position through the engine
 * covers a Reader about to mount; this covers one already reading. */

export interface Jump {
  bookId: string;
  chapter: number;
  /** Character offset into the chapter's visible text. */
  offset: number;
}

type Listener = (jump: Jump) => void;

const listeners = new Set<Listener>();

/** Ask an open reading page to move. Silent if none is listening. */
export function jumpTo(jump: Jump): void {
  for (const listener of [...listeners]) listener(jump);
}

export function onJump(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
