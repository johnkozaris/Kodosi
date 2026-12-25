import KodosiBridge
import KodosiDesign
import SwiftUI

struct RepositoryPicker: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.openURL) private var openURL
    let projectId: String
    var close: () -> Void = {}
    @State private var choices: RepositoryChoices?
    @State private var failure: String?
    @State private var query = ""
    @State private var adding = Attempt()
    @FocusState private var searching: Bool

    private var linked: Set<String> {
        Set((deps.projects.snapshots[projectId]?.repositories ?? []).map { $0.url.lowercased() })
    }

    private var shown: [RepositoryChoice] {
        let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let all = choices?.repositories ?? []
        return words.isEmpty ? all : all.filter { $0.name.localizedCaseInsensitiveContains(words) }
    }

    private var address: String? {
        let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let looksLikeOne = text.contains("://") || text.hasPrefix("git@") || text.count(where: { $0 == "/" }) >= 2
        return looksLikeOne && !text.contains(" ") ? text : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(icon: .search).font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                TextField("Find or paste a repository", text: $query)
                    .textFieldStyle(.plain).appTextStyle(.body).focused($searching)
                    .onSubmit(submit).onExitCommand(perform: close)
                    .accessibilityIdentifier("project.repository.find")
            }
            .padding(.horizontal, 12).frame(height: 34).wellCapsule()
            if let github = choices?.github, github != .ready {
                notice(github)
            }
            let shown = shown
            Group {
                if address != nil || !shown.isEmpty {
                    SteadyScrollView(upTo: 260) {
                        LazyVStack(alignment: .leading, spacing: 1) {
                            if let address {
                                row(RepositoryChoice(name: address, url: address), link: true)
                            }
                            ForEach(shown) { choice in row(choice) }
                        }
                    }
                } else if choices == nil, failure == nil {
                    VStack(spacing: 1) {
                        ForEach(0 ..< 3, id: \.self) { _ in
                            RoundedRectangle(cornerRadius: Radius.sm, style: .continuous).fill(theme.colors.well)
                                .frame(height: 34).shimmer(true).padding(.vertical, 3)
                        }
                    }
                } else {
                    Text(query.isEmpty ? "No repositories found" : "No match")
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint).padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .frame(maxHeight: 260, alignment: .top)
            .fixedSize(horizontal: false, vertical: true)
            if let failure = adding.failure ?? failure {
                ErrorNote(message: failure)
            }
        }
        .task {
            searching = true
            await load()
        }
    }

    private func notice(_ github: RepositoryChoices.GitHub) -> some View {
        HStack(spacing: 10) {
            Image(icon: .key).font(scaled: 14, weight: .medium)
                .foregroundStyle(theme.colors.accentStrong)
            Text(github == .missing ? "Install GitHub CLI to see your repositories" : "Connect GitHub to see your repositories")
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            Spacer(minLength: 6)
            if github == .missing {
                Button("Get it") { openURL(URL(string: "https://cli.github.com")!) }
                    .buttonStyle(.kodosi(.tinted, size: .small))
            } else {
                Button("Connect") {
                    deps.connectGitHub()
                    close()
                }
                .buttonStyle(.kodosi(.tinted, size: .small)).accessibilityIdentifier("project.github.connect")
            }
        }
        .padding(.horizontal, 10).frame(height: 40)
        .well(Radius.md)
    }

    private func row(_ choice: RepositoryChoice, link: Bool = false) -> some View {
        let url = choice.url
        let done = linked.contains(url.lowercased())
        let symbol: KodosiIcon = link ? .link : choice.folder == nil ? .repository : .folder
        return Button { add(url) } label: {
            HStack(spacing: 10) {
                IconTile(symbol: symbol, tint: link ? TileTint.blue : choice.folder == nil ? TileTint.purple : TileTint.teal, size: 24)
                VStack(alignment: .leading, spacing: 1) {
                    Text(choice.name).appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                    if let folder = choice.folder {
                        Text(tilde(folder)).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1).truncationMode(.middle)
                    }
                }
                Spacer(minLength: 6)
                if choice.private {
                    Image(icon: .lock.fill).font(scaled: 9).foregroundStyle(theme.colors.inkFaint)
                }
                if adding.subject == url {
                    Spinner(size: 14)
                } else if done {
                    Image(icon: .check).font(scaled: 11, weight: .bold).foregroundStyle(theme.colors.ready)
                }
            }
            .padding(.horizontal, 8).controlHeight(choice.folder == nil ? 36 : 44).contentShape(Rectangle())
            .hoverRow()
        }
        .buttonStyle(.plain).disabled(done || adding.running)
        .accessibilityIdentifier("project.repository.choice.\(AccessibilityIdentifier.token(url))")
    }

    private func submit() {
        if let address {
            add(address)
        } else if shown.count == 1, let only = shown.first {
            add(only.url)
        }
    }

    private func load() async {
        do {
            choices = try await deps.repositoryChoices(for: projectId)
        } catch { failure = error.localizedDescription }
    }

    private func add(_ url: String) {
        failure = nil
        adding.run(url) { [projects = deps.projects] in
            try await projects.addRepository(url, to: projectId)
            query = ""
            close()
        }
    }
}
