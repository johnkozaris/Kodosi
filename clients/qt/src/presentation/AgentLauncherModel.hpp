#pragma once

#include "runtime/CommandSink.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include <functional>

namespace kodosi {
/// The agents of one computer: which are there, how the next session starts, their plans' usage, their updates and
/// the folders to start in.
class AgentLauncherModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString computer MEMBER m_computer CONSTANT FINAL)
    Q_PROPERTY(QVariantList agents MEMBER m_agents NOTIFY agentsChanged FINAL)
    Q_PROPERTY(QVariantMap models MEMBER m_models NOTIFY modelsChanged FINAL)
    Q_PROPERTY(QStringList loadingModels MEMBER m_loadingModels NOTIFY modelsChanged FINAL)
    Q_PROPERTY(QVariantMap choice MEMBER m_choice NOTIFY choiceChanged FINAL)
    Q_PROPERTY(QVariantMap plans READ plans NOTIFY plansChanged FINAL)
    Q_PROPERTY(QString accountError MEMBER m_accountError NOTIFY accountErrorChanged FINAL)
    Q_PROPERTY(bool addingAccount READ addingAccount NOTIFY accountErrorChanged FINAL)
    Q_PROPERTY(QVariantMap usage READ usage NOTIFY usageChanged FINAL)
    Q_PROPERTY(bool usageAvailable READ usageAvailable NOTIFY usageChanged FINAL)
    Q_PROPERTY(QVariantList usageSections READ usageSections NOTIFY usageChanged FINAL)
    Q_PROPERTY(QVariant usageNearest READ usageNearest NOTIFY usageChanged FINAL)
    Q_PROPERTY(bool loadingUsage READ loadingUsage NOTIFY usageChanged FINAL)
    Q_PROPERTY(QVariantMap places MEMBER m_places NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QVariantMap listing MEMBER m_listing NOTIFY foldersChanged FINAL)
    Q_PROPERTY(bool openingFolder MEMBER m_openingFolder NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QString folderError MEMBER m_folderError NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QVariantMap updates MEMBER m_updates NOTIFY updatesChanged FINAL)
    Q_PROPERTY(bool updatesChecked MEMBER m_updatesChecked NOTIFY updatesChanged FINAL)
    Q_PROPERTY(bool checkingUpdates READ checkingUpdates NOTIFY updatesChanged FINAL)
    Q_PROPERTY(QVariantMap tasks READ tasks NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QVariantList updatableAgents READ updatableAgents NOTIFY updatesChanged FINAL)

public:
    explicit AgentLauncherModel(CommandSink& commands, QObject* parent = nullptr, QString computer = {});

    Q_INVOKABLE kodosi::AgentLauncherModel* of(const QString& computer);
    [[nodiscard]] QVariantMap plans() const;
    [[nodiscard]] bool addingAccount() const;
    [[nodiscard]] QVariantMap usage() const { return m_usage; }
    [[nodiscard]] bool usageAvailable() const;
    [[nodiscard]] QVariantList usageSections() const;
    [[nodiscard]] QVariant usageNearest() const;
    [[nodiscard]] bool loadingUsage() const;
    [[nodiscard]] bool checkingUpdates() const;
    [[nodiscard]] QVariantMap tasks() const { return m_tasks; }
    [[nodiscard]] QVariantList updatableAgents() const;

    Q_INVOKABLE void refresh(bool force = false);
    Q_INVOKABLE void loadModels(const QString& agent, bool ask = false);
    Q_INVOKABLE [[nodiscard]] static QVariantList efforts(const QVariantMap& offer, const QString& modelId);
    Q_INVOKABLE void addAccount(const QString& agent, const QString& name);
    Q_INVOKABLE void chooseAgent(const QString& agent);
    Q_INVOKABLE void choose(const QString& kind, const QString& agent, const QVariant& value);
    Q_INVOKABLE void listFolders(const QString& path = {}, bool browse = false);
    Q_INVOKABLE void closeFolders();

    Q_INVOKABLE void refreshUsage();
    Q_INVOKABLE [[nodiscard]] QString accountTitle(const QString& name, const QString& program) const;
    Q_INVOKABLE [[nodiscard]] QVariant headline(const QVariantMap& usage, const QString& model) const;
    Q_INVOKABLE [[nodiscard]] QString resetIn(const QVariantMap& limit, double now) const;
    Q_INVOKABLE [[nodiscard]] QString timeToReset(const QVariantMap& limit, double now) const;
    Q_INVOKABLE [[nodiscard]] QString spokenWithReset(const QVariantMap& limit, double now) const;
    [[nodiscard]] static QVariantMap describedLimit(QVariantMap limit);
    [[nodiscard]] static QVariant nearestLimit(const QVariantList& limits, const QString& model);

    Q_INVOKABLE void checkUpdates(bool force = false);
    Q_INVOKABLE void installAgent(const QString& agent);
    Q_INVOKABLE void updateAgent(const QString& agent);
    Q_INVOKABLE void updateAllAgents();
    Q_INVOKABLE void watchTasks(bool active);
    void resumeWatching();
    void reset();

signals:
    void agentsChanged();
    void modelsChanged();
    void choiceChanged();
    void plansChanged();
    void accountErrorChanged();
    void foldersChanged();
    void usageSourcesChanged();
    void usageChanged();
    void updatesChanged();
    void tasksChanged();
    void accountAdded(QString agent, QString name);

private:
    CommandSink& m_commands;
    QString m_computer;
    QHash<QString, AgentLauncherModel*> m_computers;

    QVariantList m_agents;
    qint64 m_refreshedAt = 0;
    bool m_refreshesAgain = false;
    QVariantMap m_models;
    QStringList m_loadingModels;
    /// Agents whose provider is asked for its models when the quick answer has none.
    QSet<QString> m_asksForModels;
    QVariantMap m_choice;
    /// Counts what the person chose here, so that an answer from before it changes nothing.
    int m_changes = 0;
    QString m_accountError;

    QVariantMap m_places;
    QVariantMap m_listing;
    bool m_openingFolder = false;
    QString m_folderError;

    QVariantMap m_usage;
    bool m_usageRead = false;

    QVariantMap m_updates;
    bool m_updatesChecked = false;
    bool m_checksUpdatesAgain = false;
    bool m_checksUpdatesForce = false;
    QVariantMap m_serverTasks;
    QVariantMap m_localTaskErrors;
    QVariantMap m_tasks;
    qint64 m_tasksRevision = -1;
    bool m_watchingTasks = false;

    /// Asks the computer of this launcher.
    QString ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered);
    void adoptAgents(QVariantList agents);
    [[nodiscard]] QVariantMap plan(const QVariantMap& info) const;
    void change(const QJsonObject& change);
    void adopt(const QJsonObject& choice, int asOf);

    void start(const QString& kind, QLatin1StringView type, const QString& agent);
    /// Whether an agent finished.
    bool adoptTasks(const QJsonObject& answer, qint64 requestedAt);
    void rebuildTasks();
    void pollTasks(bool initial);
};
}
