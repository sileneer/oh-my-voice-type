/** One searchable setting found in the mounted Settings panels. */
export interface SettingsSearchItem {
  id: string;
  /** Visible label, e.g. "Microphone". */
  label: string;
  /** Label plus hint text, used as the searchable body. */
  detail: string;
  /** Settings section the control lives in, e.g. "general". */
  section: string;
}

export interface SettingsSearchHit<T extends SettingsSearchItem> {
  item: T;
  score: number;
}

/**
 * Filter settings for a search box. Every whitespace-separated token must
 * appear somewhere; a hit in the label ranks far above a hit in hint text, and
 * a label that starts with the query wins outright. The sort is stable by
 * label so results do not jump between renders.
 */
export function searchSettings<T extends SettingsSearchItem>(
  items: readonly T[],
  query: string,
  limit = 12,
): Array<SettingsSearchHit<T>> {
  const needles = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (needles.length === 0) return [];
  const whole = needles.join(" ");
  const hits: Array<SettingsSearchHit<T>> = [];
  for (const item of items) {
    const label = item.label.toLowerCase();
    const detail = `${label} ${item.detail.toLowerCase()}`;
    if (!needles.every((needle) => detail.includes(needle))) continue;
    let score = 1;
    if (label === whole) score = 100;
    else if (label.startsWith(whole)) score = 80;
    else if (label.includes(whole)) score = 60;
    else if (needles.every((needle) => label.includes(needle))) score = 40;
    else if (label.includes(needles[0])) score = 20;
    hits.push({ item, score });
  }
  hits.sort((a, b) => b.score - a.score || a.item.label.localeCompare(b.item.label));
  return hits.slice(0, Math.max(0, limit));
}
