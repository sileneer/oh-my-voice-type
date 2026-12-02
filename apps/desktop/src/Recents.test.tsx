import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { api } from "./lib/api";
import { installTauriMock } from "./lib/tauri-mock";
import Recents from "./Recents";

describe("Recents palette", () => {
  it("inserts the result chosen with the arrow keys", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const insert = vi.spyOn(api, "recentsInsert").mockResolvedValue(undefined);
    const hide = vi.spyOn(api, "recentsHide").mockResolvedValue(undefined);
    render(<Recents />);

    await screen.findByRole("listbox", { name: "Recent results" });
    const options = await screen.findAllByRole("option");
    expect(options.length).toBeGreaterThan(1);
    expect(options[0]).toHaveAttribute("aria-selected", "true");

    await user.keyboard("{ArrowDown}");
    expect(screen.getAllByRole("option")[1]).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(insert).toHaveBeenCalledTimes(1));
    const chosen = screen.getAllByRole("option")[1].id.replace("recents-option-", "");
    expect(insert).toHaveBeenCalledWith(chosen);

    await user.keyboard("{Escape}");
    expect(hide).toHaveBeenCalled();
  });

  it("pins a result without opening History", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<Recents />);

    const pins = await screen.findAllByRole("button", { name: "Pin result" });
    await user.click(pins[0]);

    await waitFor(() => expect(screen.getAllByRole("button", { name: "Unpin result" })[0]).toHaveAttribute("aria-pressed", "true"));
  });

  it("deletes a result and puts it back with undo", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<Recents />);

    const before = (await screen.findAllByRole("option")).length;
    const first = screen.getAllByRole("option")[0];
    await user.click(within(first).getByRole("button", { name: "Delete result" }));

    await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(before - 1));
    expect(screen.getByText("Result deleted.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Undo" }));

    await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(before));
  });

  it("narrows the list with the search box", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<Recents />);

    await screen.findAllByRole("option");
    await user.type(screen.getByRole("textbox", { name: "Search all history…" }), "zzz-no-match");

    expect(await screen.findByText("No takes match “zzz-no-match”.")).toBeInTheDocument();
  });

  it("finds an older take outside the recent list", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<Recents />);

    await screen.findAllByRole("option");
    expect(screen.queryByText("Quarterly planning notes for the design team.")).not.toBeInTheDocument();

    await user.type(screen.getByRole("textbox", { name: "Search all history…" }), "quarterly");

    expect(await screen.findByText("Quarterly planning notes for the design team.", {}, { timeout: 3000 })).toBeInTheDocument();
  });
});
