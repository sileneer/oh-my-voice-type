/**
 * Activation keys the native hook can actually bind on this platform.
 * Offering the other platform's keys (e.g. "fn" on Windows) let users save a
 * key the backend then failed to install, leaving no working hotkey at all.
 * Must stay in sync with `parse_hotkey_key` (windows.rs) and the macOS
 * hotkey routing (`MacHotkey::start`: CGEventTap modifiers + the
 * IOHIDManager tap for "fn").
 */
const WINDOWS_HOTKEYS = ["right-alt", "right-ctrl", "left-alt", "left-ctrl", "f6", "f7", "f8", "f9", "f10"];
const MAC_HOTKEYS = ["right-opt", "right-cmd", "right-ctrl", "fn"];

export function isMacPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  return /mac/i.test(navigator.platform || navigator.userAgent);
}

/** Keys to offer, keeping any already-saved value visible so it is not silently replaced. */
export function hotkeyOptions(...current: Array<string | null | undefined>): string[] {
  const base = isMacPlatform() ? MAC_HOTKEYS : WINDOWS_HOTKEYS;
  const extra = current.filter((key): key is string => !!key && key !== "__none__" && !base.includes(key));
  return [...base, ...new Set(extra)];
}

export interface HotkeyBindings {
  dictate?: string | null;
  dictate_alt?: string | null;
  translate?: string | null;
  edit_selection?: string | null;
  ask?: string | null;
  notes?: string | null;
  translate_selection?: string | null;
  undo?: string | null;
  insert_last?: string | null;
  learn_selection?: string | null;
  recents?: string | null;
  pause?: string | null;
}

/**
 * The same key bound to two actions makes both hooks fire, so one start always
 * fails. Blank bindings are ignored, and the secondary dictation key counts
 * like any other.
 */
export function duplicateHotkey(hotkey: HotkeyBindings): string | null {
  const bound = [
    hotkey.dictate,
    hotkey.dictate_alt,
    hotkey.translate,
    hotkey.edit_selection,
    hotkey.ask,
    hotkey.notes,
    hotkey.translate_selection,
    hotkey.undo,
    hotkey.insert_last,
    hotkey.learn_selection,
    hotkey.recents,
    hotkey.pause,
  ].filter((key): key is string => typeof key === "string" && key.trim() !== "");
  return bound.find((key, index) => bound.indexOf(key) !== index) ?? null;
}
