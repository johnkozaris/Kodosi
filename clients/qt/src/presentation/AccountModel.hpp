#pragma once

#include "runtime/CommandSink.hpp"

#include <QJsonObject>
#include <QObject>
#include <QString>
#include <QVariantMap>

namespace kodosi {
/// The sign-in of this device, as the runtime says it, and whether the server can be reached. Nothing here changes
/// the sign-in but the runtime.
class AccountModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString userId READ userId NOTIFY changed FINAL)
    /// Where the sign-in is, such as "browser", "choosing" or "ready".
    Q_PROPERTY(QString step READ step NOTIFY changed FINAL)
    /// What went wrong, or what Kodosi waits for.
    Q_PROPERTY(QString message READ message NOTIFY changed FINAL)
    /// What else belongs to the step: done, page, code, qr, reset, deletion, deviceId and where the keys are.
    Q_PROPERTY(QVariantMap state MEMBER m_state NOTIFY changed FINAL)
    Q_PROPERTY(QString displayName READ displayName NOTIFY changed FINAL)
    Q_PROPERTY(bool signedIn READ signedIn NOTIFY changed FINAL)
    /// Somebody is signed in, and a device of theirs trusts this one.
    Q_PROPERTY(bool ready READ ready NOTIFY changed FINAL)
    /// Kodosi signs in by itself, or finishes what the person did on the page.
    Q_PROPERTY(bool signingIn READ signingIn NOTIFY changed FINAL)
    Q_PROPERTY(bool online READ online NOTIFY onlineChanged FINAL)

public:
    explicit AccountModel(CommandSink& commands);

    [[nodiscard]] QString userId() const { return m_commands.account().userId; }
    [[nodiscard]] bool signedIn() const { return !userId().isEmpty(); }
    [[nodiscard]] QString step() const { return m_state.value(QStringLiteral("step")).toString(); }
    [[nodiscard]] QString message() const { return m_state.value(QStringLiteral("message")).toString(); }
    [[nodiscard]] QString displayName() const { return m_state.value(QStringLiteral("displayName")).toString(); }
    [[nodiscard]] QString deviceId() const { return m_state.value(QStringLiteral("deviceId")).toString(); }
    [[nodiscard]] bool ready() const { return step() == QLatin1StringView("ready"); }
    [[nodiscard]] bool signingIn() const { return step() == QLatin1StringView("restoring") || step() == QLatin1StringView("finishing"); }
    [[nodiscard]] bool online() const { return m_online; }

    Q_INVOKABLE void login();
    Q_INVOKABLE void cancelLogin() { go("auth.login.cancel"); }
    Q_INVOKABLE void logout() { m_commands.perform(QLatin1StringView("auth.logout")); }
    Q_INVOKABLE void requestApproval() { go("devices.link.startSelf"); }
    Q_INVOKABLE void cancelApproval() { go("devices.link.cancelSelf"); }
    Q_INVOKABLE void useRecoveryKey(const QString& key) { go("devices.recovery.use", { { QStringLiteral("key"), key } }); }
    Q_INVOKABLE void startFresh() { go("devices.reset"); }
    Q_INVOKABLE void stopReset();
    Q_INVOKABLE void deleteAccount() { m_commands.perform(QLatin1StringView("auth.deleteAccount")); }
    Q_INVOKABLE void cancelDeletion() { m_commands.perform(QLatin1StringView("auth.deleteAccount.cancel")); }
    Q_INVOKABLE void retryConnection() { m_commands.perform(QLatin1StringView("connection.retry")); }
    /// The runtime is gone, and with it what it said of the sign-in.
    void forget();

signals:
    void changed();
    /// The step is another one than before. Nothing was before when the runtime tells it for the first time.
    void stepChanged(const QString& before);
    void onlineChanged();
    void signInPageReady(const QString& page);
    void deletionPageReady(const QString& page);
    void browserAnswered();

private:
    CommandSink& m_commands;
    QVariantMap m_state { { QStringLiteral("step"), QStringLiteral("restoring") } };
    /// The runtime said how it is.
    bool m_heard = false;
    bool m_online = true;

    void receive(const QJsonObject& event);
    /// Asks for something that shows by the state of the sign-in, also when it does not work.
    void go(const char* command, const QJsonObject& fields = {});
    void setOnline(bool value);
};
}
