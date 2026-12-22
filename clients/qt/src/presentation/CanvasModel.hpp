#pragma once

#include <QByteArray>
#include <QDateTime>
#include <QHash>
#include <QImage>
#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QUrl>
#include <QVariantMap>

#include <memory>
#include <optional>
#include <utility>

namespace kodosi {
class CommandDispatcher;
class SessionCatalogModel;

class CanvasModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(int revision READ revision NOTIFY changed FINAL)
    Q_PROPERTY(QString controlledSession READ controlledSession NOTIFY desktopChanged FINAL)
    Q_PROPERTY(QVariantMap desktopWindows READ desktopWindows NOTIFY desktopChanged FINAL)

public:
    CanvasModel(CommandDispatcher& commands, SessionCatalogModel& sessions,
        quint64 started = static_cast<quint64>(QDateTime::currentMSecsSinceEpoch()), QObject* parent = nullptr);

    [[nodiscard]] int revision() const { return m_revision; }
    Q_INVOKABLE [[nodiscard]] QString current(const QString& sessionId) const;
    Q_INVOKABLE [[nodiscard]] bool showsEmptyFiles(const QString& sessionId) const;
    Q_INVOKABLE void pick(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] bool showsSomething(const QString& sessionId) const;
    /// Shows a kind. A browser or a screen that is not there yet is asked for first.
    Q_INVOKABLE void show(const QString& sessionId, const QString& section);
    Q_INVOKABLE void open(const QString& sessionId, const QString& section = {});
    Q_INVOKABLE [[nodiscard]] bool showsShelf(const QString& sessionId) const;
    Q_INVOKABLE void showShelf(const QString& sessionId, bool shown);
    [[nodiscard]] QVariantMap desktopWindows() const;
    Q_INVOKABLE void desktopIntent(const QString& sessionId, const QVariantMap& intent);
    [[nodiscard]] QString controlledSession() const;
    Q_INVOKABLE [[nodiscard]] bool opens(const QString& sessionId) const;
    [[nodiscard]] bool hostsSession(const QString& sessionId) const;
    [[nodiscard]] bool takeChoice(const QString& sessionId, const QString& section);
    /// The person here opened a browser that was not there, and names its first page next.
    Q_INVOKABLE [[nodiscard]] bool opensBrowser(const QString& sessionId) const;
    [[nodiscard]] bool holds(const QString& sessionId, const QString& key) const;
    Q_INVOKABLE [[nodiscard]] QString shownAt(const QString& sessionId, const QString& link) const;
    Q_INVOKABLE [[nodiscard]] bool isNew(const QString& sessionId, const QString& key) const;
    Q_INVOKABLE [[nodiscard]] bool hasNews(const QString& sessionId) const;
    Q_INVOKABLE void saw(const QString& sessionId, const QString& key);
    /// Takes what the host announced since the last time. `open` says the canvas is on screen and
    /// `opens` that the app opens it by itself. True asks the caller to show the canvas.
    [[nodiscard]] bool follow(const QString& sessionId, bool open, bool opens);
    Q_INVOKABLE void reveal(const QString& sessionId, const QString& key);
    Q_INVOKABLE void closeCanvas(const QString& sessionId);
    Q_INVOKABLE void remove(const QString& sessionId, const QString& key);
    Q_INVOKABLE void removeAll(const QString& sessionId);
    Q_INVOKABLE void trash(const QString& sessionId, const QString& key);
    /// The start of a question about a thing on the canvas, as the runtime writes it for every app.
    Q_INVOKABLE [[nodiscard]] QString question(const QString& sessionId, const QString& key, const QString& words) const;
    Q_INVOKABLE void follow(const QString& sessionId, const QUrl& link);

