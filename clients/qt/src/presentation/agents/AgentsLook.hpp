#pragma once

#include "presentation/launcher/AgentLauncherModel.hpp"

#include <QObject>
#include <QPointer>
#include <QString>

namespace kodosi {
/// What a page shows of the agents of a computer beside which there are. All of it stays up to date while it is active.
class AgentsLook : public QObject {
    Q_OBJECT
    Q_PROPERTY(kodosi::AgentLauncherModel* launcher READ launcher WRITE setLauncher NOTIFY changed FINAL REQUIRED)
    /// The agent whose models show.
    Q_PROPERTY(QString models MEMBER m_models NOTIFY changed FINAL)
    /// The agent whose accounts show how much of their plan is used.
    Q_PROPERTY(QString plan MEMBER m_plan NOTIFY changed FINAL)
    /// All plans, kept fresh.
    Q_PROPERTY(bool usage MEMBER m_usage NOTIFY changed FINAL)
    Q_PROPERTY(bool updates MEMBER m_updates NOTIFY changed FINAL)
    Q_PROPERTY(bool active MEMBER m_active NOTIFY changed FINAL)

public:
    explicit AgentsLook(QObject* parent = nullptr);
    ~AgentsLook() override;

    [[nodiscard]] AgentLauncherModel* launcher() const { return m_launcher; }
    void setLauncher(AgentLauncherModel* launcher);

signals:
    void changed();

private:
    void tell();

    QPointer<AgentLauncherModel> m_launcher;
    /// The one that knows of this look.
    QPointer<AgentLauncherModel> m_told;
    QString m_models;
    QString m_plan;
    bool m_usage = false;
    bool m_updates = false;
    bool m_active = true;
};
}
