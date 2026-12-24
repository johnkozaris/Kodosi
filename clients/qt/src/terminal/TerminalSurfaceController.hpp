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

    /// Shows the terminal of a session in a view, also again after the view lost it.
    Q_INVOKABLE void bind(kodosi::TerminalView* view, const QString& sessionId);
    Q_INVOKABLE void detach(kodosi::TerminalView* view);

signals:
    void attachmentReady(kodosi::TerminalView* view, QString sessionId);
    /// The view has no terminal now. The reason is empty when the session is not there to be shown.
    void attachmentLost(kodosi::TerminalView* view, QString sessionId, QString reason);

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
    static void release(Binding& binding);
    void lose(Binding& binding, const QString& reason);
    void waitForCatalog();
    void reconcile();
    void tryAttach(Binding& binding);
    /// A session elsewhere is tried again by itself, because its connection can come any moment.
    void tryAgainOrLose(Binding& binding, const QString& reason);
    void retryPendingAttachments();
    void armCheckpointTimeout(Binding& binding);
    static void cancelCheckpointTimeout(Binding& binding);
};

}
