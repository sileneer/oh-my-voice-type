/** Short, locale-aware timestamp: "Today 13:45", "Yesterday 07:45", or a date. */
export function formatWhen(ms: number, locale: string, now: Date = new Date()): string {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "";
  const time = date.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  const thatDay = Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
  const dayOffset = Math.round((thatDay - today) / 86_400_000);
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

/** Short, locale-aware file size: "0 B", "512 B", "1.5 KB", "12.3 MB". */
export function formatBytes(bytes: number, locale: string): string {
  const units = ["B", "KB", "MB", "GB"];
  let value = Number.isFinite(bytes) ? Math.max(0, bytes) : 0;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  // Whole bytes and larger numbers read better without a decimal.
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value)} ${units[unit]}`;
}

/** Typing and speaking speeds behind the "time saved" estimate, in words per minute. */
export const TYPING_WPM = 40;
export const SPEAKING_WPM = 150;

/** Minutes saved by speaking `words` instead of typing them (never negative). */
export function minutesSaved(words: number): number {
  if (!Number.isFinite(words) || words <= 0) return 0;
  return words / TYPING_WPM - words / SPEAKING_WPM;
}

const CJK_CHAR = /[\u3040-\u30FF\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF]|[\u{20000}-\u{2FA1F}]/u;
const WORD_CHAR = /[\p{L}\p{N}]/u;

/**
 * Words in a transcript, mirroring the Rust `count_words` behind the Home
 * statistics: one word per CJK character, one per Latin/number run, with
 * apostrophes and hyphens allowed inside a word.
 */
export function countWords(text: string): number {
  let words = 0;
  let inWord = false;
  for (const char of text) {
    if (CJK_CHAR.test(char)) {
      words += 1;
      inWord = false;
    } else if (WORD_CHAR.test(char) || (inWord && (char === "'" || char === "’" || char === "-"))) {
      if (!inWord) {
        words += 1;
        inWord = true;
      }
    } else {
      inWord = false;
    }
  }
  return words;
}

/** Local midnight of `now`, in Unix milliseconds. */
export function startOfLocalDay(now: Date = new Date()): number {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
}

export interface HighlightPart {
  text: string;
  match: boolean;
}

/**
 * Split `text` into plain and matching parts for a history search. The match is
 * literal (regex characters are safe) and case-insensitive while the returned
 * text keeps its original casing.
 */
export function highlightParts(text: string, query: string): HighlightPart[] {
  const needle = query.trim();
  if (!needle || !text) return [{ text, match: false }];
  const haystack = text.toLowerCase();
  const lower = needle.toLowerCase();
  const parts: HighlightPart[] = [];
  let from = 0;
  for (;;) {
    const index = haystack.indexOf(lower, from);
    if (index < 0) break;
    if (index > from) parts.push({ text: text.slice(from, index), match: false });
    parts.push({ text: text.slice(index, index + needle.length), match: true });
    from = index + needle.length;
  }
  if (from < text.length) parts.push({ text: text.slice(from), match: false });
  return parts;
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

export type DiffPart = { text: string; changed: boolean };

const DIFF_TOKEN =
  /[\u3040-\u30ff\u3400-\u9fff\uf900-\ufaff]|[^\s\u3040-\u30ff\u3400-\u9fff\uf900-\ufaff]+|\s+/g;

/**
 * Word-level diff between the raw transcript and the cleaned text, so history
 * can show what AI cleanup actually changed. CJK characters are their own
 * tokens; everything else is split on whitespace. Large entries fall back to
 * unchanged text instead of allocating a quadratic table.
 */
export function diffWords(before: string, after: string): { before: DiffPart[]; after: DiffPart[] } {
  const a = before.match(DIFF_TOKEN) ?? [];
  const b = after.match(DIFF_TOKEN) ?? [];
  const plain = () => ({
    before: [{ text: before, changed: false }],
    after: [{ text: after, changed: false }],
  });
  if (a.length * b.length > 250_000) return plain();

  const table: number[][] = Array.from({ length: a.length + 1 }, () =>
    new Array<number>(b.length + 1).fill(0),
  );
  for (let i = a.length - 1; i >= 0; i -= 1) {
    for (let j = b.length - 1; j >= 0; j -= 1) {
      table[i][j] = a[i] === b[j]
        ? table[i + 1][j + 1] + 1
        : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }

  const beforeParts: DiffPart[] = [];
  const afterParts: DiffPart[] = [];
  const push = (parts: DiffPart[], text: string, changed: boolean) => {
    const last = parts[parts.length - 1];
    if (last && last.changed === changed) last.text += text;
    else parts.push({ text, changed });
  };
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      push(beforeParts, a[i], false);
      push(afterParts, b[j], false);
      i += 1;
      j += 1;
    } else if (table[i + 1][j] >= table[i][j + 1]) {
      push(beforeParts, a[i], true);
      i += 1;
    } else {
      push(afterParts, b[j], true);
      j += 1;
    }
  }
  while (i < a.length) {
    push(beforeParts, a[i], true);
    i += 1;
  }
  while (j < b.length) {
    push(afterParts, b[j], true);
    j += 1;
  }
  return { before: beforeParts, after: afterParts };
}
