#pragma once

#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class AccountModel;
class CommandSink;

/// The devices of the account: which may use it, which wait for that, and which of them are awake.
class DevicesModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList devices MEMBER m_devices NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList requests MEMBER m_requests NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList waitingRequests READ waitingRequests NOTIFY changed FINAL)
    Q_PROPERTY(bool approvalNoticeDismissed MEMBER m_approvalNoticeDismissed NOTIFY changed FINAL)
    Q_PROPERTY(QString offerState MEMBER m_offerState NOTIFY changed FINAL)
    Q_PROPERTY(QStringList offerQr MEMBER m_offerQr NOTIFY changed FINAL)
    Q_PROPERTY(QString offerDetail MEMBER m_offerDetail NOTIFY changed FINAL)
    Q_PROPERTY(QString newRecoveryKey MEMBER m_newRecoveryKey NOTIFY changed FINAL)
    Q_PROPERTY(bool hasRecoveryKey READ hasRecoveryKey NOTIFY changed FINAL)
    Q_PROPERTY(bool hasOtherDevices READ hasOtherDevices NOTIFY changed FINAL)
    /// The person's computers as the runtime lists them, this one first: which each is and what it can do now.
    Q_PROPERTY(QVariantList machines MEMBER m_machines NOTIFY changed FINAL)
    /// The same computers by their id.
    Q_PROPERTY(QVariantMap power MEMBER m_power NOTIFY changed FINAL)
    /// Those where a session can start from here now, and those that sleep.
    Q_PROPERTY(QVariantList computers READ computers NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList asleep READ asleep NOTIFY changed FINAL)
    Q_PROPERTY(QString keepAwake MEMBER m_keepAwake NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap computerIcons READ computerIcons NOTIFY changed FINAL)
    Q_PROPERTY(bool checking READ checking NOTIFY changed FINAL)
    Q_PROPERTY(QString checkedLabel MEMBER m_checkedLabel NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap pendingReset MEMBER m_pendingReset NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap waitingReset READ waitingReset NOTIFY changed FINAL)

public:
    DevicesModel(CommandSink& commands, const AccountModel& account);

    [[nodiscard]] QVariantList waitingRequests() const;
    [[nodiscard]] bool hasRecoveryKey() const;
    [[nodiscard]] bool hasOtherDevices() const;
    [[nodiscard]] QVariantList computers() const;
    [[nodiscard]] QVariantMap computerIcons() const;
    [[nodiscard]] QVariantList asleep() const;
    [[nodiscard]] bool checking() const;
    [[nodiscard]] QVariantMap waitingReset() const;
    /// The day and time after which a device may start fresh.
    Q_INVOKABLE [[nodiscard]] QString readyAt(const QVariantMap& reset) const;

    Q_INVOKABLE void revoke(const QString& deviceId) { act("devices.revoke", "deviceId", deviceId); }
    Q_INVOKABLE void sleep(const QString& deviceId) { act("power.sleep", "computer", deviceId); }
    Q_INVOKABLE void wake(const QString& deviceId) { act("power.wake", "deviceId", deviceId); }
    Q_INVOKABLE void testWake(const QString& deviceId) { act("power.test", "deviceId", deviceId); }
    Q_INVOKABLE void setKeepAwake(const QString& keepAwake, const QString& deviceId = {});
    Q_INVOKABLE bool approve(const QString& code);
    Q_INVOKABLE void confirmApproval();
    Q_INVOKABLE void dropApproval();
    Q_INVOKABLE void offer();
    Q_INVOKABLE void endOffer();
    Q_INVOKABLE void stopReset() { act("devices.reset.cancel", "resetId", m_pendingReset.value(QStringLiteral("resetId")).toString()); }
    Q_INVOKABLE void makeRecoveryKey();
    Q_INVOKABLE void copyNewRecoveryKey();
    Q_INVOKABLE void forgetNewRecoveryKey();
    Q_INVOKABLE void dismissRequests();
    Q_INVOKABLE void dismissApprovalNotice();
    void reset();

signals:
    void changed();

private:
    CommandSink& m_commands;
    const AccountModel& m_account;
    QVariantList m_devices;
    QVariantList m_machines;
    QVariantMap m_power;
    QString m_keepAwake = QStringLiteral("agents");
    /// The devices that ask to use the account, and those questions that the person put away.
    QVariantList m_requests;
    QStringList m_dismissedRequests;
    /// The code that the person typed, and the device that it belongs to.
    QString m_checkedCode;
    QString m_checkedLabel;
    bool m_approvalNoticeDismissed = false;
    /// This device lets a new one in.
    QString m_offerState;
    QStringList m_offerQr;
    QString m_offerDetail;
    QVariantMap m_pendingReset;
    QString m_dismissedReset;
    QString m_newRecoveryKey;

    void act(const char* command, const char* field = nullptr, const QString& value = {});
    void showOffer(const QString& state, const QString& detail = {}, const QStringList& qr = {});
};
}
