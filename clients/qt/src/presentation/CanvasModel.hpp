#pragma once

#include <QDateTime>
#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QString>
#include <QUrl>
#include <QVariantMap>

#include <functional>
#include <optional>

#include "presentation/SessionCatalogModel.hpp"

namespace kodosi {
class CommandSink;

/// The canvas beside each session: what it shows, what is new on it, and the window that an agent works in.
class CanvasModel final : public QObject {
    Q_OBJECT
    /// What to draw for each session, as the runtime names it: current, new, shelf, opening and emptyFiles.
    Q_PROPERTY(QVariantMap views MEMBER m_views NOTIFY changed FINAL)
    Q_PROPERTY(QString controlledSession READ controlledSession NOTIFY desktopChanged FINAL)
    Q_PROPERTY(QVariantMap desktopWindows READ desktopWindows NOTIFY desktopChanged FINAL)

public:
    CanvasModel(CommandSink& commands, SessionCatalogModel& sessions,
        quint64 started = static_cast<quint64>(QDateTime::currentMSecsSinceEpoch()), QObject* parent = nullptr);

    Q_INVOKABLE void pick(const QString& sessionId, const QString& key);
    [[nodiscard]] bool showsSomething(const QString& sessionId) const;
    /// Shows a kind. A browser or a screen that is not there yet is asked for first.
    Q_INVOKABLE void show(const QString& sessionId, const QString& section);
    Q_INVOKABLE void open(const QString& sessionId, const QString& section = {});
    Q_INVOKABLE void showShelf(const QString& sessionId, bool shown);
    /// The canvas comes on the screen or leaves it. What it shows there counts as seen.
    Q_INVOKABLE void watch(const QString& sessionId, bool shown);
    Q_INVOKABLE void reveal(const QString& sessionId, const QString& key);
    /// Takes what the host announced since the last time. `open` says the canvas is on screen and
    /// `opens` that the app opens it by itself. True asks the caller to show the canvas.
    [[nodiscard]] bool follow(const QString& sessionId, bool open, bool opens);
    void closeCanvas(const QString& sessionId);

    [[nodiscard]] bool hostsSession(const QString& sessionId) const;
    [[nodiscard]] bool holds(const QString& sessionId, const QString& key) const;
    /// Whether the person here chose this kind, for the view that takes it up.
    [[nodiscard]] bool takeChoice(const QString& sessionId, const QString& section);
    /// The person here opened a browser that was not there, and names its first page next.
    Q_INVOKABLE [[nodiscard]] bool opensBrowser(const QString& sessionId) const;
    Q_INVOKABLE void wake(const QString& sessionId);
    Q_INVOKABLE void wakeAsleep(const QString& sessionId);

    Q_INVOKABLE void remove(const QString& sessionId, const QString& key);
    Q_INVOKABLE void removeAll(const QString& sessionId);
    Q_INVOKABLE void trash(const QString& sessionId, const QString& key);
    bool attach(const QString& sessionId, const QUrl& file);
    Q_INVOKABLE void giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files);

    /// The key of the file or the page on the canvas that a link leads to.
    Q_INVOKABLE [[nodiscard]] QString shownAt(const QString& sessionId, const QString& link) const;
    Q_INVOKABLE void follow(const QString& sessionId, const QUrl& link);
    /// The start of a question about a thing on the canvas, as the runtime writes it for every app.
    Q_INVOKABLE [[nodiscard]] QString question(const QString& sessionId, const QString& key, const QString& words) const;

    [[nodiscard]] QVariantMap desktopWindows() const;
    [[nodiscard]] QString controlledSession() const;
    Q_INVOKABLE void desktopIntent(const QString& sessionId, const QVariantMap& intent);
    void reset();

signals:
    void changed();
    void desktopChanged();
    void videoChosen(const QString& sessionId, const QString& section);
    void filesGiven(const QString& sessionId, const QString& chooser, const QStringList& keys);
    void linkQuestionRequested(const QString& sessionId, const QUrl& link, const QString& target);
    void linkRefused(const QString& sessionId, const QString& target, const QString& reason);

private:
    struct Desktop {
        QString incarnation;
        quint64 revision = 0;
        bool reading = false;
        quint64 retried = 0;
        QJsonObject state;

        [[nodiscard]] bool behind() const;
    };
    struct Canvas {
        /// The runtime's view of it, and what that view last saw.
        QJsonObject view;
        std::optional<QJsonObject> seen;
        /// The browser or the screen that the person chose, and whether it was not there yet.
        QString chosen;
        bool fresh = false;
        bool woken = false;
        std::optional<Desktop> desktop;
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    quint64 m_started = 0;
    QHash<QString, Canvas> m_canvases;
    QVariantMap m_views;
    /// How many views on the screen show the canvas of a session.
    QHash<QString, int> m_watched;

    void observe();
    /// Whether the window that an agent worked in went.
    bool observeDesktop(const SessionCatalogModel::Session& session, Canvas& canvas);
    QJsonObject step(const QString& sessionId, const QJsonObject& action);
    void request(const QString& sessionId, const QJsonObject& request);
    /// Asks for a browser or a screen that the canvas waits for.
    void expect(const QString& sessionId, const QJsonObject& request);
    bool attach(const QString& sessionId, const QUrl& file, bool toPage, std::function<void(const QString& key)> done);
    /// Asks for the state of the window, or for something in it.
    void askDesktop(const QString& sessionId, const QJsonObject& intent);
    void readDesktop(const QString& sessionId);
};
}
