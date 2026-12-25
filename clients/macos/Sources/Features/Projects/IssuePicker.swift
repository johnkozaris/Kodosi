import KodosiBridge
import KodosiDesign
import SwiftUI

struct IssuePicker: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    let projectId: String
    @State private var query = ""
    @State private var adding = Attempt()
    /// The repository that the last issue came from.
    @State private var source: String?

    private var repositories: [ProjectRepository] {
        projects.snapshots[projectId]?.repositories ?? []
    }

    var body: some View {
        if repositories.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                Text("Link a repository").appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                RepositoryPicker(projectId: projectId)
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Image(icon: .search).font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                    TextField("Find an issue", text: $query).textFieldStyle(.plain).appTextStyle(.body)
                        .accessibilityIdentifier("project.issue.find")
                }
                .padding(.horizontal, 12).frame(height: 34).wellCapsule()
                SteadyScrollView(upTo: 360) {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        ForEach(repositories) { repository in section(repository) }
                    }
                }
            }
            .task(id: repositories.map(\.id)) {
                for repository in repositories {
                    guard !Task.isCancelled else { return }
                    await projects.loadIssues(repository.id, in: projectId)
                }
            }
        }
    }

    @ContentBuilder
    private func section(_ repository: ProjectRepository) -> some View {
        let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let list = projects.view(projectId).issues[repository.id]
        let issues = (list?.entries ?? []).filter {
            !$0.closed && (words.isEmpty || $0.title.localizedCaseInsensitiveContains(words) || "#\($0.number)".contains(words))
        }
        let number = Self.number(in: words).flatMap { number in issues.contains { $0.number == number } ? nil : number }
        HStack(spacing: 6) {
            Image(icon: .repository).font(scaled: 10, weight: .semibold)
            Text(repository.name).appTextStyle(.caption)
            if list?.loading == true {
                Spinner(size: 11)
            }
        }
        .foregroundStyle(theme.colors.inkFaint).padding(.horizontal, 8).padding(.top, 8).padding(.bottom, 2)
        if let failure = (source == repository.id ? adding.failure : nil) ?? list?.failure {
            Text(failure).appTextStyle(.caption).foregroundStyle(theme.colors.danger).padding(.horizontal, 8)
        } else if issues.isEmpty, number == nil, list?.loading == false {
            Text(words.isEmpty ? "No open issues" : "No match").appTextStyle(.caption)
                .foregroundStyle(theme.colors.inkFaint).padding(.horizontal, 8).padding(.bottom, 4)
        }
        ForEach(issues) { issue in row(issue, in: repository) }
        if let number {
            numberRow(number, in: repository)
        }
    }

    static func number(in text: String) -> UInt64? {
        let digits = text.hasPrefix("#") ? text.dropFirst() : Substring(text)
        return digits.allSatisfy { $0.isASCII && $0.isWholeNumber } ? UInt64(digits).flatMap { $0 > 0 ? $0 : nil } : nil
    }

    private func numberRow(_ number: UInt64, in repository: ProjectRepository) -> some View {
        Button { add(number, from: repository) } label: {
            HStack(spacing: 10) {
                Image(icon: .issue).font(scaled: 12, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                Text("Add issue #\(String(number))").appTextStyle(.body).foregroundStyle(theme.colors.ink)
                Spacer(minLength: 6)
                if adding.subject == key(number, in: repository) {
                    Spinner(size: 14)
                } else {
                    Image(icon: .add).font(scaled: 11, weight: .bold).foregroundStyle(theme.colors.inkMuted)
                }
            }
            .padding(.horizontal, 8).frame(height: 34).contentShape(Rectangle()).hoverRow()
        }
        .buttonStyle(.plain).disabled(adding.running)
        .accessibilityIdentifier("project.issue.number.\(number).\(AccessibilityIdentifier.token(repository.id))")
    }

    private func row(_ issue: ProjectIssue, in repository: ProjectRepository) -> some View {
        let imported = projects.snapshots[projectId]?.tasks.contains { $0.issue?.url == issue.url } == true
        return Button { add(issue.number, from: repository) } label: {
            HStack(spacing: 10) {
                Image(icon: .issue).font(scaled: 13).foregroundStyle(theme.colors.ready)
                Text(issue.title).appTextStyle(.body).foregroundStyle(theme.colors.ink).lineLimit(1)
                Spacer(minLength: 6)
                Text(verbatim: "#\(issue.number)").appTextStyle(.caption).monospacedDigit().foregroundStyle(theme.colors.inkFaint)
                if adding.subject == key(issue.number, in: repository) {
                    Spinner(size: 14)
                } else {
                    Image(icon: imported ? .check : .add).font(scaled: 11, weight: .bold)
                        .foregroundStyle(imported ? theme.colors.ready : theme.colors.inkMuted)
                        .contentTransition(.symbolEffect(.replace))
                }
            }
            .padding(.horizontal, 8).frame(height: 34).contentShape(Rectangle()).hoverRow()
        }
        .buttonStyle(.plain).disabled(imported || adding.running)
        .accessibilityLabel(imported ? Text("\(issue.title) is a task") : Text("Add \(issue.title) to tasks"))
    }

    private func key(_ number: UInt64, in repository: ProjectRepository) -> String {
        "\(repository.id)#\(number)"
    }

    private func add(_ number: UInt64, from repository: ProjectRepository) {
        source = repository.id
        adding.run(key(number, in: repository)) { [projects] in
            try await projects.importIssue(number, from: repository.id, in: projectId)
            query = ""
        }
    }
}
