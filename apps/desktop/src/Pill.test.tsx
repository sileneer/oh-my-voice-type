import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const listeners: Record<string, ((payload: never) => void) | undefined> = {};
const calls = { stop: 0, cancel: 0 };

vi.mock("./lib/api", () => ({
  api: {
    getSettings: async () => ({
      ui: { locale: "en", theme: "light" },
      audio: { max_recording_seconds: 60 },
    }),
    pillHide: async () => undefined,
    cancel: async () => { calls.cancel += 1; },
    stop: async () => { calls.stop += 1; },
  },
  events: {
    onSettingsChanged: async (callback: (payload: never) => void) => { listeners.settings = callback; return () => undefined; },
    onSessionState: async (callback: (payload: never) => void) => { listeners.state = callback; return () => undefined; },
    onSessionLevel: async (callback: (payload: never) => void) => { listeners.level = callback; return () => undefined; },
    onSessionOutcome: async (callback: (payload: never) => void) => { listeners.outcome = callback; return () => undefined; },
    onSessionWarning: async (callback: (payload: never) => void) => { listeners.warning = callback; return () => undefined; },
    onPendingRecovered: async (callback: (payload: never) => void) => { listeners.recovered = callback; return () => undefined; },
  },
}));

import Pill from "./Pill";

const emitState = (state: string, extra: Record<string, unknown> = {}) =>
  act(() => { listeners.state?.({ state, mode: "dictate", session_id: "s1", ...extra } as never); });

describe("Pill", () => {
  afterEach(() => {
    vi.useRealTimers();
    calls.stop = 0;
    calls.cancel = 0;
    for (const key of Object.keys(listeners)) delete listeners[key];
  });

  it("counts down the last seconds before the recording limit", async () => {
    vi.useFakeTimers();
    render(<Pill />);
    await act(async () => {});

    emitState("recording");
    act(() => { vi.advanceTimersByTime(45_000); });

    expect(screen.getByText(/0:15 left/)).toBeInTheDocument();
  });

  it("keeps the full timer while there is plenty of time", async () => {
    vi.useFakeTimers();
    render(<Pill />);
    await act(async () => {});

    emitState("recording");
    act(() => { vi.advanceTimersByTime(10_000); });

    expect(screen.getByText(/00:10/)).toBeInTheDocument();
    expect(screen.queryByText(/left/)).not.toBeInTheDocument();
  });

  it("shows which part of a long take is being transcribed", async () => {
    render(<Pill />);
    await act(async () => {});

    emitState("processing", { part: 2, parts: 3 });

    expect(screen.getByText(/Transcribing part 2 of 3/)).toBeInTheDocument();
  });

  it("surfaces a recording warning without the main window", async () => {
    vi.useFakeTimers();
    render(<Pill />);
    await act(async () => {});

    emitState("recording");
    act(() => { listeners.warning?.("No microphone activity for 3 seconds — check the input device." as never); });

    expect(screen.getByText(/No microphone activity/)).toBeInTheDocument();
    act(() => { vi.advanceTimersByTime(8_100); });
    expect(screen.queryByText(/No microphone activity/)).not.toBeInTheDocument();
    expect(screen.getByText(/Listening/)).toBeInTheDocument();
  });

  it("reports a take recovered in the background", async () => {
    render(<Pill />);
    await act(async () => {});

    act(() => { listeners.recovered?.({ final_text: "Recovered text", mode: "dictate", in_history: true } as never); });

    expect(screen.getByText("Recovered · saved to History")).toBeInTheDocument();
  });

  it("does not claim History for an app kept out of it", async () => {
    render(<Pill />);
    await act(async () => {});

    act(() => { listeners.recovered?.({ final_text: "Private text", mode: "dictate", in_history: false } as never); });

    expect(screen.getByText("Recovered · waiting in History")).toBeInTheDocument();
  });

  it("finishes the take from the pill without the hotkey", async () => {
    render(<Pill />);
    await act(async () => {});

    emitState("recording");
    fireEvent.click(screen.getByRole("button", { name: "Stop and transcribe" }));

    expect(calls.stop).toBe(1);
    expect(calls.cancel).toBe(0);
    expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
  });
});