    Q_INVOKABLE bool load(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QString pageAddress(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QString pictureAddress(const QString& sessionId, const QString& key);
    Q_INVOKABLE void saveCopy(const QString& sessionId, const QString& key);
    bool attach(const QString& sessionId, const QUrl& file);
    Q_INVOKABLE void giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files);
    [[nodiscard]] std::optional<std::pair<QByteArray, QByteArray>> published(const QUrl& address) const;
    [[nodiscard]] std::optional<QByteArray> published(int number) const;

    Q_INVOKABLE void wake(const QString& sessionId);
    Q_INVOKABLE void wakeAsleep(const QString& sessionId);

    void apply(const QJsonObject& event);
    void abandonPending(const QString& message);
    void reset();

signals:
    void changed();
    void desktopChanged();
    void videoChosen(const QString& sessionId, const QString& section);
    void loaded(const QString& sessionId, const QString& key);
    void failed(const QString& sessionId, const QString& key, const QString& message);
    void copyReady(const QString& name, const QByteArray& content);
    void filesGiven(const QString& sessionId, const QString& chooser, const QStringList& keys);
    void problem(const QString& message);
    void linkQuestionRequested(const QString& sessionId, const QUrl& link, const QString& target);
    void linkRefused(const QString& sessionId, const QString& target, const QString& reason);

private:
    /// What the runtime's canvas view says to draw for one session.
    struct Drawn {
        QString current;
        QStringList fresh;
        bool shelf = false;
        bool opening = false;
        bool emptyFiles = false;
        bool operator==(const Drawn&) const = default;
    };
    struct Observed {
        QVariantMap canvas;
        bool connected = false;
        bool operator==(const Observed&) const = default;
    };
    struct File {
        QString sessionId;
        QString key;
        bool preview;
        bool operator==(const File&) const = default;
        friend size_t qHash(const File& file, size_t seed = 0) noexcept
        {
            return qHashMulti(seed, file.sessionId, file.key, file.preview);
        }
    };
    struct Reading {
        quint64 revision = 0;
        QByteArray data;
        std::optional<quint64> total;
        int rounds = 0;
        bool copy = false;
        bool display = false;
    };
    struct Stored {
        quint64 revision = 0;
        QByteArray data;
    };
    struct Published {
        int number = 0;
        File source;
        quint64 revision = 0;
        QByteArray type;
        QByteArray data;
    };
    struct Giving {
        QString chooser;
        QStringList keys;
        qsizetype waiting;
    };
    struct Desktop {
        QString incarnation;
        quint64 revision = 0;
        quint64 reading = 0;
        quint64 retried = 0;
        QVariantMap state;
    };
    enum class Asked { Read, Preview, Act, Wake, Remove, Attach, Give, Desktop, DesktopRead };
    struct Request {
        Asked asked;
        QString sessionId;
        QString key;
        std::shared_ptr<Giving> giving = {};
        qsizetype position = 0;

        [[nodiscard]] File file() const { return { sessionId, key, asked == Asked::Preview }; }
    };

    CommandDispatcher& m_commands;
    SessionCatalogModel& m_sessions;
    int m_revision = 0;
    QHash<QString, Drawn> m_drawn;
    /// Each session's canvas view, kept as the runtime gave it, and what it last observed.
    QHash<QString, QByteArray> m_views;
    QHash<QString, Observed> m_observed;
    QHash<QString, Desktop> m_desktops;
    quint64 m_started = 0;
    struct Choice {
        QString section;
        bool fresh = false;
    };
    QHash<QString, Choice> m_chosen;
    QSet<QString> m_woken;
    QHash<File, Stored> m_stored;
    QList<File> m_storedOrder;
    QHash<File, Reading> m_readings;
    QHash<QString, Request> m_requests;
    QList<Published> m_published;
    int m_publishedCount = 0;
    [[nodiscard]] QVariantMap item(const QString& sessionId, const QString& key) const;
    [[nodiscard]] int publish(const QString& sessionId, const QString& key);
    void observe();
    QJsonObject step(const QString& sessionId, const QJsonObject& action);
    void readDesktop(const QString& id, Desktop& desktop);
    void retryDesktop(const QString& id, Desktop& desktop, const QString& error);
    void touch();
    bool attach(const QUrl& file, const Request& request);
    void gave(const Request& request, const QString& key);
    void act(const QString& sessionId, const QVariantMap& action);
    bool read(const QString& sessionId, const QString& key, bool copy);
    void askPart(const File& id);
    void receivePart(const File& id, const QJsonObject& answer);
    void endReading(const File& id, const QString& failure);
    void store(const File& id, quint64 revision, QByteArray data);
    [[nodiscard]] QString ask(Asked asked, const QString& sessionId, QJsonObject request, const QString& key = {});
};
}
