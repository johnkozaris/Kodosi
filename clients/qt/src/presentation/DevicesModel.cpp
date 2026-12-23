#include "presentation/DevicesModel.hpp"
#include "runtime/CommandSink.hpp"

#include <algorithm>
#include <utility>

#include <QClipboard>
#include <QDateTime>
#include <QGuiApplication>
#include <QJsonArray>
#include <QLocale>
#include <QMimeData>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
QString idOf(const QVariant& device)
{
    return device.toMap().value(u"deviceId"_s).toString();
}

bool isRecoveryKey(const QVariant& device)
{
    return device.toMap().value(u"recoveryKey"_s).toBool();
}

QVariantList byLabel(QVariantList devices)
{
    const auto label = [](const QVariant& device) { return device.toMap().value(u"label"_s).toString(); };
    std::ranges::sort(devices, [&](const QVariant& left, const QVariant& right) {
        return QString::localeAwareCompare(label(left), label(right)) < 0;
    });
    return devices;
}

QStringList textsOf(const QJsonValue& value)
{
    return value.toVariant().toStringList();
}

// Clipboard histories and other devices must not keep the key.
void markPrivate(QMimeData& data)
{
#ifdef Q_OS_WIN
    const auto format = [](const char* name) {
        return u"application/x-qt-windows-mime;value=\"%1\""_s.arg(QLatin1StringView(name));
    };
    const QByteArray disallow(4, '\0');
    data.setData(format("ExcludeClipboardContentFromMonitorProcessing"), "1"_ba);
    data.setData(format("CanIncludeInClipboardHistory"), disallow);
    data.setData(format("CanUploadToCloudClipboard"), disallow);
#else
    data.setData(u"x-kde-passwordManagerHint"_s, "secret"_ba);
#endif
}
}

DevicesModel::DevicesModel(CommandSink& commands)
    : m_commands(commands)
{
    commands.hear("devices.list"_L1, this, [this](const QJsonObject& event) { receiveList(event); });
    commands.hear("devices.hosts"_L1, this, [this](const QJsonObject& event) {
        m_hosts = textsOf(event["deviceIds"_L1]);
        emit changed();
    });
    commands.hear("power.state"_L1, this, [this](const QJsonObject& event) {
        m_keepAwake = event["keepAwake"_L1].toString();
        m_power.clear();
        for (const auto& computer : event["computers"_L1].toArray())
            m_power.insert(computer["deviceId"_L1].toString(), computer.toObject().toVariantMap());
        emit changed();
    });
    commands.hear("devices.link.snapshot"_L1, this, [this](const QJsonObject& event) {
        m_requests = event["requests"_L1].toArray().toVariantList();
        emit changed();
    });
    commands.hear("devices.link.selfResolved"_L1, this, [this](const QJsonObject&) {
        m_approvalCode.clear();
        m_approvalQr.clear();
        emit changed();
        act("devices.refresh");
    });
    commands.hear("devices.link.resolved"_L1, this, [this](const QJsonObject&) { act("devices.refresh"); });
    commands.hear("devices.link.offerResolved"_L1, this, [this](const QJsonObject& event) {
        if (m_offerState != "shown"_L1)
            return;
        const auto message = event["message"_L1].toString();
        if (event["outcome"_L1] == "approved"_L1)
            showOffer(u"approved"_s, event["deviceLabel"_L1].toString());
        else
            showOffer(message.isEmpty() ? u"ended"_s : u"failed"_s, message);
    });
}

void DevicesModel::act(const char* command, const char* field, const QString& value)
{
    QJsonObject fields;
    if (field)
        fields.insert(QLatin1StringView(field), value);
    m_commands.perform(QLatin1StringView(command), fields);
}

void DevicesModel::receiveList(const QJsonObject& event)
{
    m_devices = event["devices"_L1].toArray().toVariantList();
    const auto self = event["selfDeviceId"_L1].toString();
    if (!m_selfDeviceId.isEmpty() && self != m_selfDeviceId)
        dropApproval();
    m_selfDeviceId = self;
    m_pendingReset = event["reset"_L1].toObject().toVariantMap();
    setEnrolled(event["localDeviceEnrolled"_L1].toBool());
    m_notice = m_enrolled ? QString {} : event["notice"_L1].toString();
    emit changed();
}

