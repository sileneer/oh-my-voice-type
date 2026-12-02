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

/** Markdown backup of history entries, kept in the order they were passed. */
export function buildHistoryMarkdown(
  entries: Array<{ created_at_ms: number; mode: string; app_name?: string | null; final_text: string; raw_text: string; target_language?: string | null }>,
  options: { locale: string; modeLabel: (mode: string) => string; now?: Date },
): string {
  const now = options.now ?? new Date();
  const lines = [
    "# oh-my-voice-type history",
    "",
    `Exported ${now.toLocaleString(options.locale)}`,
    "",
  ];
  for (const entry of entries) {
    const parts = [
      new Date(entry.created_at_ms).toLocaleString(options.locale),
      options.modeLabel(entry.mode),
    ];
    if (entry.app_name) parts.push(entry.app_name);
    if (entry.target_language) parts.push(`→ ${entry.target_language}`);
    lines.push(`## ${parts.join(" · ")}`, "", entry.final_text || entry.raw_text, "");
  }
  return `${lines.join("\n").trimEnd()}\n`;
}

/** RFC 4180 quoting: commas, quotes and line breaks force a quoted field. */
function csvField(value: string): string {
  return /[",\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

/**
 * The same history as a spreadsheet. Timestamps are ISO so sorting works in
 * any locale, and the BOM lets Excel on Windows show CJK text correctly.
 */
export function buildHistoryCsv(
  entries: Array<{
    created_at_ms: number;
    mode: string;
    app_name?: string | null;
    final_text: string;
    raw_text: string;
    target_language?: string | null;
    delivery_status?: string | null;
  }>,
  options: { modeLabel: (mode: string) => string },
): string {
  const rows: string[][] = [
    ["created_at", "mode", "app", "target_language", "delivery", "final_text", "raw_text"],
    ...entries.map((entry) => [
      new Date(entry.created_at_ms).toISOString(),
      options.modeLabel(entry.mode),
      entry.app_name ?? "",
      entry.target_language ?? "",
      entry.delivery_status ?? "",
      entry.final_text,
      entry.raw_text,
    ]),
  ];
  return `\uFEFF${rows.map((row) => row.map(csvField).join(",")).join("\r\n")}\r\n`;
}
