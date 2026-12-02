import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { api, type Settings } from "../lib/api";
import { installTauriMock } from "../lib/tauri-mock";
import { makeT } from "../i18n";
import SettingsPanel from "./SettingsPanel";

const ready = {
  state: "ready" as const,
  profile_id: "profile",
  credential_id: "credential",
  message: null,
};

describe("SettingsPanel", () => {
  it("previews the saved cleanup pipeline on sample text", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const settings = await api.getSettings();
    render(
      <SettingsPanel
        settings={settings}
        apiStatus={{ asr: ready, llm: ready }}
        t={makeT("en")}
        locale="en"
        onSave={async () => {}}
        onError={() => {}}
        onChanged={async () => {}}
        onApiStatusChanged={async () => {}}
        section={{ id: "personalization", nonce: 0 }}
      />,
    );

    const sample = await screen.findByRole("textbox", { name: "Preview the result" });
    await user.type(sample, "uh so the meeting is like moved to three, you know");
    await user.click(screen.getByRole("button", { name: "Preview" }));

    expect(await screen.findByText("So the meeting is moved to three.")).toBeInTheDocument();
  });

  it("turns automatic take recovery off from Privacy", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const settings = await api.getSettings();
    const saved: Settings[] = [];
    render(
      <SettingsPanel
        settings={settings}
        apiStatus={{ asr: ready, llm: ready }}
        t={makeT("en")}
        locale="en"
        onSave={async (next) => { saved.push(next); }}
        onError={() => {}}
        onChanged={async () => {}}
        onApiStatusChanged={async () => {}}
        section={{ id: "privacy", nonce: 0 }}
      />,
    );

    const toggle = await screen.findByRole("switch", { name: "Recover interrupted takes automatically" });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    // Every section keeps its own Save button mounted, so scope to Privacy.
    const privacy = document.querySelector<HTMLElement>('[data-section="privacy"]');
    expect(privacy).not.toBeNull();
    await user.click(within(privacy as HTMLElement).getByRole("button", { name: "Save settings" }));

    expect(saved[saved.length - 1]?.history.auto_recover_pending).toBe(false);
  });
});
