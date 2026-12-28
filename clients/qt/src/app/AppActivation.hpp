#pragma once

#include <QByteArray>
#include <QByteArrayView>
#include <QList>
#include <QObject>
#include <QString>

#include <cstdint>
#include <functional>
#include <optional>

namespace kodosi {

/// What a second start of the app hands to the one that runs.
struct AppActivation {
    /// The session of a notification or of a link that the person opened.
    QString sessionId;
    QString token;
    QString appVersion;

    [[nodiscard]] QByteArray toJson() const;
    [[nodiscard]] static AppActivation fromJson(QByteArrayView json);
};

/// Keeps what comes from the runtime's threads until the window is there.
class AppActivations final : public QObject {
public:
    static void receive(const uint8_t* json, uintptr_t length, void* activations);
    void setHandler(std::function<void(const AppActivation&)> handler);

private:
    std::function<void(const AppActivation&)> m_handler;
    QList<AppActivation> m_waiting;
};

/// Windows starts the app with this link when a person opens a notification.
[[nodiscard]] QString notificationLink(const QString& sessionId);
/// The session that such a link names, or a `kodosi://session/<id>` link that a person opened, as on the Mac.
[[nodiscard]] std::optional<QString> linkedSession(const QString& link);

[[nodiscard]] bool isSafeActivationToken(const QString& token);
[[nodiscard]] QString takeActivationToken();
void withActivationToken(const QString& token, const std::function<void()>& action);

}
