import type { MessageKey } from "../i18n";

/**
 * One-click tones for the free-form default-tone field. The stored value is
 * the instruction itself, so editing the text keeps working as before.
 */
export const TONE_PRESETS: ReadonlyArray<{ key: MessageKey; value: string }> = [
  { key: "settings.tonePreset.professional", value: "Professional, polished, and concise." },
  { key: "settings.tonePreset.friendly", value: "Warm, friendly, and conversational." },
  { key: "settings.tonePreset.direct", value: "Direct and to the point, with no small talk." },
  { key: "settings.tonePreset.detailed", value: "Thorough and specific, with concrete details." },
];
