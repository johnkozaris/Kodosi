#include "platform/windows/ToastNotificationDriver.hpp"

#include <QCryptographicHash>
#include <QMetaObject>

#include <mutex>

#include <winrt/Windows.Data.Xml.Dom.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.UI.Notifications.h>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

namespace notifications = winrt::Windows::UI::Notifications;
using winrt::Windows::Data::Xml::Dom::XmlDocument;

winrt::hstring wide(const QString& text)
{
    return { reinterpret_cast<const wchar_t*>(text.utf16()), static_cast<winrt::hstring::size_type>(text.size()) };
}

winrt::hstring shortened(const QString& text)
{
    return wide(QString::fromLatin1(QCryptographicHash::hash(text.toUtf8(), QCryptographicHash::Sha256).toHex().left(32)));
}

winrt::hstring group(const QString& computer)
{
    return shortened(computer.isEmpty() ? u"this computer"_s : computer);
}

XmlDocument content(const DesktopNotification& notification)
{
    XmlDocument xml;
    xml.LoadXml(
        LR"(<toast activationType="protocol"><visual><binding template="ToastGeneric"><text/><text/></binding></visual></toast>)");
    xml.DocumentElement().SetAttribute(L"launch",
        wide(DeepLinkRouter::url({ .sessionId = notification.sessionId, .notification = true })));
    const auto texts = xml.GetElementsByTagName(L"text");
    texts.Item(0).InnerText(wide(notification.title));
    texts.Item(1).InnerText(wide(notification.body));
    if (notification.cue != NotificationCue::Sound) {
        const auto audio = xml.CreateElement(L"audio");
        audio.SetAttribute(L"silent", L"true");
        xml.DocumentElement().AppendChild(audio);
    }
    return xml;
}

}

struct ToastNotificationDriver::Relay {
    std::mutex mutex;
    ToastNotificationDriver* driver = nullptr;

    void closed(const QString& key, quint64 generation)
    {
        const std::lock_guard lock(mutex);
        if (driver)
            QMetaObject::invokeMethod(driver, [target = driver, key, generation] {
                target->closed(key, generation);
            }, Qt::QueuedConnection);
    }
};

ToastNotificationDriver::ToastNotificationDriver(QObject* parent)
    : DesktopNotificationDriver(parent)
    , m_relay(std::make_shared<Relay>())
{
    m_relay->driver = this;
}

ToastNotificationDriver::~ToastNotificationDriver()
{
    {
        const std::lock_guard lock(m_relay->mutex);
        m_relay->driver = nullptr;
    }
    try {
        notifications::ToastNotificationManager::History().Clear();
    } catch (const winrt::hresult_error&) {
    }
}

void ToastNotificationDriver::post(const DesktopNotification& notification)
{
    const auto key = notification.key;
    if (!notification.valid()) {
        withdraw(key);
        emit notificationClosed(key);
        return;
    }
    if (const auto previous = m_posted.constFind(key);
        previous != m_posted.cend() && previous->computer != notification.computer)
        withdraw(key);

    // Replacements share a Windows tag. An old callback may already be queued on the UI thread.
    const auto generation = ++m_generation;
    m_posted.insert(key, Posted { notification.computer, generation });
    try {
        notifications::ToastNotification toast(content(notification));
        toast.Tag(shortened(key));
        toast.Group(group(notification.computer));
        toast.SuppressPopup(notification.cue == NotificationCue::List);
        toast.Dismissed([relay = m_relay, key, generation](const auto&, const notifications::ToastDismissedEventArgs& args) {
            if (args.Reason() == notifications::ToastDismissalReason::UserCanceled)
                relay->closed(key, generation);
        });
        toast.Failed([relay = m_relay, key, generation](const auto&, const auto&) {
            relay->closed(key, generation);
        });
        notifications::ToastNotificationManager::CreateToastNotifier().Show(toast);
    } catch (const winrt::hresult_error&) {
        closed(key, generation);
    }
}

void ToastNotificationDriver::closed(const QString& key, quint64 generation)
{
    const auto entry = m_posted.find(key);
    if (entry == m_posted.end() || entry->generation != generation)
        return;
    m_posted.erase(entry);
    emit notificationClosed(key);
}

void ToastNotificationDriver::withdraw(const QString& key)
{
    const auto entry = m_posted.find(key);
    if (entry == m_posted.end())
        return;
    const auto computer = entry->computer;
    m_posted.erase(entry);
    try {
        notifications::ToastNotificationManager::History().Remove(shortened(key), group(computer));
    } catch (const winrt::hresult_error&) {
    }
}

}
