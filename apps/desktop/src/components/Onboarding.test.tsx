import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Settings } from "@/lib/api";
import { installTauriMock, mockSettings } from "@/lib/tauri-mock";
import { makeT } from "@/i18n";
import Onboarding from "./Onboarding";

const ready = {
  state: "ready" as const,
  profile_id: "profile",
  credential_id: "credential",
  message: null,
};

describe("Onboarding", () => {
  it("checks the microphone before finishing setup", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const onSave = vi.fn(async (_settings: Settings) => {});
    render(
      <Onboarding
        settings={structuredClone(mockSettings)}
        permissions={{ microphone: "granted" }}
        apiStatus={{ asr: ready, llm: ready }}
        locale="en"
        t={makeT("en")}
        onOpenSettings={() => {}}
        onRefreshPermissions={() => {}}
        onChanged={async () => {}}
        onSave={onSave}
        onFinish={() => {}}
      />,
    );

    const next = () => user.click(screen.getByRole("button", { name: "Continue" }));
    await next(); // welcome -> provider
    // AI cleanup is offered in the same step and shows the active profile.
    expect(screen.getByText("AI cleanup (optional)")).toBeInTheDocument();
    expect(screen.getByText("AI cleanup uses DeepSeek.")).toBeInTheDocument();
    await next(); // provider -> permissions
    await next(); // permissions -> microphone check

    expect(screen.getByRole("heading", { name: "Microphone check" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Test microphone" }));
    expect(await screen.findByText("Good signal — the microphone is picking up sound.")).toBeInTheDocument();

    await next(); // microphone -> hotkey
    await next(); // hotkey -> finish
    await user.click(screen.getByRole("button", { name: "Finish setup" }));

    expect(onSave).toHaveBeenCalledTimes(1);
    const saved = onSave.mock.calls[0][0];
    expect(saved.ui.onboarding_completed).toBe(true);
  });
});