void DevicesModel::setEnrolled(bool enrolled)
{
    m_enrolled = enrolled;
    if (enrolled)
        m_notice.clear();
    else
        dropApproval();
    emit changed();
}

void DevicesModel::setKeepAwake(const QString& keepAwake, const QString& deviceId)
{
    QJsonObject fields { { u"keepAwake"_s, keepAwake } };
    if (!deviceId.isEmpty())
        fields.insert("computer"_L1, deviceId);
    m_commands.perform("power.keepAwake"_L1, fields);
}

bool DevicesModel::checking() const
{
    return m_commands.asks(this, "devices.link.check"_L1);
}

bool DevicesModel::approve(const QString& code)
{
    if (!m_enrolled || code.isEmpty() || !m_checkedCode.isEmpty())
        return false;
    m_checkedCode = code;
    m_commands.ask("devices.link.check"_L1, { { u"code"_s, code } }, this, [this](const CommandSink::Answer& answer) {
        m_checkedLabel = answer ? answer->value("deviceLabel"_L1).toString().trimmed() : QString {};
        if (m_checkedLabel.isEmpty())
            m_checkedCode.clear();
        if (!answer)
            m_commands.report(answer.error());
        emit changed();
    });
    emit changed();
    return true;
}

void DevicesModel::confirmApproval()
{
    if (!m_enrolled || m_checkedLabel.isEmpty())
        return;
    act("devices.link.approve", "code", m_checkedCode);
    dropApproval();
}

void DevicesModel::dropApproval()
{
    if (m_checkedCode.isEmpty())
        return;
    m_commands.forget(this, "devices.link.check"_L1);
    m_checkedCode.clear();
    m_checkedLabel.clear();
    emit changed();
}

void DevicesModel::requestApproval()
{
    m_commands.ask("devices.link.startSelf"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (!answer)
            return m_commands.report(answer.error());
        m_approvalCode = answer->value("code"_L1).toString();
        m_approvalQr = textsOf(answer->value("qr"_L1));
        emit changed();
    });
}

void DevicesModel::showOffer(const QString& state, const QString& detail, const QStringList& qr)
{
    m_offerState = state;
    m_offerDetail = detail;
    m_offerQr = qr;
    emit changed();
}

void DevicesModel::offer()
{
    showOffer(u"requesting"_s);
    m_commands.ask("devices.link.offer"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (answer)
            showOffer(u"shown"_s, {}, textsOf(answer->value("qr"_L1)));
        else
            showOffer(u"failed"_s, answer.error().message);
    });
}

void DevicesModel::endOffer()
{
    m_commands.forget(this, "devices.link.offer"_L1);
    if (m_offerState == "requesting"_L1 || m_offerState == "shown"_L1)
        act("devices.link.offer.cancel");
    showOffer({});
}

QVariantMap DevicesModel::waitingReset() const
{
    const auto id = m_pendingReset.value(u"resetId"_s).toString();
    if (id.isEmpty() || id == m_dismissedReset || m_pendingReset.value(u"thisDevice"_s).toBool())
        return {};
    return m_pendingReset;
}

QString DevicesModel::resetReadyAt() const
{
    const auto at = m_pendingReset.value(u"readyAtMs"_s);
    if (!at.isValid())
        return {};
    const auto ready = QDateTime::fromMSecsSinceEpoch(at.toLongLong());
    const QLocale locale;
    return locale.dayName(ready.date().dayOfWeek(), QLocale::LongFormat) + u' ' + locale.toString(ready.time(), QLocale::ShortFormat);
}

bool DevicesModel::hasRecoveryKey() const
{
    return std::ranges::any_of(m_devices, isRecoveryKey);
}

bool DevicesModel::hasOtherDevices() const
{
    return std::ranges::any_of(
        m_devices, [this](const QVariant& device) { return idOf(device) != m_selfDeviceId && !isRecoveryKey(device); });
}

QVariantList DevicesModel::computers() const
{
    auto computers = m_devices;
    computers.removeIf([this](const QVariant& device) {
        return !m_hosts.contains(idOf(device)) || idOf(device) == m_selfDeviceId || isRecoveryKey(device);
    });
    return byLabel(computers);
}

