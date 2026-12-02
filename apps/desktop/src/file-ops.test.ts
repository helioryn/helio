import { beforeEach, describe, expect, it, vi } from "vitest";
import type { LicenseStatus } from "./api";

const mocks = vi.hoisted(() => {
  const notes: Array<{ path: string; title: string }> = [];
  const vault = () => ({
    root: "/vault",
    name: "Vault",
    notes: [...notes],
    folders: [] as string[],
    stats: {
      notes: notes.length,
      links: 0,
      unresolved: 0,
      tags: 0,
      blocks: 0,
      db_mb: 1,
    },
    open_ms: 1,
    parsed: 0,
    unchanged: 0,
    stats_partial: false,
  });
  const reset = () => {
    notes.length = 0;
    notes.push({ path: "Note.md", title: "Note" });
  };
  reset();
  return {
    notes,
    reset,
    vault,
    openDialog: vi.fn(async () => null as string | null),
    onIndexProgress: vi.fn(async () => () => {}),
    onVaultChanged: vi.fn(async () => () => {}),
    openVault: vi.fn(async () => vault()),
    restoreVault: vi.fn(async () => vault()),
    createSampleVault: vi.fn(async () => vault()),
    createFolder: vi.fn(async (path: string) => path),
    createNote: vi.fn(async (title: string) => ({
      path: `${title}.md`,
      title,
      contents: `# ${title}\n`,
      words: 1,
    })),
    createNoteAt: vi.fn(async (target: string) => ({
      path: `${target}.md`,
      title: target,
      contents: `# ${target}\n`,
      words: 1,
    })),
    listNotes: vi.fn(async () => [...notes]),
    backlinks: vi.fn(async () => []),
    unlinked: vi.fn(async () => []),
    history: vi.fn(async (): Promise<Array<{ id: string; ts_ms: number; size: number }>> => []),
    restoreHistory: vi.fn(async () => ({
      path: "Note.md",
      title: "Note",
      contents: "# Note\n\nBody\n",
      words: 3,
    })),
    headings: vi.fn(async () => []),
    readAttachment: vi.fn(async (path: string) => ({
      path,
      data: "",
    })),
    importObsidianAppearance: vi.fn(async () => ({
      theme: "obsidian",
      base_font_size: 16,
      interface_font: null,
      text_font: null,
    })),
    outgoing: vi.fn(async () => []),
    graph: vi.fn(async () => ({
      nodes: [],
      edges: [],
      focus: null,
      truncated: false,
    })),
    plugins: vi.fn(async () => ({ plugins: [], audit: [], errors: [] })),
    pluginStyles: vi.fn(async () => ""),
    grantPlugin: vi.fn(async () => ({ plugins: [], audit: [], errors: [] })),
    revokePlugin: vi.fn(async () => ({ plugins: [], audit: [], errors: [] })),
    installExamplePlugin: vi.fn(async () => ({
      plugins: [],
      audit: [],
      errors: [],
    })),
    runPluginCommand: vi.fn(async () => ({
      path: "Note.md",
      title: "Note",
      created: false,
    })),
    search: vi.fn(async () => []),
    syncNow: vi.fn(async () => ({
      pulled: 0,
      merged: [],
      pushed: 0,
      peers: 0,
    })),
    syncExternal: vi.fn(async () => ({
      parsed: 0,
      updates: [],
      removed: [],
    })),
    systemAccent: vi.fn(async () => null),
    licenseStatus: vi.fn(async (): Promise<LicenseStatus> => ({
      valid: true,
      edition: "pro",
      id: "lic_test",
      entitlements: ["split", "unlinked", "saved-searches"],
      updates_until_ms: null,
      expires_at_ms: null,
      error: null,
    })),
    activateLicense: vi.fn(async (): Promise<LicenseStatus> => ({
      valid: true,
      edition: "pro",
      id: "lic_test",
      entitlements: ["split", "unlinked", "saved-searches"],
      updates_until_ms: null,
      expires_at_ms: null,
      error: null,
    })),
    deactivateLicense: vi.fn(async (): Promise<LicenseStatus> => ({
      valid: false,
      edition: "free",
      id: null,
      entitlements: [],
      updates_until_ms: null,
      expires_at_ms: null,
      error: null,
    })),
    vaultStats: vi.fn(async () => ({
      notes: notes.length,
      links: 0,
      unresolved: 0,
      tags: 0,
      blocks: 0,
      db_mb: 1,
    })),
    rebuildIndex: vi.fn(async () => vault()),
    readNote: vi.fn(async (path: string) => ({
      path,
      title: notes.find((n) => n.path === path)?.title ?? "Note",
      contents: "# Note\n\nBody\n",
      words: 3,
    })),
    saveNote: vi.fn(async () => ({ words: 3, parsed: 0, title: "Note" })),
    deleteNote: vi.fn(async (path: string) => {
      const index = notes.findIndex((n) => n.path === path);
      if (index >= 0) notes.splice(index, 1);
      return { path, trash_id: "123-1" };
    }),
    moveNote: vi.fn(async (from: string, to: string) => {
      const index = notes.findIndex((n) => n.path === from);
      if (index >= 0) notes.splice(index, 1);
      notes.push({ path: to, title: "Note" });
      return { path: to, title: "Note", contents: "# Note\n\nBody\n", words: 3 };
    }),
    restoreNote: vi.fn(async () => {
      if (!notes.some((n) => n.path === "Note.md")) {
        notes.push({ path: "Note.md", title: "Note" });
      }
      return {
        path: "Note.md",
        title: "Note",
        contents: "# Note\n\nBody\n",
        words: 3,
      };
    }),
    backupCompendium: vi.fn(async (destination: string) => ({
      root: `${destination}/Helio-backup-test`,
      files: 2,
      bytes: 100,
    })),
    restoreCompendium: vi.fn(async () => vault()),
  };
});

