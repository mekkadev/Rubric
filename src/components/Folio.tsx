/* The folio: what is left of the chapter, a hairline, and the page number. */

export function Folio({ page, minutes }: { page: number; minutes: number }) {
  return (
    <footer className="folio">
      <span>{remaining(minutes)}</span>
      <span className="folio__number">
        <span className="folio__rule" aria-hidden="true" />
        <span className="tnum">{page}</span>
      </span>
    </footer>
  );
}

function remaining(minutes: number): string {
  if (minutes < 1) return "less than a minute left in this chapter";
  if (minutes === 1) return "about a minute left in this chapter";
  return `about ${minutes} minutes left in this chapter`;
}
