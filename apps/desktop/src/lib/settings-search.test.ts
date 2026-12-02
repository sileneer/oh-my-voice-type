import { describe, expect, it } from "vitest";
import { searchSettings, type SettingsSearchItem } from "./settings-search";

const items: SettingsSearchItem[] = [
  { id: "1", label: "Microphone", detail: "Microphone Choose the input device to record from.", section: "general" },
  { id: "2", label: "Pause dictation", detail: "Pause dictation Refuse to start voice input while this app is in front.", section: "personalization" },
  { id: "3", label: "Keep audio recordings", detail: "Keep audio recordings Save the WAV file next to each history entry.", section: "privacy" },
  { id: "4", label: "Microphone test", detail: "Microphone test Records a moment with the selected microphone.", section: "general" },
  { id: "5", label: "History retention", detail: "History retention Delete old dictations automatically.", section: "privacy" },
];

describe("searchSettings", () => {
  it("returns nothing for an empty query", () => {
    expect(searchSettings(items, "   ")).toEqual([]);
  });

  it("matches labels and hint text case-insensitively", () => {
    expect(searchSettings(items, "MIC").map((hit) => hit.item.id)).toContain("1");
    expect(searchSettings(items, "wav").map((hit) => hit.item.id)).toEqual(["3"]);
  });

  it("requires every token to match", () => {
    expect(searchSettings(items, "microphone keep")).toEqual([]);
    expect(searchSettings(items, "microphone test").map((hit) => hit.item.id)).toEqual(["4"]);
  });

  it("ranks a label hit above a hint-only hit", () => {
    // "Pause dictation" is the label; the microphone hint also contains
    // "pause"? No: the ranking case here is the exact label first.
    const ranked = searchSettings(items, "dictation");
    expect(ranked[0]?.item.id).toBe("2");
  });

  it("puts an exact label match first and respects the limit", () => {
    expect(searchSettings(items, "Microphone")[0]?.item.id).toBe("1");
    expect(searchSettings(items, "e", 2)).toHaveLength(2);
  });
});
