import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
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

  it("can make one app send the message right after inserting", async () => {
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
        section={{ id: "personalization", nonce: 0 }}
      />,
    );

    // The mock's first app rule is Slack; the others are left alone.
    const boxes = await screen.findAllByRole("checkbox", { name: "Press Enter" });
    await user.click(boxes[0]);
    const personalization = document.querySelector<HTMLElement>('[data-section="personalization"]');
    expect(personalization).not.toBeNull();
    const dirtySave = within(personalization as HTMLElement)
      .getAllByRole("button", { name: "Save settings" })
      .find((button) => !(button as HTMLButtonElement).disabled);
    expect(dirtySave).toBeDefined();
    await user.click(dirtySave as HTMLElement);

    expect(saved[saved.length - 1]?.dictation.app_tones[0]?.press_enter).toBe(true);
    expect(saved[saved.length - 1]?.dictation.app_tones[1]?.press_enter).toBeUndefined();
  });

  it("imports a personalization pack and reloads the settings", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const settings = await api.getSettings();
    let reloaded = 0;
    render(
      <SettingsPanel
        settings={settings}
        apiStatus={{ asr: ready, llm: ready }}
        t={makeT("en")}
        locale="en"
        onSave={async () => {}}
        onError={() => {}}
        onChanged={async () => { reloaded += 1; }}
        onApiStatusChanged={async () => {}}
        section={{ id: "personalization", nonce: 0 }}
      />,
    );

    await user.click(await screen.findByRole("button", { name: "Import pack" }));

    // A successful import reloads the settings so the merged lists show up.
    await waitFor(() => expect(reloaded).toBe(1));
  });

  it("filters the personal dictionary to matching terms", async () => {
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

    // The dictionary loads asynchronously; wait for the first term.
    await screen.findByText("Qoder");
    await user.type(screen.getByRole("textbox", { name: "Filter terms" }), "web");

    expect(screen.getByText("WebView2")).toBeInTheDocument();
    expect(screen.queryByText("Qoder")).not.toBeInTheDocument();
    expect(screen.queryByText("standby power")).not.toBeInTheDocument();

    // Clearing the filter brings every term back.
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByText("Qoder")).toBeInTheDocument();
  });

  it("sorts the dictionary by name and shows how often a term was used", async () => {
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

    await screen.findByText("Qoder");
    expect(screen.getByText("7×")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Sort dictionary" }));
    const section = screen.getByText("Personal dictionary").closest("section");
    expect(section).not.toBeNull();
    const order = within(section as HTMLElement)
      .getAllByText(/^(Qoder|WebView2|standby power)$/)
      .map((node) => node.textContent);
    expect(order).toEqual(["Qoder", "standby power", "WebView2"]);
  });

  it("suggests apps you have dictated in for an app rule", async () => {
    installTauriMock();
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

    // The rule rows are labelled through a wrapping <label>, whose accessible
    // name also picks up the field's value, so locate the field by its list.
    const appName = await waitFor(() => {
      const input = document.querySelector<HTMLInputElement>('input[list="app-tone-suggestions"]');
      expect(input).not.toBeNull();
      return input as HTMLInputElement;
    });
    expect(appName).toBeInTheDocument();
    // The suggestions come from history, which loads asynchronously.
    await waitFor(() => {
      const options = Array.from(document.querySelectorAll<HTMLOptionElement>("#app-tone-suggestions option")).map((option) => option.value);
      expect(options).toContain("Slack");
      expect(options).toContain("Visual Studio Code");
    });
  });

  it("saves the clipboard-as-Ask-context preference", async () => {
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
        section={{ id: "modes", nonce: 0 }}
      />,
    );

    await user.click(await screen.findByRole("switch", { name: "Use the clipboard as Ask context" }));
    const modes = document.querySelector<HTMLElement>('[data-section="modes"]');
    expect(modes).not.toBeNull();
    const dirtySave = within(modes as HTMLElement)
      .getAllByRole("button", { name: "Save settings" })
      .find((button) => !(button as HTMLButtonElement).disabled);
    expect(dirtySave).toBeDefined();
    await user.click(dirtySave as HTMLElement);

    expect(saved[saved.length - 1]?.dictation.clipboard_context).toBe(true);
  });

  it("copies a redacted diagnostics snapshot", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const settings = await api.getSettings();
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(undefined);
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
        section={{ id: "about", nonce: 0 }}
      />,
    );

    await user.click(await screen.findByRole("button", { name: "Copy diagnostics" }));

    await waitFor(() => expect(copy).toHaveBeenCalledTimes(1));
    const text = copy.mock.calls[0][0];
    expect(text).toContain("oh-my-voice-type");
    expect(text).toContain("History:");
    expect(text).not.toMatch(/sk-|api[_ ]?key/i);
  });

  it("restores the default hotkeys", async () => {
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
        section={{ id: "modes", nonce: 0 }}
      />,
    );

    await user.click(await screen.findByRole("button", { name: "Reset hotkeys" }));
    await user.click(await screen.findByRole("button", { name: "Reset" }));

    const modes = document.querySelector<HTMLElement>('[data-section="modes"]');
    expect(modes).not.toBeNull();
    const dirtySave = within(modes as HTMLElement)
      .getAllByRole("button", { name: "Save settings" })
      .find((button) => !(button as HTMLButtonElement).disabled);
    expect(dirtySave).toBeDefined();
    await user.click(dirtySave as HTMLElement);

    expect(saved[saved.length - 1]?.hotkey).toEqual(await api.defaultHotkeys());
  });

  it("fills the notes outline from a preset", async () => {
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
        section={{ id: "modes", nonce: 0 }}
      />,
    );

    await user.click(await screen.findByRole("button", { name: "Meeting" }));
    expect(screen.getByRole("textbox", { name: "Notes outline" })).toHaveValue("Summary\nDecisions\nAction items");

    const modes = document.querySelector<HTMLElement>('[data-section="modes"]');
    expect(modes).not.toBeNull();
    const dirtySave = within(modes as HTMLElement)
      .getAllByRole("button", { name: "Save settings" })
      .find((button) => !(button as HTMLButtonElement).disabled);
    expect(dirtySave).toBeDefined();
    await user.click(dirtySave as HTMLElement);
    expect(saved[saved.length - 1]?.dictation.notes_template).toBe("Summary\nDecisions\nAction items");
  });
});
