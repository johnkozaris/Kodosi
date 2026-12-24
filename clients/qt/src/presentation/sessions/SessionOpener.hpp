#pragma once

#include "presentation/WorkbenchModel.hpp"
#include "presentation/sessions/TypeAhead.hpp"

#include <QDeadlineTimer>
#include <QHash>
#include <QObject>
#include <QString>

#include <optional>

class QJSValue;
Q_MOC_INCLUDE("QJSValue")

namespace kodosi {
class AppWindows;
class CommandSink;
class ProjectsModel;
class SessionCatalogModel;
class StageModel;

/// Brings sessions before the person and gives them the keyboard. One of another computer connects on its way.
class SessionOpener final : public QObject {
    Q_OBJECT

public:
    /// The page that the person is on, and the project that is open.
    struct Place {
        WorkbenchModel::Page page;
        QString projectId;

        bool operator==(const Place&) const = default;
    };

    SessionOpener(CommandSink& commands, SessionCatalogModel& sessions, StageModel& stage, WorkbenchModel& workbench,
        AppWindows& windows, ProjectsModel& projects);

    Q_INVOKABLE bool activate(const QString& sessionId);
    /// Without a project, the open one shows it.
    Q_INVOKABLE bool activateInProject(const QString& sessionId, const QString& projectId = {});
    /// Opens the next session on the stage, or the one before.
    Q_INVOKABLE void activateNext(int offset);
    [[nodiscard]] Place place() const;
    /// Shows a session as soon as the list names it, on the page of a project if one is given. Someone who asked for it
    /// from this place and went on stays where they are, and finds it on the stage.
    void showWhenListed(const QString& sessionId, const Place& askedFrom, const QString& projectId = {});
    /// Opens the session of a notification or a link, also when the list that names it is still on its way.
    void openNotified(const QString& sessionId, const QString& activationToken);

    /// Connects a session of another computer. It needs no tile, as Dosi's canvas has none.
    bool connectRemote(const QString& sessionId);
    /// Ends what this app has of a session that left the stage.
    void release(const QString& sessionId);
    void reset();

    /// Keeps what the person types from now on for this session.
    void holdKeys(const QString& sessionId);
    /// The session that the kept keys are for has got its id. Without one they are gone.
    void moveKeys(const QString& started, const QString& sessionId);
    Q_INVOKABLE void giveTypedKeys(const QString& sessionId, QObject* target, const QJSValue& accepts);
    /// The terminal of this session takes no keys for a while. The person may type on there.
    Q_INVOKABLE void loseTypedKeys(const QString& sessionId);

signals:
    /// The person did something new.
    void asked();
    /// The person picked the session, so it takes the keyboard.
    void activated(const QString& sessionId);

private:
    struct Awaited {
        Place askedFrom;
        QString projectId;
    };
    struct Notified {
        QString sessionId;
        QDeadlineTimer until;
        bool listShown = false;
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    StageModel& m_stage;
    WorkbenchModel& m_workbench;
    AppWindows& m_windows;
    ProjectsModel& m_projects;
    /// The sessions that no list names yet.
    QHash<QString, Awaited> m_awaited;
    std::optional<Notified> m_notified;
    TypeAhead m_typeAhead;

    [[nodiscard]] bool connecting(const QString& sessionId) const;
    /// Brings the session to the stage. False when it is not there afterwards.
    bool show(const QString& sessionId);
    void giveKeyboard(const QString& sessionId);
    void showAwaited();
    void showNotified();
};

}
