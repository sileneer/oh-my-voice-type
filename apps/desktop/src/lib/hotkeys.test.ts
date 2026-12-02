import { describe, expect, it } from "vitest";
import { duplicateHotkey, type HotkeyBindings } from "./hotkeys";

const base: HotkeyBindings = {
  dictate: "right-alt",
  dictate_alt: null,
  translate: "f8",
  edit_selection: "f9",
  ask: "f10",
  notes: "f7",
  translate_selection: "f6",
  undo: "",
};

describe("duplicateHotkey", () => {
  it("ignores unbound keys", () => {
    expect(duplicateHotkey(base)).toBeNull();
  });

  it("flags a key bound to two actions", () => {
    expect(duplicateHotkey({ ...base, dictate_alt: "right-alt" })).toBe("right-alt");
    expect(duplicateHotkey({ ...base, undo: "f8" })).toBe("f8");
    expect(duplicateHotkey({ ...base, learn_selection: "f8" })).toBe("f8");
    expect(duplicateHotkey({ ...base, pause: "f8" })).toBe("f8");
  });

  it("accepts a learn-selection key of its own", () => {
    expect(duplicateHotkey({ ...base, learn_selection: "f11" })).toBeNull();
  });

  it("accepts a secondary dictation key of its own", () => {
    expect(duplicateHotkey({ ...base, dictate_alt: "right-ctrl" })).toBeNull();
  });
});