vi.mock("./api", () => ({ api: mocks }));

vi.mock("@tauri-apps/api/app", () => ({
  getVersion: vi.fn(async () => "0.1.0-test"),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    onCloseRequested: vi.fn(async () => () => {}),
    destroy: vi.fn(async () => {}),
    show: vi.fn(async () => {}),
    setFocus: vi.fn(async () => {}),
  }),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.openDialog }));

vi.mock("@tauri-apps/plugin-global-shortcut", () => ({
  register: vi.fn(async () => {}),
}));

vi.mock("./editor", () => ({
  NoteEditor: class {
    value = "";
    constructor(_host: HTMLElement) {}
    destroy() {}
    setValue(value: string) {
      this.value = value;
    }
    focus() {}
    focusEnd() {}
    setReadOnly() {}
    refreshWikiLinks() {}
    setLivePreview() {}
    setSpellcheck() {}
  },
}));

vi.mock("./graph", () => ({
  renderGraph: () => () => {},
}));

vi.mock("./updates", () => ({
  checkAndroidUpdate: vi.fn(async () => null),
  checkDesktopUpdate: vi.fn(async () => null),
  downloadAndroidUpdate: vi.fn(async () => {}),
  installDesktopUpdate: vi.fn(async () => {}),
}));

async function bootApp(extra: Array<{ path: string; title: string }> = []): Promise<void> {
  vi.resetModules();
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as typeof window.matchMedia;
  document.body.innerHTML =
    '<div id="app"></div><div id="toasts" class="toasts" aria-live="polite"></div>';
  localStorage.clear();
  mocks.reset();
  mocks.notes.push(...extra);
  await import("./main");
  await vi.waitFor(() => {
    expect(document.querySelector(".note-title")?.textContent).toBe("Note");
  });
}

function byAction(action: string): HTMLButtonElement {
  const element = document.querySelector<HTMLButtonElement>(
    `[data-action="${action}"]`,
  );
  if (!element) throw new Error(`missing action ${action}`);
  return element;
}

function byText(text: string): HTMLButtonElement {
  const element = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (button) => button.textContent?.trim() === text,
  );
  if (!element) throw new Error(`missing button ${text}`);
  return element;
}

