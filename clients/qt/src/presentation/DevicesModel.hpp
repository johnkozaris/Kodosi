#pragma once

#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class CommandSink;

/// The devices of the account: which may use it, which wait for that, and which of them are awake.
class DevicesModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList devices MEMBER m_devices NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList requests MEMBER m_requests NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList waitingRequests READ waitingRequests NOTIFY changed FINAL)
    Q_PROPERTY(bool approvalNoticeDismissed MEMBER m_approvalNoticeDismissed NOTIFY changed FINAL)
    Q_PROPERTY(QString approvalCode MEMBER m_approvalCode NOTIFY changed FINAL)
    Q_PROPERTY(QStringList approvalQr MEMBER m_approvalQr NOTIFY changed FINAL)
    Q_PROPERTY(QString offerState MEMBER m_offerState NOTIFY changed FINAL)
    Q_PROPERTY(QStringList offerQr MEMBER m_offerQr NOTIFY changed FINAL)
    Q_PROPERTY(QString offerDetail MEMBER m_offerDetail NOTIFY changed FINAL)
    Q_PROPERTY(QString notice MEMBER m_notice NOTIFY changed FINAL)
    Q_PROPERTY(bool localDeviceEnrolled READ localDeviceEnrolled NOTIFY changed FINAL)
    Q_PROPERTY(QString selfDeviceId MEMBER m_selfDeviceId NOTIFY changed FINAL)
    Q_PROPERTY(QString newRecoveryKey MEMBER m_newRecoveryKey NOTIFY changed FINAL)
    Q_PROPERTY(bool hasRecoveryKey READ hasRecoveryKey NOTIFY changed FINAL)
    Q_PROPERTY(bool hasOtherDevices READ hasOtherDevices NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList computers READ computers NOTIFY changed FINAL)
    Q_PROPERTY(QString keepAwake MEMBER m_keepAwake NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap power MEMBER m_power NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap computerIcons READ computerIcons NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList asleep READ asleep NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList machines READ machines NOTIFY changed FINAL)
    Q_PROPERTY(bool checking READ checking NOTIFY changed FINAL)
    Q_PROPERTY(QString checkedLabel MEMBER m_checkedLabel NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap pendingReset MEMBER m_pendingReset NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap waitingReset READ waitingReset NOTIFY changed FINAL)
    /// The day and time after which the pending reset may go ahead.
    Q_PROPERTY(QString resetReadyAt READ resetReadyAt NOTIFY changed FINAL)

public:
    explicit DevicesModel(CommandSink& commands);

    [[nodiscard]] QVariantList waitingRequests() const;
    [[nodiscard]] bool localDeviceEnrolled() const { return m_enrolled; }
    [[nodiscard]] bool hasRecoveryKey() const;
    [[nodiscard]] bool hasOtherDevices() const;
    [[nodiscard]] QVariantList computers() const;
    [[nodiscard]] QVariantMap computerIcons() const;
    [[nodiscard]] QVariantList asleep() const;
    [[nodiscard]] QVariantList machines() const;
    [[nodiscard]] bool checking() const;
    [[nodiscard]] QVariantMap waitingReset() const;
    [[nodiscard]] QString resetReadyAt() const;

    Q_INVOKABLE void revoke(const QString& deviceId) { act("devices.revoke", "deviceId", deviceId); }
    Q_INVOKABLE void sleep(const QString& deviceId) { act("power.sleep", "computer", deviceId); }
    Q_INVOKABLE void wake(const QString& deviceId) { act("power.wake", "deviceId", deviceId); }
    Q_INVOKABLE void testWake(const QString& deviceId) { act("power.test", "deviceId", deviceId); }
    Q_INVOKABLE void setKeepAwake(const QString& keepAwake, const QString& deviceId = {});
    Q_INVOKABLE bool approve(const QString& code);
    Q_INVOKABLE void confirmApproval();
    Q_INVOKABLE void dropApproval();
    Q_INVOKABLE void requestApproval();
    Q_INVOKABLE void cancelApproval() { act("devices.link.cancelSelf"); }
    Q_INVOKABLE void offer();
    Q_INVOKABLE void endOffer();
    Q_INVOKABLE void startFresh() { act("devices.reset"); }
    Q_INVOKABLE void stopReset() { act("devices.reset.cancel", "resetId", m_pendingReset.value(QStringLiteral("resetId")).toString()); }
    Q_INVOKABLE void makeRecoveryKey();
    Q_INVOKABLE void useRecoveryKey(const QString& key) { act("devices.recovery.use", "key", key); }
    Q_INVOKABLE void copyNewRecoveryKey();
    Q_INVOKABLE void forgetNewRecoveryKey();
    Q_INVOKABLE void dismissRequests();
    Q_INVOKABLE void dismissApprovalNotice();
    /// Whether this device may use the account now.
    void setEnrolled(bool enrolled);
    void reset();

signals:
    void changed();

private:
    CommandSink& m_commands;
    QVariantList m_devices;
    QStringList m_hosts;
    QVariantMap m_power;
    QString m_keepAwake = QStringLiteral("agents");
    QString m_selfDeviceId;
    bool m_enrolled = false;
    QString m_notice;
    /// The devices that ask to use the account, and those questions that the person put away.
    QVariantList m_requests;
    QStringList m_dismissedRequests;
    /// The code that the person typed, and the device that it belongs to.
    QString m_checkedCode;
    QString m_checkedLabel;
    /// This device asks another one.
    QString m_approvalCode;
    QStringList m_approvalQr;
    bool m_approvalNoticeDismissed = false;
    /// This device lets a new one in.
    QString m_offerState;
    QStringList m_offerQr;
    QString m_offerDetail;
    QVariantMap m_pendingReset;
    QString m_dismissedReset;
    QString m_newRecoveryKey;

    void act(const char* command, const char* field = nullptr, const QString& value = {});
    void receiveList(const QJsonObject& event);
    void showOffer(const QString& state, const QString& detail = {}, const QStringList& qr = {});
};
}