QVariantMap DevicesModel::computerIcons() const
{
#ifdef Q_OS_WIN
    const auto own = u"computer-windows"_s;
#else
    const auto own = u"computer-linux"_s;
#endif
    QVariantMap icons { { QString {}, own } };
    for (const auto& [id, power] : m_power.asKeyValueRange()) {
        if (const auto system = power.toMap().value(u"system"_s).toString(); !system.isEmpty())
            icons.insert(id, QString(u"computer-"_s + system));
    }
    if (!m_selfDeviceId.isEmpty())
        icons.insert(m_selfDeviceId, own);
    return icons;
}

QVariantList DevicesModel::asleep() const
{
    auto asleep = m_devices;
    asleep.removeIf([this](const QVariant& device) {
        return m_power.value(idOf(device)).toMap().value(u"away"_s).toString() != "asleep"_L1;
    });
    return byLabel(asleep);
}

QVariantList DevicesModel::machines() const
{
    static const QVariantMap systems { { u"mac"_s, u"Mac"_s }, { u"windows"_s, u"Windows"_s }, { u"linux"_s, u"Linux"_s } };
    QVariantList own;
    QVariantList others;
    for (const auto& device : m_devices) {
        const auto power = m_power.value(idOf(device)).toMap();
        const bool self = idOf(device) == m_selfDeviceId;
        const bool online = self || m_hosts.contains(idOf(device));
        if (isRecoveryKey(device) || (!online && power.isEmpty()))
            continue;
        const auto away = power.value(u"away"_s).toString();
        QStringList kind { self ? tr("This computer") : systems.value(power.value(u"system"_s).toString()).toString(),
            self ? QString {} : away == "asleep"_L1 ? tr("Asleep") : away == "offline"_L1 ? tr("Offline") : QString {} };
        kind.removeAll(QString {});
        auto entry = device.toMap();
        entry.insert({ { u"own"_s, self }, { u"online"_s, online }, { u"kind"_s, kind.join(u" · "_s) }, { u"power"_s, power } });
        (self ? own : others).append(entry);
    }
    if (own.isEmpty())
        own.append(QVariantMap { { u"deviceId"_s, QString {} }, { u"label"_s, tr("This computer") }, { u"own"_s, true }, { u"online"_s, true } });
    return own + byLabel(others);
}

void DevicesModel::makeRecoveryKey()
{
    m_commands.ask("devices.recovery.create"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (!answer)
            return m_commands.report(answer.error());
        m_newRecoveryKey = answer->value("key"_L1).toString();
        emit changed();
    });
}

void DevicesModel::copyNewRecoveryKey()
{
    if (m_newRecoveryKey.isEmpty())
        return;
    auto* data = new QMimeData;
    data->setText(m_newRecoveryKey);
    markPrivate(*data);
    QGuiApplication::clipboard()->setMimeData(data);
}

void DevicesModel::forgetNewRecoveryKey()
{
    m_newRecoveryKey.clear();
    emit changed();
}

QVariantList DevicesModel::waitingRequests() const
{
    auto waiting = m_requests;
    waiting.removeIf([this](const QVariant& request) {
        return m_dismissedRequests.contains(request.toMap().value(u"requestId"_s).toString());
    });
    return waiting;
}

void DevicesModel::dismissRequests()
{
    m_dismissedReset = m_pendingReset.value(u"resetId"_s).toString();
    m_dismissedRequests.clear();
    for (const auto& request : std::as_const(m_requests))
        m_dismissedRequests.append(request.toMap().value(u"requestId"_s).toString());
    emit changed();
}

void DevicesModel::dismissApprovalNotice()
{
    m_approvalNoticeDismissed = true;
    emit changed();
}

void DevicesModel::reset()
{
    m_devices.clear();
    m_requests.clear();
    m_dismissedRequests.clear();
    m_pendingReset.clear();
    m_dismissedReset.clear();
    m_hosts.clear();
    m_power.clear();
    m_approvalCode.clear();
    m_approvalQr.clear();
    m_newRecoveryKey.clear();
    m_notice.clear();
    m_selfDeviceId.clear();
    m_approvalNoticeDismissed = false;
    showOffer({});
    setEnrolled(false);
}
}