describe("file operations and recovery", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.openDialog.mockResolvedValue(null);
  });

  it("deletes after confirmation and restores from the undo toast", async () => {
    await bootApp();

    byAction("delete-note").click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    byAction("confirm-accept").click();

    await vi.waitFor(() => expect(mocks.deleteNote).toHaveBeenCalledWith("Note.md"));
    await vi.waitFor(() =>
      expect(document.querySelector(".toast-action")?.textContent).toBe("Undo"),
    );
    byAction("delete-note").click();
    expect(mocks.deleteNote).toHaveBeenCalledTimes(1);

    document.querySelector<HTMLButtonElement>(".toast-action")!.click();
    await vi.waitFor(() => expect(mocks.restoreNote).toHaveBeenCalledWith("123-1"));
    await vi.waitFor(() =>
      expect(document.querySelector(".note-title")?.textContent).toBe("Note"),
    );
  });

  it("renames through the path dialog and can undo the move", async () => {
    await bootApp();

    byAction("rename-note").click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    const input = document.querySelector<HTMLInputElement>(
      '[data-ref="confirmInput"]',
    )!;
    input.value = "Archive/Note.md";
    byAction("confirm-accept").click();

    await vi.waitFor(() =>
      expect(mocks.moveNote).toHaveBeenCalledWith("Note.md", "Archive/Note.md"),
    );
    await vi.waitFor(() =>
      expect(document.querySelector(".note-path")?.textContent).toBe(
        "Archive/Note.md",
      ),
    );

    document.querySelector<HTMLButtonElement>(".toast-action")!.click();
    await vi.waitFor(() =>
      expect(mocks.moveNote).toHaveBeenLastCalledWith("Archive/Note.md", "Note.md"),
    );
  });

  it("rejects a rename without the .md extension before calling the backend", async () => {
    await bootApp();
    byAction("rename-note").click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    document.querySelector<HTMLInputElement>('[data-ref="confirmInput"]')!.value =
      "Archive/Note";
    byAction("confirm-accept").click();

    await vi.waitFor(() =>
      expect(document.querySelector(".toast")?.textContent).toContain(
        "must end in .md",
      ),
    );
    expect(mocks.moveNote).not.toHaveBeenCalled();
  });

  it("creates a verified backup from settings", async () => {
    mocks.openDialog.mockResolvedValueOnce("/backups");
    await bootApp();

    byAction("settings").click();
    await vi.waitFor(() => expect(byText("Back up now…")).toBeTruthy());
    byText("Back up now…").click();

    await vi.waitFor(() =>
      expect(mocks.backupCompendium).toHaveBeenCalledWith("/backups"),
    );
    await vi.waitFor(() =>
      expect(document.querySelector(".toast")?.textContent).toContain(
        "Backed up 2 files",
      ),
    );
  });

  it("restores a backup after confirmation and reopens the compendium", async () => {
    mocks.openDialog
      .mockResolvedValueOnce("/backups/Helio-backup-test")
      .mockResolvedValueOnce("/restored");
    await bootApp();

    byAction("settings").click();
    await vi.waitFor(() => expect(byText("Restore…")).toBeTruthy());
    byText("Restore…").click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    byAction("confirm-accept").click();

    await vi.waitFor(() =>
      expect(mocks.restoreCompendium).toHaveBeenCalledWith(
        "/backups/Helio-backup-test",
        "/restored",
      ),
    );
    await vi.waitFor(() =>
      expect(document.querySelector(".note-title")?.textContent).toBe("Note"),
    );
  });

  it("opens notes in tabs, switches between them, and pins the active note", async () => {
    await bootApp([{ path: "Other.md", title: "Other" }]);

    document
      .querySelector<HTMLButtonElement>('.note-list [data-path="Other.md"]')!
      .click();
    await vi.waitFor(() =>
      expect(document.querySelectorAll(".tab").length).toBe(2),
    );
    await vi.waitFor(() =>
      expect(document.querySelector(".note-path")?.textContent).toBe("Other.md"),
    );

    document.querySelector<HTMLButtonElement>(".tab .tab-title")!.click();
    await vi.waitFor(() =>
      expect(document.querySelector(".note-path")?.textContent).toBe("Note.md"),
    );

    byAction("pin-note").click();
    expect(
      Object.keys(localStorage).some((key) => key.startsWith("helio:pinned:")),
    ).toBe(true);
    expect(byAction("pin-note").textContent).toBe("Pinned");
  });

  it("toggles focus mode and scopes search syntax", async () => {
    await bootApp();

    byAction("toggle-focus").click();
    expect(document.querySelector(".app")?.classList.contains("focus-mode")).toBe(
      true,
    );
    byAction("toggle-focus").click();

    const search = document.querySelector<HTMLInputElement>('[data-ref="search"]')!;
    search.value = "folder:Projects quartzite";
    search.dispatchEvent(new Event("input"));
    await vi.waitFor(() =>
      expect(mocks.search).toHaveBeenCalledWith("quartzite", null, "Projects", 40),
    );
  });

  it("gates split preview when no licence is installed", async () => {
    mocks.licenseStatus.mockResolvedValueOnce({
      valid: false,
      edition: "free",
      id: null,
      entitlements: [],
      updates_until_ms: null,
      expires_at_ms: null,
      error: null,
    });
    await bootApp();
    document
      .querySelector<HTMLButtonElement>('[data-action="toggle-split"]')!
      .click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    expect(document.querySelector(".confirm")?.textContent).toContain("Helio Pro");
    expect(document.querySelector(".app")?.classList.contains("split")).toBe(
      false,
    );
    byAction("confirm-accept").click();
  });

  it("opens and closes the read-only split preview", async () => {
    await bootApp();
    const split = document.querySelector<HTMLElement>('[data-ref="splitPane"]')!;
    expect(split.hidden).toBe(true);
    document
      .querySelector<HTMLButtonElement>('[data-action="toggle-split"]')!
      .click();
    await vi.waitFor(() => expect(split.hidden).toBe(false));
    expect(document.querySelector(".app")?.classList.contains("split")).toBe(true);
    document
      .querySelector<HTMLButtonElement>('[data-action="close-split"]')!
      .click();
    expect(split.hidden).toBe(true);
    expect(document.querySelector(".app")?.classList.contains("split")).toBe(
      false,
    );
  });

  it("captures a note from the palette without leaving the shell", async () => {
    await bootApp();
    document.querySelector<HTMLButtonElement>('[data-action="settings"]')!.click();
    document.querySelector<HTMLButtonElement>('[data-action="settings-close"]')!.click();

    // Open the quick-capture action through the command surface.
    const event = new KeyboardEvent("keydown", {
      key: "k",
      metaKey: true,
      bubbles: true,
    });
    document.dispatchEvent(event);
    const input = document.querySelector<HTMLInputElement>('[data-ref="paletteInput"]')!;
    input.value = "Quick capture";
    input.dispatchEvent(new Event("input"));
    input.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
    );

    await vi.waitFor(() =>
      expect(document.querySelector(".quick-capture")).not.toBeNull(),
    );
    document.querySelector<HTMLInputElement>(".quick-capture-title")!.value =
      "Captured thought";
    document.querySelector<HTMLTextAreaElement>(".quick-capture-body")!.value =
      "A useful idea.";
    document.querySelector<HTMLButtonElement>(".quick-capture .btn.primary")!.click();

    await vi.waitFor(() =>
      expect(mocks.createNote).toHaveBeenCalledWith("Captured thought", "Inbox"),
    );
    await vi.waitFor(() =>
      expect(mocks.saveNote).toHaveBeenCalledWith(
        "Captured thought.md",
        "# Captured thought\n\nA useful idea.\n",
      ),
    );
  });

  it("restores a saved note version from the info rail", async () => {
    mocks.history.mockResolvedValueOnce([
      { id: "1796000000000000000", ts_ms: Date.now(), size: 12 },
    ]);
    await bootApp();

    byAction("rail-info").click();
    await vi.waitFor(() =>
      expect(document.querySelector(".history-row")).not.toBeNull(),
    );
    document.querySelector<HTMLButtonElement>(".history-row")!.click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    byAction("confirm-accept").click();
    await vi.waitFor(() =>
      expect(mocks.restoreHistory).toHaveBeenCalledWith(
        "Note.md",
        "1796000000000000000",
      ),
    );
  });

  it("checks for a desktop update and asks before installing", async () => {
    const updates = await import("./updates");
    vi.mocked(updates.checkDesktopUpdate).mockResolvedValueOnce({
      version: "0.2.0",
      body: "Fixes and improvements.",
    } as Awaited<ReturnType<typeof updates.checkDesktopUpdate>>);
    await bootApp();

    byAction("settings").click();
    await vi.waitFor(() => expect(byText("Check now")).toBeTruthy());
    byText("Check now").click();
    await vi.waitFor(() =>
      expect((document.querySelector(".confirm") as HTMLElement).hidden).toBe(false),
    );
    expect(document.querySelector(".confirm")?.textContent).toContain("0.2.0");
    byAction("confirm-accept").click();

    await vi.waitFor(() =>
      expect(updates.installDesktopUpdate).toHaveBeenCalledOnce(),
    );
  });
});
