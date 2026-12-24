#pragma once

#include "runtime/RuntimeBridge.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "terminal/TerminalSessionRegistry.hpp"

#include <QObject>
#include <QPointer>
#include <QTimer>
#include <QVector>

#include <cstdint>

namespace kodosi {

class TerminalView;

/// Connects each view with the terminal of its session, as soon as and as long as that can be reached.
class TerminalSurfaceController final : public QObject {
    Q_OBJECT

public:
    TerminalSurfaceController(TerminalSessionRegistry& registry, RuntimeBridge& runtime, SessionCatalogModel& sessions);

    Q_INVOKABLE [[nodiscard]] bool bind(kodosi::TerminalView* view, const QString& sessionId);
    Q_INVOKABLE [[nodiscard]] bool retry(kodosi::TerminalView* view, const QString& sessionId);
    Q_INVOKABLE void detach(kodosi::TerminalView* view);

signals:
    void attachmentRejected(kodosi::TerminalView* surface, QString sessionId, QString reason);
    void attachmentReady(kodosi::TerminalView* surface, QString sessionId);

private:
    struct Binding {
        TerminalView* view = nullptr;
        QString sessionId;
        QString runtimeIncarnationId;
        /// Empty while the view is not attached.
        TerminalSubscription subscription;
        QPointer<QTimer> checkpointTimer;
        bool retryPending = false;
        bool runtimeConnected = false;

        [[nodiscard]] bool attached() const { return !subscription.subscriptionId.isEmpty(); }
    };

    TerminalSessionRegistry& m_registry;
    RuntimeBridge& m_runtime;
    SessionCatalogModel& m_sessions;
    QVector<Binding> m_bindings;
    std::uint64_t m_nextSubscriptionGeneration = 0;
    std::uint64_t m_nextSurfaceGeneration = 0;
    QTimer m_attachmentRetryTimer;
    bool m_waitingForFreshCatalog = true;

    [[nodiscard]] Binding* bindingOf(const TerminalView* view);
    void watch(TerminalView* view);
    /// The view lets its terminal go. The binding stays and can attach again.
    void release(Binding& binding);
    void waitForCatalog();
    void reconcile();
    void tryAttach(Binding& binding);
    void scheduleRemoteRetry(Binding& binding, const QString& reason);
    void retryPendingAttachments();
    void armCheckpointTimeout(Binding& binding);
    static void cancelCheckpointTimeout(Binding& binding);
};

}
