import SwiftUI

struct PreviewView: View {
    let text: String
    var onOpenLink: (String) -> Void

    private var blocks: [Markdown.Block] { Markdown.blocks(text) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if blocks.isEmpty {
                    Text("Nothing here yet.")
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(blocks) { block in
                        view(for: block)
                    }
                }
            }
            .frame(maxWidth: 720, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 32)
            .padding(.vertical, 26)
        }
        .background(Color(nsColor: .textBackgroundColor))
        .environment(\.openURL, OpenURLAction { url in
            if url.scheme == "helio" {
                let title = url.lastPathComponent.removingPercentEncoding ?? url.lastPathComponent
                onOpenLink(title)
                return .handled
            }
            return .systemAction
        })
    }

    @ViewBuilder
    private func view(for block: Markdown.Block) -> some View {
        switch block {
        case .heading(let level, let text):
            Text(Markdown.inline(text))
                .font(headingFont(level))
                .fontWeight(level <= 2 ? .semibold : .medium)
                .padding(.top, level == 1 ? 6 : 4)
                .textSelection(.enabled)

        case .paragraph(let text):
            Text(Markdown.inline(text))
                .font(.system(size: 15))
                .lineSpacing(5)
                .textSelection(.enabled)

        case .bullets(let items):
            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•").foregroundStyle(.secondary)
                        Text(Markdown.inline(item))
                            .font(.system(size: 15))
                            .lineSpacing(4)
                            .textSelection(.enabled)
                    }
                }
            }

        case .numbers(let items):
            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("\(index + 1).")
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                        Text(Markdown.inline(item))
                            .font(.system(size: 15))
                            .lineSpacing(4)
                            .textSelection(.enabled)
                    }
                }
            }

        case .quote(let text):
            HStack(spacing: 10) {
                Rectangle()
                    .fill(Color.accentColor.opacity(0.45))
                    .frame(width: 3)
                Text(Markdown.inline(text))
                    .font(.system(size: 15))
                    .italic()
                    .foregroundStyle(.secondary)
                    .lineSpacing(4)
                    .textSelection(.enabled)
            }
            .padding(.vertical, 2)

        case .code(let code):
            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .font(.system(size: 13, design: .monospaced))
                    .textSelection(.enabled)
                    .padding(12)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8))

        case .rule:
            Divider().padding(.vertical, 4)
        }
    }

    private func headingFont(_ level: Int) -> Font {
        switch level {
        case 1: return .system(size: 30, design: .serif)
        case 2: return .system(size: 23, design: .serif)
        case 3: return .system(size: 19, design: .serif)
        default: return .system(size: 16, design: .serif)
        }
    }
}
