import { useCallback, useEffect, useState } from "react";
import { api, type HistoryStats, type SessionState } from "@/lib/api";
import type { Locale, TFunc } from "@/i18n";
import { minutesSaved, startOfLocalDay } from "@/lib/format";

/** Usage totals over the saved history: words, sessions and an estimate of time saved. */
export function UsageStats({ session, locale, t }: { session: SessionState; locale: Locale; t: TFunc }) {
  const [stats, setStats] = useState<HistoryStats | null>(null);
  const load = useCallback(async () => {
    try { setStats(await api.historyStats(startOfLocalDay())); } catch { setStats(null); }
  }, []);
  // Reload whenever a session ends (the state changes back to idle).
  useEffect(() => { if (session === "idle") void load(); }, [load, session]);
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
    </section>
  );
}
