/**
 * Formats a blog post's front-matter date for display, for example
 * "28 November 2026". Front-matter dates are UTC midnight, so formatting in
 * UTC keeps the server-rendered and the hydrated text identical in every time
 * zone.
 */
export function formatPostDate(value: string | Date): string {
  return new Date(value).toLocaleDateString("en-GB", {
    day: "numeric",
    month: "long",
    year: "numeric",
    timeZone: "UTC",
  });
}

/** Returns a post date as `YYYY-MM-DD`, for sorting and `<time datetime>`. */
export function isoPostDate(value: string | Date): string {
  return new Date(value).toISOString().slice(0, 10);
}
