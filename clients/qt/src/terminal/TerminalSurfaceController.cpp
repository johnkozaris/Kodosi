#include "terminal/TerminalSurfaceController.hpp"

#include "terminal/TerminalView.hpp"

#include <kodosi_runtime.h>

#include <algorithm>
#include <chrono>
#include <utility>

namespace kodosi {
namespace {

constexpr std::chrono::seconds checkpointWait { 15 };

}

TerminalSurfaceController::TerminalSurfaceController(
    TerminalSessionRegistry& registry, RuntimeBridge& runtime, SessionCatalogModel& sessions)
    : m_registry(registry)
    , m_runtime(runtime)
    , m_sessions(sessions)
{
    m_attachmentRetryTimer.setSingleShot(true);
    m_attachmentRetryTimer.setInterval(250);
    connect(&m_attachmentRetryTimer, &QTimer::timeout, this, &TerminalSurfaceController::retryPendingAttachments);
    connect(&runtime, &RuntimeBridge::runningChanged, this, &TerminalSurfaceController::waitForCatalog);
    connect(&sessions, &SessionCatalogModel::received, this, &TerminalSurfaceController::reconcile);
    connect(&sessions, &SessionCatalogModel::forgotten, this, &TerminalSurfaceController::waitForCatalog);
}

void TerminalSurfaceController::bind(TerminalView* view, const QString& sessionId)
{
    const auto* session = m_sessions.session(sessionId);
    if (session ? session->blocked() : !m_waitingForFreshCatalog) {
        emit attachmentLost(view, sessionId, {});
        return;
    }
    auto* binding = bindingOf(view);
    if (binding == nullptr) {
        watch(view);
        binding = &m_bindings.emplaceBack();
        binding->view = view;
    }
    if (binding->sessionId != sessionId) {
        release(*binding);
        binding->sessionId = sessionId;
        binding->runtimeIncarnationId = session ? session->incarnationId : QString {};
    }
    view->setCanType(session && session->canControl);
    tryAttach(*binding);
}

void TerminalSurfaceController::detach(TerminalView* view)
{
    auto* binding = bindingOf(view);
    if (binding == nullptr) {
        return;
    }
    release(*binding);
    disconnect(view, nullptr, this, nullptr);
    m_bindings.removeIf([view](const Binding& candidate) { return candidate.view == view; });
}

TerminalSurfaceController::Binding* TerminalSurfaceController::bindingOf(const TerminalView* view)
{
    const auto found = std::ranges::find(m_bindings, view, &Binding::view);
    return found == m_bindings.end() ? nullptr : &*found;
}

void TerminalSurfaceController::watch(TerminalView* view)
{
    connect(view, &QObject::destroyed, this, [this, view] {
        m_bindings.removeIf([view](const Binding& binding) { return binding.view == view; });
    });
    connect(view, &TerminalView::terminalReadyChanged, this, [this, view] {
        auto* binding = bindingOf(view);
        if (binding != nullptr && view->terminalReady() && binding->checkpointTimer != nullptr) {
            cancelCheckpointTimeout(*binding);
            emit attachmentReady(view, binding->sessionId);
        }
    });
    connect(view, &TerminalView::connectionCompleted, this, [this, view](const std::int32_t result) {
        auto* binding = bindingOf(view);
        if (binding == nullptr) {
            return;
        }
        if (result != KODOSI_FFI_OK) {
            release(*binding);
            tryAgainOrLose(*binding, CommandSink::words(result));
        } else if (binding->checkpointTimer == nullptr) {
            emit attachmentReady(view, binding->sessionId);
        }
    });
    connect(view, &TerminalView::terminalClosed, this, [this, view](const QString& reason) {
        if (auto* binding = bindingOf(view)) {
            lose(*binding, reason.isEmpty() ? tr("The session closed.") : reason);
        }
    });
    connect(view, &TerminalView::fellBehind, this, [this, view] {
        if (auto* binding = bindingOf(view)) {
            lose(*binding, CommandSink::words(KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED));
        }
    });
}

void TerminalSurfaceController::release(Binding& binding)
{
    cancelCheckpointTimeout(binding);
    binding.retryPending = false;
    if (binding.attached()) {
        binding.subscription = {};
        binding.view->detach();
    }
}

void TerminalSurfaceController::lose(Binding& binding, const QString& reason)
{
    release(binding);
    emit attachmentLost(binding.view, binding.sessionId, reason);
}

void TerminalSurfaceController::waitForCatalog()
{
    m_waitingForFreshCatalog = true;
    for (auto& binding : m_bindings) {
        binding.view->setCanType(false);
        release(binding);
        binding.runtimeIncarnationId.clear();
    }
}

void TerminalSurfaceController::reconcile()
{
    m_waitingForFreshCatalog = false;
    QVector<Binding> gone;
    for (auto& binding : m_bindings) {
        const auto* session = m_sessions.session(binding.sessionId);
        if (!session || session->blocked()) {
            gone.push_back(binding);
            continue;
        }
        binding.view->setCanType(session->canControl);
        const auto connected = !session->connectable() || session->connected();
        if (std::exchange(binding.runtimeConnected, connected) != connected) {
            binding.retryPending = false;
        }
        const auto restarted = std::exchange(binding.runtimeIncarnationId, session->incarnationId) != session->incarnationId;
        if (restarted || !connected || !m_runtime.isRunning()) {
            release(binding);
        }
        tryAttach(binding);
    }
    for (const auto& binding : std::as_const(gone)) {
        detach(binding.view);
        emit attachmentLost(binding.view, binding.sessionId, tr("The session closed."));
    }
}

void TerminalSurfaceController::tryAttach(Binding& binding)
{
    const auto* session = m_sessions.session(binding.sessionId);
    if (binding.attached() || binding.retryPending || !m_runtime.isRunning()
        || m_waitingForFreshCatalog || binding.runtimeIncarnationId.isEmpty()
        || (session && session->connectable() && (!session->connected() || session->away()))) {
        return;
    }
    const auto shared = std::ranges::find_if(m_bindings, [&](const Binding& other) {
        return other.attached() && other.sessionId == binding.sessionId
            && other.runtimeIncarnationId == binding.runtimeIncarnationId;
    });
    const auto joins = shared != m_bindings.end();
    const auto subscription = joins
        ? shared->subscription
        : TerminalSubscription {
              .sessionId = binding.sessionId,
              .subscriptionId = CommandSink::newId(),
              .generation = ++m_nextSubscriptionGeneration,
          };
    if (const auto attached
        = binding.view->attach(m_registry, m_runtime, subscription, binding.runtimeIncarnationId, ++m_nextSurfaceGeneration);
        !attached) {
        tryAgainOrLose(binding, attached.error().message);
        return;
    }
    binding.subscription = subscription;
    if (joins && !binding.view->terminalReady()) {
        armCheckpointTimeout(binding);
    }
}

void TerminalSurfaceController::tryAgainOrLose(Binding& binding, const QString& reason)
{
    const auto* session = m_sessions.session(binding.sessionId);
    if (!session || !session->connectable()) {
        lose(binding, reason);
        return;
    }
    binding.retryPending = true;
    if (!m_attachmentRetryTimer.isActive()) {
        m_attachmentRetryTimer.start();
    }
}

void TerminalSurfaceController::retryPendingAttachments()
{
    for (auto& binding : m_bindings) {
        if (std::exchange(binding.retryPending, false)) {
            tryAttach(binding);
        }
    }
}

void TerminalSurfaceController::armCheckpointTimeout(Binding& binding)
{
    auto* timer = new QTimer(binding.view);
    timer->setSingleShot(true);
    binding.checkpointTimer = timer;
    connect(timer, &QTimer::timeout, this, [this, view = binding.view] {
        if (auto* late = bindingOf(view)) {
            lose(*late, CommandSink::words(KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED));
        }
    });
    timer->start(checkpointWait);
}

void TerminalSurfaceController::cancelCheckpointTimeout(Binding& binding)
{
    if (binding.checkpointTimer != nullptr) {
        binding.checkpointTimer->stop();
        binding.checkpointTimer->deleteLater();
        binding.checkpointTimer = nullptr;
    }
}

}
