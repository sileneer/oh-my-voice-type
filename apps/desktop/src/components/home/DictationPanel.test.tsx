import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { mockSettings } from "../../lib/tauri-mock";
import { makeT } from "../../i18n";
import { DictationPanel } from "./DictationPanel";

const t = makeT("en");

function props(overrides: Partial<Parameters<typeof DictationPanel>[0]> = {}) {
  return {
    settings: structuredClone(mockSettings),
    apiStatus: {
      asr: { state: "ready" as const, profile_id: "asr", credential_id: "key", message: null },
      llm: { state: "ready" as const, profile_id: "llm", credential_id: "key", message: null },
    },
    session: "idle" as const,
    mode: "dictate" as const,
    targetLanguage: "English",
    level: 0,
    paused: false,
    locale: "en" as const,
    t,
    onModeChange: vi.fn(),
    onTargetChange: vi.fn(),
    onStart: vi.fn(),
    onCancel: vi.fn(),
    onOpenHotkeys: vi.fn(),
    onTranslateSelection: vi.fn(),
    onLanguageChange: vi.fn(),
    onToneChange: vi.fn(),
    ...overrides,
  };
}

describe("DictationPanel", () => {
  it("blocks translation until the LLM is ready", () => {
    const panelProps = props({
      mode: "translate",
      apiStatus: {
        asr: { state: "ready", profile_id: "asr", credential_id: "key", message: null },
        llm: { state: "missing_key", profile_id: "llm", credential_id: null, message: null },
      },
    });
    const { rerender } = render(<DictationPanel {...panelProps} />);
    expect(screen.getByRole("button", { name: "Start translating" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Translate selected text" })).toBeDisabled();
    expect(screen.getByText("Translation requires a working LLM provider.")).toBeInTheDocument();

    rerender(<DictationPanel {...props({ mode: "translate" })} />);
    expect(screen.getByRole("button", { name: "Start translating" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Translate selected text" })).toBeEnabled();
  });

  it("shows the hotkey for the selected mode and links to its settings", async () => {
    const user = userEvent.setup();
    const panelProps = props();
    render(<DictationPanel {...panelProps} />);
    expect(screen.getByText("Right Alt")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Change hotkeys/ }));
    expect(panelProps.onOpenHotkeys).toHaveBeenCalledOnce();
  });

  it("keeps the saved translation target selectable", () => {
    render(<DictationPanel {...props({ mode: "translate", targetLanguage: "English" })} />);
    expect(screen.getByRole("combobox", { name: "Translate to" })).toHaveTextContent("English");
  });

  it("finds a translation target by typing", async () => {
    const user = userEvent.setup();
    const panelProps = props({ mode: "translate" });
    render(<DictationPanel {...panelProps} />);

    await user.click(screen.getByRole("combobox", { name: "Translate to" }));
    await user.type(screen.getByPlaceholderText("Search languages…"), "Polski");
    await user.click(await screen.findByRole("option", { name: /Polski/ }));

    expect(panelProps.onTargetChange).toHaveBeenCalledWith("Polski");
  });

  it("finds a dictation language by typing", async () => {
    const user = userEvent.setup();
    const panelProps = props();
    render(<DictationPanel {...panelProps} />);

    await user.click(screen.getByRole("combobox", { name: "Dictation language" }));
    await user.type(screen.getByPlaceholderText("Search languages…"), "Deutsch");
    await user.click(await screen.findByRole("option", { name: /Deutsch/ }));

    expect(panelProps.onLanguageChange).toHaveBeenCalledWith("de-DE");
  });

  it("keeps the saved tone selectable next to the language", () => {
    render(<DictationPanel {...props()} />);
    // The mock stores a hand-written tone, not a preset; it must stay visible.
    expect(screen.getByRole("combobox", { name: "Tone" })).toHaveTextContent("Clear and natural");
  });

  it("quiets the start button while dictation is paused", () => {
    render(<DictationPanel {...props({ paused: true })} />);
    expect(screen.getByText("Paused")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Start dictating" })).toBeDisabled();
  });

  it("starts and cancels an active session", async () => {
    const user = userEvent.setup();
    const panelProps = props();
    const { rerender } = render(<DictationPanel {...panelProps} />);
    await user.click(screen.getByRole("button", { name: "Start dictating" }));
    expect(panelProps.onStart).toHaveBeenCalledOnce();

    const recordingProps = props({ session: "recording", level: 0.8 });
    rerender(<DictationPanel {...recordingProps} />);
    await user.click(screen.getByRole("button", { name: "Cancel and discard" }));
    expect(recordingProps.onCancel).toHaveBeenCalledOnce();
  });
});
