/** Short, locale-aware timestamp: "Today 13:45", "Yesterday 07:45", or a date. */
export function formatWhen(ms: number, locale: string, now: Date = new Date()): string {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "";
  const time = date.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const dayOffset = Math.floor((ms - startOfToday) / 86_400_000);
  if (dayOffset === 0 || dayOffset === -1) {
    const day = new Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(dayOffset, "day");
    return `${day.charAt(0).toLocaleUpperCase(locale)}${day.slice(1)} ${time}`;
  }
  const sameYear = date.getFullYear() === now.getFullYear();
  const day = date.toLocaleDateString(locale, sameYear
    ? { month: "short", day: "numeric" }
    : { year: "numeric", month: "short", day: "numeric" });
  return `${day} ${time}`;
}

/** Typing and speaking speeds behind the "time saved" estimate, in words per minute. */
export const TYPING_WPM = 40;
export const SPEAKING_WPM = 150;

/** Minutes saved by speaking `words` instead of typing them (never negative). */
export function minutesSaved(words: number): number {
  if (!Number.isFinite(words) || words <= 0) return 0;
  return words / TYPING_WPM - words / SPEAKING_WPM;
}

/** Local midnight of `now`, in Unix milliseconds. */
export function startOfLocalDay(now: Date = new Date()): number {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
}
