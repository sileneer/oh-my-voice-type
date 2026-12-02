import { describe, expect, it } from "vitest";
import { buildHistoryCsv, buildHistoryMarkdown, countWords, diffWords, formatBytes, formatWhen, highlightParts, minutesSaved, startOfLocalDay } from "./format";

const now = new Date(2026, 10, 26, 15, 0);

describe("countWords", () => {
  it("counts across scripts the way Home statistics do", () => {
    expect(countWords("Hello, world.")).toBe(2);
    expect(countWords("don't stop-gap")).toBe(2);
    expect(countWords("用Rust写的3个工具")).toBe(8);
    expect(countWords("  ")).toBe(0);
    expect(countWords("")).toBe(0);
  });
});

describe("formatWhen", () => {
  it("names today and yesterday", () => {
    expect(formatWhen(new Date(2026, 10, 26, 13, 45).getTime(), "en", now)).toMatch(/^Today 0?1:45|^Today 13:45/);
    expect(formatWhen(new Date(2026, 10, 25, 7, 5).getTime(), "en", now)).toMatch(/^Yesterday /);
    expect(formatWhen(new Date(2026, 10, 26, 9, 0).getTime(), "zh-CN", now)).toMatch(/^今天 /);
  });

  it("shows the year only for older entries", () => {
    expect(formatWhen(new Date(2026, 9, 3, 9, 0).getTime(), "en", now)).toMatch(/^Oct 3 /);
    expect(formatWhen(new Date(2025, 9, 3, 9, 0).getTime(), "en", now)).toMatch(/2025/);
  });
});

describe("formatBytes", () => {
  it("picks a readable unit and drops needless decimals", () => {
    expect(formatBytes(0, "en")).toBe("0 B");
    expect(formatBytes(512, "en")).toBe("512 B");
    expect(formatBytes(1536, "en")).toBe("1.5 KB");
    expect(formatBytes(1024 * 1024, "en")).toBe("1 MB");
    expect(formatBytes(12.34 * 1024 * 1024, "en")).toBe("12.3 MB");
    expect(formatBytes(-5, "en")).toBe("0 B");
  });
});

describe("buildHistoryMarkdown", () => {
  it("writes a readable markdown backup", () => {
    const markdown = buildHistoryMarkdown(
      [
        {
          created_at_ms: new Date(2026, 10, 26, 12, 30).getTime(),
          mode: "ask",
          app_name: "Slack",
          target_language: "English",
          raw_text: "raw request",
          final_text: "First line\nSecond line",
        },
        {
          created_at_ms: new Date(2026, 10, 25, 9, 0).getTime(),
          mode: "dictate",
          app_name: null,
          raw_text: "hello world",
          final_text: "Hello, world.",
        },
      ],
      { locale: "en", modeLabel: (mode) => (mode === "ask" ? "Ask" : "Dictate"), now },
    );
    expect(markdown).toContain("# oh-my-voice-type history");
    expect(markdown).toContain("Ask · Slack · → English");
    expect(markdown).toContain("First line\nSecond line");
    expect(markdown).toContain("Hello, world.");
    expect(markdown.indexOf("First line")).toBeLessThan(markdown.indexOf("Hello, world."));
  });
});

describe("buildHistoryCsv", () => {
  it("quotes commas, quotes and newlines and keeps every column", () => {
    const csv = buildHistoryCsv(
      [
        {
          created_at_ms: new Date(2026, 10, 26, 12, 30).getTime(),
          mode: "dictate",
          app_name: "Slack, work",
          target_language: null,
          delivery_status: "inserted",
          raw_text: 'he said "hi"',
          final_text: "He said, \"hi\"\nthen left.",
        },
      ],
      { modeLabel: () => "Dictate" },
    );
    expect(csv.startsWith("\uFEFFcreated_at,mode,app,target_language,delivery,final_text,raw_text\r\n")).toBe(true);
    expect(csv).toContain('"Slack, work"');
    expect(csv).toContain('"He said, ""hi""');
    expect(csv).toContain('"he said ""hi"""');
    expect(csv.endsWith("\r\n")).toBe(true);
  });
});

describe("diffWords", () => {
  it("marks words cleanup replaced", () => {
    const diff = diffWords("we use cube cronets daily", "We use Kubernetes daily.");
    const removed = diff.before.filter((part) => part.changed).map((part) => part.text).join("");
    const added = diff.after.filter((part) => part.changed).map((part) => part.text).join("");
    expect(removed).toContain("cube");
    expect(removed).toContain("cronets");
    expect(added).toContain("Kubernetes");
  });

  it("leaves identical text unmarked", () => {
    const diff = diffWords("same text", "same text");
    expect(diff.before.every((part) => !part.changed)).toBe(true);
    expect(diff.after.every((part) => !part.changed)).toBe(true);
  });
});

describe("highlightParts", () => {
  it("marks every literal match and keeps the original casing", () => {
    const text = "Ship the release notes, Release soon.";
    const parts = highlightParts(text, "release");
    expect(parts.filter((part) => part.match).map((part) => part.text)).toEqual(["release", "Release"]);
    expect(parts.map((part) => part.text).join("")).toBe(text);
  });

  it("treats regex characters literally and ignores a blank query", () => {
    expect(highlightParts("cost (usd) 5", "(usd)").filter((part) => part.match).map((part) => part.text)).toEqual(["(usd)"]);
    expect(highlightParts("hello", "  ")).toEqual([{ text: "hello", match: false }]);
    expect(highlightParts("", "hello")).toEqual([{ text: "", match: false }]);
  });
});

describe("minutesSaved", () => {
  it("estimates typing minus speaking time", () => {
    expect(minutesSaved(0)).toBe(0);
    expect(minutesSaved(-5)).toBe(0);
    expect(minutesSaved(600)).toBeCloseTo(11, 5);
  });

  it("finds local midnight", () => {
    expect(startOfLocalDay(now)).toBe(new Date(2026, 10, 26).getTime());
  });
});
