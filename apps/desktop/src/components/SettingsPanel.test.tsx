import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { api } from "../lib/api";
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
});
