#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QStringList>

#include <optional>

class QSettings;

namespace kodosi {
class AppWindows;
class CanvasModel;
class SessionCatalogModel;

/// The stage with its sessions, and the canvas beside them. The runtime steps it, and the settings keep it for the account.
class StageModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QStringList staged READ staged NOTIFY stagedChanged FINAL)
    /// Sessions of the last start are not back.
    Q_PROPERTY(bool awaits MEMBER m_awaits NOTIFY awaitsChanged FINAL)
    Q_PROPERTY(QString selected READ selected NOTIFY selectedChanged FINAL)
    Q_PROPERTY(Mode mode READ mode WRITE setMode NOTIFY changed FINAL)
    Q_PROPERTY(QStringList pins MEMBER m_pins NOTIFY pinsChanged FINAL)
    /// The sessions with something new stand together below the projects.
    Q_PROPERTY(bool groupsUnreads MEMBER m_groupsUnreads WRITE setGroupsUnreads NOTIFY groupsUnreadsChanged FINAL)
    Q_PROPERTY(QStringList unreads MEMBER m_unreads NOTIFY unreadsChanged FINAL)
    Q_PROPERTY(QString canvas READ canvas NOTIFY canvasChanged FINAL)
    Q_PROPERTY(bool canvasWide MEMBER m_canvasWide WRITE setCanvasWide NOTIFY canvasChanged FINAL)
    Q_PROPERTY(qreal canvasWidth MEMBER m_canvasWidth NOTIFY canvasChanged FINAL)

public:
    enum Mode { Grid, Focus };
    Q_ENUM(Mode)

    StageModel(QSettings& settings, SessionCatalogModel& sessions, CanvasModel& canvas, const AppWindows& windows);

    [[nodiscard]] QStringList staged() const { return m_staged; }
    [[nodiscard]] QString selected() const { return m_selected; }
    /// The session that stands alone, also when it is not selected, or else the selected one.
    [[nodiscard]] QString front() const { return m_front; }
    [[nodiscard]] Mode mode() const { return m_mode; }
    void setMode(Mode mode);
    [[nodiscard]] bool hasRoom(const QString& id) const;
    /// The same, and says so when there is none.
    bool roomFor(const QString& id);
    /// False when the session is not on the stage afterwards.
    bool show(const QString& id);
    Q_INVOKABLE bool select(const QString& id);
    void selectNext(int offset);
    Q_INVOKABLE void toggleFocus();
    Q_INVOKABLE bool move(const QString& id, const QString& target);
    Q_INVOKABLE void minimize(const QString& id);
    void noteClosing(const QString& id);
    void cancelClosing(const QString& id);
    Q_INVOKABLE void togglePin(const QString& id);
    Q_INVOKABLE void arrangePins(const QStringList& ids);
    void setGroupsUnreads(bool value);

    [[nodiscard]] QString canvas() const { return m_canvas; }
    void setCanvasWide(bool value);
    void openCanvas(const QString& id, const QString& section = {});
    void closeCanvas();

    void switchAccount(const QString& userId);

signals:
    /// Other sessions are on the stage, or they stand in another way.
    void changed();
    void stagedChanged();
    void awaitsChanged();
    void selectedChanged();
    void pinsChanged();
    void groupsUnreadsChanged();
    void unreadsChanged();
    void canvasChanged();
    /// These sessions came back to the stage by themselves.
    void restored(const QStringList& sessionIds);
    void left(const QString& sessionId);
    /// Something could not be done, and a person should read it.
    void failed(const QString& message);

private:
    QSettings& m_settings;
    SessionCatalogModel& m_sessions;
    CanvasModel& m_canvasModel;
    const AppWindows& m_windows;

    /// The stage as the runtime steps it, and what the settings keep of it for this account.
    QJsonObject m_stage;
    QJsonObject m_saved;
    QString m_account;
    /// The list that the stage followed last. Showing a session makes the next one count, also when it is the same.
    std::optional<QJsonArray> m_listed;
    QStringList m_staged;
    bool m_awaits = false;
    QString m_selected;
    QString m_front;
    Mode m_mode;
    QStringList m_pins;
    bool m_groupsUnreads;
    QStringList m_unreads;
    QString m_canvas;
    bool m_canvasWide = false;
    qreal m_canvasWidth = 0;

    [[nodiscard]] QJsonObject origin(const QString& id) const;
    [[nodiscard]] QJsonObject showing(const QString& id) const;
    /// Takes an action on the stage, and gives what else it did.
    QJsonArray step(const QJsonObject& action);
    void take(const QJsonObject& next);
    void save(const QJsonObject& saved);
    void followSessions();
    void updateUnreads();
};

}
