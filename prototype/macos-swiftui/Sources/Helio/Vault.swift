import Foundation
import Combine

struct Note: Identifiable, Hashable {
    let url: URL

    var id: URL { url }
    var title: String { url.deletingPathExtension().lastPathComponent }

    /// Path relative to the vault root, e.g. "Projects/Roadmap.md".
    var relativePath: String { url.lastPathComponent }
}

@MainActor
final class Vault: ObservableObject {
    @Published private(set) var root: URL
    @Published private(set) var notes: [Note] = []
    @Published private(set) var lastError: String?

    private let fm = FileManager.default

    init(root: URL) {
        self.root = root
        reload()
    }

    // MARK: - Listing

    func reload() {
        lastError = nil
        var found: [Note] = []
        guard fm.fileExists(atPath: root.path) else {
            notes = []
            return
        }
        let keys: [URLResourceKey] = [.isRegularFileKey, .isHiddenKey, .nameKey]
        guard let walker = fm.enumerator(
            at: root,
            includingPropertiesForKeys: keys,
            options: [.skipsHiddenFiles, .skipsPackageDescendants]
        ) else {
            notes = []
            return
        }
        for case let url as URL in walker {
            guard url.pathExtension.lowercased() == "md" else { continue }
            if url.pathComponents.contains(where: { $0.hasPrefix(".") }) { continue }
            found.append(Note(url: url))
        }
        notes = found.sorted {
            $0.title.localizedStandardCompare($1.title) == .orderedAscending
        }
    }

    // MARK: - Reading and writing

    func read(_ note: Note) -> String {
        (try? String(contentsOf: note.url, encoding: .utf8)) ?? ""
    }

    func write(_ note: Note, text: String) {
        do {
            try text.write(to: note.url, atomically: true, encoding: .utf8)
            lastError = nil
        } catch {
            lastError = "Could not save \(note.title): \(error.localizedDescription)"
        }
    }

    @discardableResult
    func create(named rawName: String) -> Note? {
        let name = rawName
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "/", with: "-")
        guard !name.isEmpty else { return nil }
        let url = root.appendingPathComponent(name).appendingPathExtension("md")
        if fm.fileExists(atPath: url.path) {
            return Note(url: url)
        }
        do {
            try "# \(name)\n\n".write(to: url, atomically: true, encoding: .utf8)
            reload()
            return Note(url: url)
        } catch {
            lastError = "Could not create \(name): \(error.localizedDescription)"
            return nil
        }
    }

    func find(title: String) -> Note? {
        notes.first { $0.title.caseInsensitiveCompare(title) == .orderedSame }
    }

    // MARK: - Backlinks

    /// Notes that contain [[title]] somewhere in their text. Reads the vault, so
    /// call it when the panel opens rather than on every keystroke.
    func backlinks(to note: Note) -> [Note] {
        let needle = "[[\(note.title)"
        var hits: [Note] = []
        for other in notes where other.id != note.id {
            let text = read(other)
            if text.range(of: needle, options: [.caseInsensitive]) != nil {
                hits.append(other)
            }
        }
        return hits
    }

    // MARK: - Rename

    @discardableResult
    func rename(_ note: Note, to newTitle: String) -> Note? {
        let clean = newTitle
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "/", with: "-")
        guard !clean.isEmpty, clean != note.title else { return note }
        let target = note.url.deletingLastPathComponent()
            .appendingPathComponent(clean)
            .appendingPathExtension("md")
        guard !fm.fileExists(atPath: target.path) else {
            lastError = "A note named \(clean) already exists."
            return nil
        }
        do {
            try fm.moveItem(at: note.url, to: target)
            let moved = Note(url: target)
            rewriteLinks(from: note.title, to: clean)
            reload()
            return moved
        } catch {
            lastError = "Could not rename: \(error.localizedDescription)"
            return nil
        }
    }

    /// Keeps [[wiki links]] pointing at a note after it is renamed.
    private func rewriteLinks(from old: String, to new: String) {
        for other in notes {
            let text = read(other)
            guard text.range(of: "[[\(old)", options: [.caseInsensitive]) != nil else { continue }
            let updated = text.replacingOccurrences(
                of: "[[\(old)",
                with: "[[\(new)",
                options: [.caseInsensitive]
            )
            write(other, text: updated)
        }
    }
}
