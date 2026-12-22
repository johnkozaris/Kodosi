#include "platform/windows/ToastNotificationDriver.hpp"

#include "app/AppActivation.hpp"

#include <QMetaObject>

#include <mutex>

#include <winrt/Windows.Data.Xml.Dom.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.UI.Notifications.h>

namespace kodosi {
namespace {

namespace notifications = winrt::Windows::UI::Notifications;
using winrt::Windows::Data::Xml::Dom::XmlDocument;

winrt::hstring wide(const QString& text)
{
    return { reinterpret_cast<const wchar_t*>(text.utf16()), static_cast<winrt::hstring::size_type>(text.size()) };
}

XmlDocument content(const DesktopNotification& notification)
{
    XmlDocument xml;
    xml.LoadXml(
        LR"(<toast activationType="protocol"><visual><binding template="ToastGeneric"><text/><text/></binding></visual></toast>)");
    xml.DocumentElement().SetAttribute(L"launch", wide(notificationLink(notification.sessionId)));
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

    void closed(const QString& sessionId, quint64 number)
    {
        const std::lock_guard lock(mutex);
        if (driver)
            QMetaObject::invokeMethod(
                driver, [target = driver, sessionId, number] { target->forget(sessionId, number); }, Qt::QueuedConnection);
    }
};

ToastNotificationDriver::ToastNotificationDriver()
    : m_relay(std::make_shared<Relay>())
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
    // Replacements share a Windows tag. An old callback may already be queued on the UI thread.
    const auto number = ++m_number;
    m_posted.insert(notification.sessionId, number);
    const auto closed = [relay = m_relay, sessionId = notification.sessionId, number] { relay->closed(sessionId, number); };
    try {
        notifications::ToastNotification toast(content(notification));
        toast.Tag(wide(notification.sessionId));
        toast.SuppressPopup(notification.cue == NotificationCue::List);
        toast.Dismissed([closed](const auto&, const notifications::ToastDismissedEventArgs& args) {
            if (args.Reason() == notifications::ToastDismissalReason::UserCanceled)
                closed();
        });
        toast.Failed([closed](const auto&, const auto&) { closed(); });
        notifications::ToastNotificationManager::CreateToastNotifier().Show(toast);
    } catch (const winrt::hresult_error&) {
        closed();
    }
}

void ToastNotificationDriver::forget(const QString& sessionId, quint64 number)
{
    if (m_posted.value(sessionId) != number)
        return;
    m_posted.remove(sessionId);
    emit closed(sessionId);
}

void ToastNotificationDriver::withdraw(const QString& sessionId)
{
    if (!m_posted.remove(sessionId))
        return;
    try {
        notifications::ToastNotificationManager::History().Remove(wide(sessionId));
    } catch (const winrt::hresult_error&) {
    }
}

}
