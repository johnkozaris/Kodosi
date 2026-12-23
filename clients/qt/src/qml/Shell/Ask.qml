pragma Singleton

import QtQml

/// What a view asks of the window around it. The window answers with a sheet, a question or a page.
QtObject {
    signal launcher(string projectId)
    signal history
    signal palette
    signal machines(string computer)
    signal newProject
    signal notes
    signal about
    signal signIn
    signal quit(bool restarts)

    signal details(string sessionId)
    signal share(string sessionId)
    signal close(var sessionIds)
    /// The chat of the session opens its find field.
    signal find(string sessionId)
    signal findInDosi
}
