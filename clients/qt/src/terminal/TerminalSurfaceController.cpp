#include "terminal/TerminalSurfaceController.hpp"

#include "terminal/TerminalView.hpp"

#include <kodosi_runtime.h>

#include <algorithm>
#include <utility>

namespace kodosi {

TerminalSurfaceController::TerminalSurfaceController(RuntimeBridge& runtime, SessionCatalogModel& sessions)
    : m_runtime(runtime)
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
    connect(view, &TerminalView::connectionCompleted, this, [this, view](const std::int32_t result) {
        auto* binding = bindingOf(view);
        if (binding == nullptr) {
            return;
        }
        if (result != KODOSI_FFI_OK) {
            release(*binding);
            tryAgainOrLose(*binding, CommandSink::words(result));
        } else {
            emit attachmentReady(view, binding->sessionId);
        }
    });
    connect(view, &TerminalView::terminalClosed, this, [this, view](const QString& reason) {
        if (auto* binding = bindingOf(view)) {
            lose(*binding, reason.isEmpty() ? tr("The session closed.") : reason);
        }
    });
}

void TerminalSurfaceController::release(Binding& binding)
{
    binding.retryPending = false;
    binding.view->detach();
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
        const auto connected = !session->connectable() || session->connected;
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
    if (binding.view->attached() || binding.retryPending || !m_runtime.isRunning()
        || m_waitingForFreshCatalog || binding.runtimeIncarnationId.isEmpty()
        || (session && session->connectable() && (!session->connected || session->away))) {
        return;
    }
    if (const auto attached = binding.view->attach(m_runtime, binding.sessionId, binding.runtimeIncarnationId); !attached) {
        tryAgainOrLose(binding, attached.error().message);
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

}
