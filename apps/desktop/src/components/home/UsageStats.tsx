import { useCallback, useEffect, useState } from "react";
import { api, events, type DailyUsage, type HistoryStats, type SessionState, type UsageBreakdown } from "@/lib/api";
import type { Locale, MessageKey, TFunc } from "@/i18n";
import { minutesSaved, startOfLocalDay } from "@/lib/format";

const MODE_LABELS: Record<string, MessageKey> = {
  dictate: "home.mode.dictate",
  translate: "home.mode.translate",
  edit_selection: "home.mode.edit_selection",
  ask: "home.mode.ask",
  notes: "home.mode.notes",
};

/** Usage totals over the saved history: words, sessions and an estimate of time saved. */
export function UsageStats({ session, locale, t }: { session: SessionState; locale: Locale; t: TFunc }) {
  const [stats, setStats] = useState<HistoryStats | null>(null);
  const [daily, setDaily] = useState<DailyUsage[]>([]);
  const [breakdown, setBreakdown] = useState<UsageBreakdown | null>(null);
  const load = useCallback(async () => {
    try {
      const [next, days, buckets] = await Promise.all([
        api.historyStats(startOfLocalDay()),
        api.historyDaily(7),
        api.historyBreakdown(30),
      ]);
      setStats(next);
      setDaily(days);
      setBreakdown(buckets);
    } catch {
      setStats(null);
      setDaily([]);
      setBreakdown(null);
    }
  }, []);
  // Reload whenever a session ends, a quick action finishes, or a pending take recovers.
  useEffect(() => { if (session === "idle") void load(); }, [load, session]);
  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];
    const track = (promise: Promise<() => void>) => {
      void promise.then((u) => {
        if (active) unlisteners.push(u);
        else u();
      });
    };
    track(events.onSessionOutcome(() => void load()));
    track(events.onPendingChanged(() => void load()));
    return () => { active = false; unlisteners.forEach((u) => u()); };
  }, [load]);
  if (!stats || stats.sessions === 0) return null;

  const number = new Intl.NumberFormat(locale);
  const minutes = minutesSaved(stats.words);
  const saved = minutes >= 60
    ? t("home.stats.hours", { n: new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(minutes / 60) })
    : t("home.stats.minutes", { n: number.format(Math.round(minutes)) });
  const items = [
    { label: t("home.stats.words"), value: number.format(stats.words) },
    { label: t("home.stats.today"), value: t("home.stats.todayValue", { n: number.format(stats.words_since) }) },
    { label: t("home.stats.sessions"), value: number.format(stats.sessions) },
    { label: t("home.stats.saved"), value: saved, hint: t("home.stats.savedHint") },
  ];
  const busiest = Math.max(...daily.map((day) => day.sessions), 1);
  const weekday = new Intl.DateTimeFormat(locale, { weekday: "short" });
  return (
    <section className="mt-5 rounded-lg border border-border bg-card p-4" aria-label={t("home.stats.title")}>
      <h2 className="text-sm font-semibold">{t("home.stats.title")}</h2>
      <dl className="mt-3 grid grid-cols-2 gap-4 sm:grid-cols-4">
        {items.map((item) => (
          <div key={item.label} title={item.hint}>
            <dt className="text-xs text-muted-foreground">{item.label}</dt>
            <dd className="mt-1 text-lg font-semibold tabular-nums">{item.value}</dd>
          </div>
        ))}
      </dl>
      {daily.some((day) => day.sessions > 0) && (
        <div className="mt-4 border-t border-border pt-3">
          <p className="text-xs text-muted-foreground" id="usage-week-label">{t("home.stats.week")}</p>
          <div className="mt-2 flex h-16 items-end gap-1.5" role="img" aria-labelledby="usage-week-label">
            {daily.map((day) => (
              <div
                key={day.day}
                className="flex min-w-0 flex-1 flex-col items-center justify-end gap-1"
                title={t("home.stats.dayDetail", { day: day.day, n: number.format(day.sessions), words: number.format(day.words) })}
              >
                <div
                  className={`w-full rounded-sm ${day.sessions > 0 ? "bg-primary/70" : "bg-border"}`}
                  style={{ height: `${Math.max(3, Math.round((day.sessions / busiest) * 40))}px` }}
                />
                <span className="text-[10px] text-muted-foreground">{weekday.format(new Date(`${day.day}T00:00:00`))}</span>
              </div>
            ))}
          </div>
        </div>
      )}
      {breakdown && (breakdown.apps.length > 0 || breakdown.modes.length > 0) && (
        <div className="mt-4 grid gap-4 border-t border-border pt-3 sm:grid-cols-2">
          <div>
            <p className="text-xs text-muted-foreground">{t("home.stats.topApps")}</p>
            <ul className="mt-2 space-y-1.5">
              {breakdown.apps.map((bucket) => (
                <li key={bucket.name} className="flex items-baseline justify-between gap-3 text-sm">
                  <span className="truncate">{bucket.name}</span>
                  <span className="shrink-0 text-xs tabular-nums text-muted-foreground">{t("home.stats.sessionCount", { n: number.format(bucket.sessions) })}</span>
                </li>
              ))}
            </ul>
          </div>
          <div>
            <p className="text-xs text-muted-foreground">{t("home.stats.byMode")}</p>
            <ul className="mt-2 space-y-1.5">
              {breakdown.modes.map((bucket) => (
                <li key={bucket.name} className="flex items-baseline justify-between gap-3 text-sm">
                  <span className="truncate">{MODE_LABELS[bucket.name] ? t(MODE_LABELS[bucket.name]) : bucket.name}</span>
                  <span className="shrink-0 text-xs tabular-nums text-muted-foreground">{t("home.stats.sessionCount", { n: number.format(bucket.sessions) })}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </section>
  );
}
