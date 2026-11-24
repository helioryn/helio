import Foundation
import SwiftUI

/// A deliberately small Markdown reader. Helio stores plain Markdown, and this
/// renders the subset people actually write in notes: headings, lists, quotes,
/// fenced code, rules, and inline emphasis. Anything unrecognised is shown as
/// text rather than swallowed.
enum Markdown {
    enum Block: Identifiable {
        case heading(level: Int, text: String)
        case paragraph(String)
        case bullets([String])
        case numbers([String])
        case quote(String)
        case code(String)
        case rule

        var id: String {
            switch self {
            case .heading(let l, let t): return "h\(l)-\(t)"
            case .paragraph(let t): return "p-\(t)"
            case .bullets(let i): return "b-\(i.joined())"
            case .numbers(let i): return "n-\(i.joined())"
            case .quote(let t): return "q-\(t)"
            case .code(let t): return "c-\(t)"
            case .rule: return "hr"
            }
        }
    }

    static func blocks(_ text: String) -> [Block] {
        var out: [Block] = []
        var paragraph: [String] = []
        var bullets: [String] = []
        var numbers: [String] = []
        var quote: [String] = []
        var code: [String] = []
        var inCode = false

        func flushParagraph() {
            if !paragraph.isEmpty {
                out.append(.paragraph(paragraph.joined(separator: " ")))
                paragraph = []
            }
        }
        func flushList() {
            if !bullets.isEmpty { out.append(.bullets(bullets)); bullets = [] }
            if !numbers.isEmpty { out.append(.numbers(numbers)); numbers = [] }
        }
        func flushQuote() {
            if !quote.isEmpty { out.append(.quote(quote.joined(separator: " "))); quote = [] }
        }
        func flushAll() {
            flushParagraph(); flushList(); flushQuote()
        }

        for raw in text.components(separatedBy: .newlines) {
            let line = raw.trimmingCharacters(in: .whitespaces)

            if line.hasPrefix("```") {
                if inCode {
                    out.append(.code(code.joined(separator: "\n")))
                    code = []
                    inCode = false
                } else {
                    flushAll()
                    inCode = true
                }
                continue
            }
            if inCode {
                code.append(raw)
                continue
            }

            if line.isEmpty {
                flushAll()
                continue
            }

            if let match = line.wholeMatch(of: /(#{1,6})\s+(.*)/) {
                flushAll()
                out.append(.heading(level: match.1.count, text: String(match.2)))
                continue
            }

            if line == "---" || line == "***" || line == "___" {
                flushAll()
                out.append(.rule)
                continue
            }

            if line.hasPrefix("- ") || line.hasPrefix("* ") || line.hasPrefix("+ ") {
                flushParagraph(); flushQuote()
                bullets.append(String(line.dropFirst(2)))
                continue
            }

            if let match = line.wholeMatch(of: /\d+[.)]\s+(.*)/) {
                flushParagraph(); flushQuote()
                numbers.append(String(match.1))
                continue
            }

            if line.hasPrefix("> ") {
                flushParagraph(); flushList()
                quote.append(String(line.dropFirst(2)))
                continue
            }

            flushList(); flushQuote()
            paragraph.append(line)
        }

        if inCode, !code.isEmpty { out.append(.code(code.joined(separator: "\n"))) }
        flushAll()
        return out
    }

    /// `[[Target]]` and `[[Target|label]]` become ordinary Markdown links on a
    /// private scheme, so the preview can intercept them.
    static func expandWikiLinks(_ text: String) -> String {
        let pattern = /\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/
        return text.replacing(pattern) { match in
            let target = String(match.1).trimmingCharacters(in: .whitespaces)
            let label = match.2.map { String($0) } ?? target
            let encoded = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
            return "[\(label)](helio://note/\(encoded))"
        }
    }

    static func inline(_ text: String) -> AttributedString {
        let expanded = expandWikiLinks(text)
        if let attributed = try? AttributedString(
            markdown: expanded,
            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        ) {
            return attributed
        }
        return AttributedString(text)
    }
}
