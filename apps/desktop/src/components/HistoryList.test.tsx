import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { installTauriMock } from "../lib/tauri-mock";
import { api } from "../lib/api";
import { countWords } from "../lib/format";
import { makeT } from "../i18n";
import HistoryList from "./HistoryList";

describe("HistoryList", () => {
  it("loads, filters, and paginates local history", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    expect(await screen.findByText("55 dictations stored locally")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Load more" })).toBeInTheDocument();

    await user.type(screen.getByRole("textbox", { name: "Search history…" }), "standby");
    expect(await screen.findByText("14 dictations stored locally")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Load more" })).not.toBeInTheDocument();
  });

  it("opens already filtered to the requested delivery status", async () => {
    installTauriMock();
    render(<HistoryList locale="en" t={makeT("en")} filter={{ delivery: "needs_review", nonce: 1 }} />);

    // The mock history has no needs-review rows, so the filtered count is zero
    // while the unfiltered list would show all 55.
    expect(await screen.findByText("0 dictations stored locally")).toBeInTheDocument();
  });

  it("explains why an interrupted session failed and removes it on discard", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    expect(await screen.findByText("Interrupted by restart")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Discard" })).toHaveLength(2);

    await user.click(screen.getAllByRole("button", { name: "Discard" })[0]);
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Discard" }));
    await waitFor(() => expect(screen.queryByText("Interrupted by restart")).not.toBeInTheDocument());
    expect(screen.getAllByRole("button", { name: "Discard" })).toHaveLength(1);
  });

  it("retries every interrupted session at once", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    expect(await screen.findByText("Interrupted by restart")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Retry all" }));

    await waitFor(() => expect(screen.queryByText("Interrupted by restart")).not.toBeInTheDocument());
    expect(screen.queryByRole("button", { name: "Retry all" })).not.toBeInTheDocument();
  });

  it("inserts a waiting result without retrying", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    expect(await screen.findByText("请把这段文字翻译成英文。")).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Insert now" })[0]);

    await waitFor(() => expect(screen.queryByText("请把这段文字翻译成英文。")).not.toBeInTheDocument());
    expect(screen.getByText("Check the deployment status.")).toBeInTheDocument();
  });

  it("pins every entry matching the filters at once", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.type(screen.getByRole("textbox", { name: "Search history…" }), "standby");
    await user.click(await screen.findByRole("button", { name: "Pin matched (14)" }));

    // The whole match is pinned, so the same search under "Pinned only" still
    // lists 14 rows and the bulk action flips to unpin.
    await user.click(screen.getByRole("button", { name: "Pinned only" }));
    expect(await screen.findByText("14 dictations stored locally")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Unpin matched (14)" })).toBeInTheDocument();
  });

  it("filters history by a custom date range", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.click(screen.getByRole("combobox", { name: "Date range" }));
    await user.click(await screen.findByRole("option", { name: "Custom range" }));

    // A range that is entirely ahead of the stored entries matches nothing.
    const day = 24 * 60 * 60 * 1000;
    const iso = (date: Date) => `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
    fireEvent.change(screen.getByLabelText("Start date"), { target: { value: iso(new Date(Date.now() + day)) } });
    fireEvent.change(screen.getByLabelText("End date"), { target: { value: iso(new Date(Date.now() + 7 * day)) } });

    expect(await screen.findByText("0 dictations stored locally")).toBeInTheDocument();
  });

  it("moves through the results with the arrow keys", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    const search = await screen.findByRole("textbox", { name: "Search history…" });
    await screen.findByText("55 dictations stored locally");
    await user.click(search);

    // Down from the search box enters the list; Escape returns to it.
    await user.keyboard("{ArrowDown}");
    const rows = document.querySelectorAll<HTMLButtonElement>("[data-history-row]");
    expect(rows.length).toBeGreaterThan(1);
    expect(document.activeElement).toBe(rows[0]);
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(rows[1]);
    await user.keyboard("{ArrowUp}");
    expect(document.activeElement).toBe(rows[0]);
    await user.keyboard("{ArrowUp}");
    expect(document.activeElement).toBe(search);
    await user.keyboard("{ArrowDown}{Escape}");
    expect(document.activeElement).toBe(search);
  });

  it("summarizes the entries matching the filters", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const insert = vi.spyOn(api, "insertGeneratedText").mockResolvedValue(undefined);
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.type(screen.getByRole("textbox", { name: "Search history…" }), "standby");
    await user.click(await screen.findByRole("button", { name: "Summarize (14)" }));

    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/Summary of 14 entries\./)).toBeInTheDocument();
    expect(within(dialog).getByText("Written by AI from the 14 entries matching the current filters. Nothing is stored.")).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "Insert summary" }));
    await waitFor(() => expect(insert).toHaveBeenCalledWith(expect.stringContaining("Summary of 14 entries.")));
  });

  it("highlights the search term in the list", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.type(screen.getByRole("textbox", { name: "Search history…" }), "standby");

    expect(await screen.findAllByText("standby", { selector: "mark" })).not.toHaveLength(0);
  });

  it("deletes only the entries matching the filters", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.type(screen.getByRole("textbox", { name: "Search history…" }), "standby");
    expect(await screen.findByText("14 dictations stored locally")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Delete matched (14)" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));

    expect(await screen.findByText("No records match these filters.")).toBeInTheDocument();
  });

  it("copies the matching entries as one text block", async () => {
    installTauriMock();
    const user = userEvent.setup();
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(undefined);
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.type(screen.getByRole("textbox", { name: "Search history…" }), "standby");
    expect(await screen.findByText("14 dictations stored locally")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Export" }));
    await user.click(await screen.findByRole("menuitem", { name: "Copy as text (14)" }));

    await waitFor(() => expect(copy).toHaveBeenCalledTimes(1));
    const text = copy.mock.calls[0][0];
    expect(text.split("\n\n")).toHaveLength(14);
    expect(text).toContain("standby power");
  });

  it("edits a stored transcript before reusing it", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.click(screen.getAllByRole("button", { name: "Details" })[0]);
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("button", { name: "Edit text" }));

    const editor = within(sheet).getByRole("textbox", { name: "Edit text" });
    await user.clear(editor);
    await user.type(editor, "Edited transcript");
    await user.click(within(sheet).getByRole("button", { name: "Save text" }));

    await waitFor(() => expect(sheet.textContent).toContain("Edited transcript"));
    expect(within(sheet).queryByRole("textbox", { name: "Edit text" })).not.toBeInTheDocument();
  });

  it("shows how many words the entry holds", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);
    const page = await api.historyList({ limit: 1, offset: 0 });
    const text = page.entries[0].final_text || page.entries[0].raw_text;

    await screen.findByText("55 dictations stored locally");
    await user.click(screen.getAllByRole("button", { name: "Details" })[0]);
    const sheet = await screen.findByRole("dialog");

    expect(within(sheet).getByText("Words")).toBeInTheDocument();
    expect(within(sheet).getByText(String(countWords(text)))).toBeInTheDocument();
  });

  it("reprocesses a transcript into notes as a new entry", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.click(screen.getAllByRole("button", { name: "Details" })[1]);
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("button", { name: "Reprocess transcript" }));
    await user.click(await screen.findByRole("menuitem", { name: "Turn into notes" }));

    await waitFor(() => expect(screen.getByText("56 dictations stored locally")).toBeInTheDocument());
    expect(sheet.textContent).toContain("· Notes");
  });

  it("rewrites a stored transcript in another tone", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.click(screen.getAllByRole("button", { name: "Details" })[0]);
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("button", { name: "Reprocess transcript" }));
    await user.click(await screen.findByRole("menuitem", { name: "Rewrite tone" }));
    await user.click(await screen.findByRole("button", { name: "Professional" }));

    await waitFor(() => expect(screen.getByText("56 dictations stored locally")).toBeInTheDocument());
    expect(screen.getByRole("dialog").textContent).toContain("[Professional]");
  });

  it("saves a stored transcript as a voice snippet", async () => {
    installTauriMock();
    const user = userEvent.setup();
    render(<HistoryList locale="en" t={makeT("en")} />);

    await screen.findByText("55 dictations stored locally");
    await user.click(screen.getAllByRole("button", { name: "Details" })[0]);
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("button", { name: "Save as snippet" }));

    const cue = await screen.findByRole("textbox", { name: "Spoken cue" });
    const dialog = cue.closest('[role="dialog"]') as HTMLElement;
    await user.type(cue, "my summary");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Spoken cue" })).not.toBeInTheDocument());
  });
});
