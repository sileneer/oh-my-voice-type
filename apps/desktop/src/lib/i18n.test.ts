import { describe, expect, it } from "vitest";
import { dictationLanguages, translationTargets } from "../i18n";

describe("language options", () => {
  it("offers more than a hundred translation targets without duplicates", () => {
    const targets = translationTargets();
    expect(targets.length).toBeGreaterThanOrEqual(100);
    expect(new Set(targets).size).toBe(targets.length);
  });

  it("keeps a saved custom translation target selectable", () => {
    expect(translationTargets("Klingon")[0]).toBe("Klingon");
    // A value that is already in the list is not duplicated.
    expect(translationTargets("English")[0]).toBe("English");
    expect(translationTargets("  ")).toEqual(translationTargets());
  });

  it("offers dictation languages with unique codes", () => {
    expect(dictationLanguages.length).toBeGreaterThanOrEqual(35);
    expect(new Set(dictationLanguages.map((language) => language.code)).size).toBe(dictationLanguages.length);
    expect(dictationLanguages.every((language) => language.native.trim() !== "")).toBe(true);
  });
});
