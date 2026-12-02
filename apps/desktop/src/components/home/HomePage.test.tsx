import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "@/lib/api";
import { installTauriMock, mockSettings } from "@/lib/tauri-mock";
import { makeT } from "@/i18n";
import { HomePage } from "./HomePage";

const ready = {
  state: "ready" as const,
  profile_id: "profile",
  credential_id: "credential",
  message: null,
};

describe("HomePage", () => {
  afterEach(() => vi.restoreAllMocks());

  it("points at takes that still need review", async () => {
    installTauriMock();
    // The banner only needs the total of one filtered query; the recent list
    // and the usage cards keep the mock backend.
    const list = api.historyList;
    vi.spyOn(api, "historyList").mockImplementation(async (query) =>
      query.delivery === "needs_review" ? { entries: [], total: 2 } : list(query),
    );
    const user = userEvent.setup();
    const onOpenReview = vi.fn();
    render(
      <HomePage
        settings={structuredClone(mockSettings)}
        apiStatus={{ asr: ready, llm: ready }}
        permissions={{}}
        session="idle"
        mode="dictate"
        targetLanguage="English"
        level={0}
        pendingCount={0}
        paused={false}
        locale="en"
        t={makeT("en")}
        onOpenSettings={() => {}}
        onOpenHistory={() => {}}
        onOpenReview={onOpenReview}
        onModeChange={() => {}}
        onTargetChange={() => {}}
        onStart={() => {}}
        onCancel={() => {}}
        onResumeDictation={() => {}}
        onOpenHotkeys={() => {}}
        onTranslateSelection={() => {}}
        onLanguageChange={() => {}}
        onToneChange={() => {}}
        onRefreshPermissions={async () => {}}
      />,
    );

    expect(await screen.findByText("2 takes need review.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Review these" }));
    expect(onOpenReview).toHaveBeenCalledTimes(1);
  });
});
