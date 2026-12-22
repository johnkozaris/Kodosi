#pragma once

#include "runtime/CommandSink.hpp"

#include <QJsonObject>
#include <QObject>
#include <QString>

namespace kodosi {
/// The sign-in of this device, and whether the server can be reached.
class AccountModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool signedIn READ signedIn NOTIFY accountChanged FINAL)
    Q_PROPERTY(bool signingIn READ signingIn NOTIFY loginChanged FINAL)
    Q_PROPERTY(QString restoring MEMBER m_restoring NOTIFY loginChanged FINAL)
    Q_PROPERTY(QString credentialStore MEMBER m_credentialStore NOTIFY loginChanged FINAL)
    Q_PROPERTY(QString credentialFolder MEMBER m_credentialFolder NOTIFY loginChanged FINAL)
    Q_PROPERTY(QString userId READ userId NOTIFY accountChanged FINAL)
    Q_PROPERTY(QString displayName READ displayName NOTIFY accountChanged FINAL)
    Q_PROPERTY(QString signInPage MEMBER m_signInPage NOTIFY loginChanged FINAL)
    Q_PROPERTY(bool deleting MEMBER m_deleting NOTIFY deletionChanged FINAL)
    Q_PROPERTY(QString deletionUri MEMBER m_deletionUri NOTIFY deletionChanged FINAL)
    Q_PROPERTY(bool online READ online NOTIFY onlineChanged FINAL)

public:
    explicit AccountModel(CommandSink& commands);

    [[nodiscard]] QString userId() const { return m_commands.account().userId; }
    [[nodiscard]] bool signedIn() const { return !userId().isEmpty(); }
    [[nodiscard]] bool signingIn() const { return m_finalizing || !m_signInPage.isEmpty(); }
    [[nodiscard]] bool finalizing() const { return m_finalizing; }
    [[nodiscard]] QString displayName() const { return m_displayName; }
    [[nodiscard]] bool online() const { return m_online; }

    Q_INVOKABLE void login();
    Q_INVOKABLE void cancelLogin();
    Q_INVOKABLE void logout() { m_commands.perform(QLatin1StringView("auth.logout")); }
    Q_INVOKABLE void deleteAccount();
    Q_INVOKABLE void cancelDeletion();
    Q_INVOKABLE void retryConnection() { m_commands.perform(QLatin1StringView("connection.retry")); }

    /// The runtime looks for the sign-in that this device keeps.
    void restore(const QJsonObject& event);
    /// The runtime knows who is signed in, if anyone is.
    void settle(const QJsonObject& event);
    void reset();

signals:
    void accountChanged();
    void loginChanged();
    void deletionChanged();
    void onlineChanged();
    void signInPageReady(const QString& page);
    void browserAnswered();

private:
    CommandSink& m_commands;
    QString m_displayName;
    QString m_signInPage;
    QString m_deletionUri;
    QString m_restoring;
    QString m_credentialStore;
    QString m_credentialFolder;
    bool m_finalizing = true;
    bool m_cancelling = false;
    bool m_deleting = false;
    bool m_online = true;

    void receivePlace(const QJsonObject& event);
    void endDeletion();
    void setOnline(bool value);
};
}
