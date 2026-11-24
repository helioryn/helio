import Foundation
import Combine
import AppKit

enum EditorMode: String, CaseIterable, Identifiable {
    case edit = "Edit"
    case split = "Split"
    case read = "Read"
    var id: String { rawValue }
}

@MainActor
final class AppState: ObservableObject {
    @Published private(set) var vault: Vault
    @Published var selection: Note?
    @Published var text: String = ""
    @Published var titleDraft: String = ""
    @Published var mode: EditorMode = .split
    @Published var quickOpen = false
    @Published var sidebarFilter = ""
    @Published var showBacklinks = false
    @Published var backlinks: [Note] = []
    @Published var errorMessage: String?

    private var saveTask: Task<Void, Never>?
    private var pendingNote: Note?
    private let defaults = UserDefaults.standard

    init() {
        let url = Self.resolveVault()
        let vault = Vault(root: url)
        self.vault = vault
        Self.seedIfEmpty(vault)
        vault.reload()
        if let first = vault.notes.first {
            selection = first
            text = vault.read(first)
            titleDraft = first.title
        }
    }

    // MARK: - Vault

    private static func resolveVault() -> URL {
        if let saved = UserDefaults.standard.string(forKey: "vaultPath"), !saved.isEmpty {
            return URL(fileURLWithPath: saved)
        }
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first!
        return documents.appendingPathComponent("Helio", isDirectory: true)
    }

    private static func seedIfEmpty(_ vault: Vault) {
        let fm = FileManager.default
        try? fm.createDirectory(at: vault.root, withIntermediateDirectories: true)
        guard (try? fm.contentsOfDirectory(atPath: vault.root.path))?.isEmpty ?? true else { return }
        let welcome = """
        # Welcome to Helio

        Helio is a local-first notebook. Your notes are plain Markdown files in a
        folder you own — open them in any editor, sync them with anything.

        ## Try this

        - Press **⌘K** to jump between notes.
        - Link notes with double brackets, like [[Ideas]].
        - Press **⌘N** for a new note.
        - Toggle **Split** in the toolbar to write beside the preview.

        Nothing leaves this machine.
        """
        try? welcome.write(
            to: vault.root.appendingPathComponent("Welcome.md"),
            atomically: true,
            encoding: .utf8
        )
        try? "# Ideas\n\n- [ ] Collect links here\n".write(
            to: vault.root.appendingPathComponent("Ideas.md"),
            atomically: true,
            encoding: .utf8
        )
    }

    func chooseVault() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Open Vault"
        panel.message = "Choose a folder of Markdown files."
        guard panel.runModal() == .OK, let url = panel.url else { return }
        setVault(url)
    }

    func setVault(_ url: URL) {
        flush()
        defaults.set(url.path, forKey: "vaultPath")
        let vault = Vault(root: url)
        self.vault = vault
        selection = nil
        text = ""
        backlinks = []
        if let first = vault.notes.first {
            open(first)
        }
    }

    func reloadVault() {
        vault.reload()
        if let selection, !vault.notes.contains(where: { $0.id == selection.id }) {
            self.selection = nil
            text = ""
        }
    }

    // MARK: - Notes

    func open(_ note: Note) {
        guard note.id != selection?.id else { return }
        flush()
        selection = note
        text = vault.read(note)
        titleDraft = note.title
        refreshBacklinks()
    }

    func openWikiLink(_ title: String) {
        if let existing = vault.find(title: title) {
            open(existing)
        } else if let created = vault.create(named: title) {
            open(created)
        }
    }

    func newNote() {
        var name = "Untitled"
        var n = 2
        while vault.find(title: name) != nil {
            name = "Untitled \(n)"
            n += 1
        }
        guard let note = vault.create(named: name) else { return }
        open(note)
        quickOpen = false
    }

    func renameCurrent() {
        guard let selection else { return }
        let wanted = titleDraft
        guard wanted != selection.title else { return }
        if let moved = vault.rename(selection, to: wanted) {
            self.selection = moved
            titleDraft = moved.title
            refreshBacklinks()
        } else {
            titleDraft = selection.title
        }
    }

    func deleteCurrent() {
        guard let selection else { return }
        let fm = FileManager.default
        try? fm.trashItem(at: selection.url, resultingItemURL: nil)
        self.selection = nil
        text = ""
        vault.reload()
        if let first = vault.notes.first { open(first) }
    }

    // MARK: - Editing

    /// Called by the editor on every keystroke. Coalesces writes so typing does
    /// not hit the disk 60 times a second.
    func updateText(_ new: String) {
        text = new
        scheduleSave()
    }

    private func scheduleSave() {
        saveTask?.cancel()
        pendingNote = selection
        saveTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 450_000_000)
            guard !Task.isCancelled else { return }
            self?.writePending()
        }
    }

    private func writePending() {
        guard let note = pendingNote else { return }
        pendingNote = nil
        vault.write(note, text: text)
        if let error = vault.lastError { errorMessage = error }
    }

    func saveNow() {
        saveTask?.cancel()
        pendingNote = nil
        guard let selection else { return }
        vault.write(selection, text: text)
        if let error = vault.lastError { errorMessage = error }
    }

    /// Writes anything outstanding before switching notes or quitting.
    func flush() {
        saveTask?.cancel()
        saveTask = nil
        if pendingNote != nil || selection != nil {
            writePending()
            if let selection { vault.write(selection, text: text) }
        }
    }

    // MARK: - Backlinks

    func refreshBacklinks() {
        guard showBacklinks, let selection else {
            backlinks = []
            return
        }
        backlinks = vault.backlinks(to: selection)
    }

    func toggleBacklinks() {
        showBacklinks.toggle()
        refreshBacklinks()
    }

    // MARK: - Derived

    var filteredNotes: [Note] {
        let q = sidebarFilter.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return vault.notes }
        return vault.notes.filter {
            $0.title.range(of: q, options: [.caseInsensitive]) != nil
        }
    }

    var vaultName: String { vault.root.lastPathComponent }
}
