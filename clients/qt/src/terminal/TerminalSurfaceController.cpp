#include "terminal/TerminalSurfaceController.hpp"

#include "terminal/TerminalView.hpp"

#include <kodosi_runtime.h>

#include <QUuid>

#include <algorithm>
#include <array>
#include <utility>

namespace kodosi {

namespace {
    QString failureWords(const std::int32_t code)
    {
        std::array<char, KODOSI_FAILURE_WORDS_BYTES> words {};
        if (kodosi_failure_words(code, words.data(), words.size()) != 1) {
            return {};
        }
        return QString::fromUtf8(words.data());
    }
}

TerminalSurfaceController::TerminalSurfaceController(
    TerminalSessionRegistry& registry,
    RuntimeBridge& runtime,
    SessionCatalogModel& sessions,
    const int checkpointTimeoutMs,
    QObject* parent)
    : QObject(parent)
    , m_registry(registry)
    , m_runtime(runtime)
    , m_sessions(sessions)
    , m_checkpointTimeoutMs(checkpointTimeoutMs)
{
    m_attachmentRetryTimer.setSingleShot(true);
    m_attachmentRetryTimer.setInterval(250);
    connect(&m_attachmentRetryTimer, &QTimer::timeout, this, &TerminalSurfaceController::retryPendingAttachments);
    connect(&runtime, &RuntimeBridge::runningChanged, this, &TerminalSurfaceController::waitForCatalog);
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &TerminalSurfaceController::reconcile);
    connect(&sessions, &SessionCatalogModel::changed, this, [this] {
        if (!m_sessions.hasAuthoritativeSnapshot()) {
            waitForCatalog();
        }
    });
}

bool TerminalSurfaceController::bind(TerminalView* view, const QString& sessionId)
{
    const auto reject = [&](const QString& reason) {
        emit attachmentRejected(view, sessionId, reason);
        return false;
    };
    if (view == nullptr || sessionId.isEmpty()) {
        return reject(tr("The selected session is invalid."));
    }
    const auto incarnation = m_sessions.incarnationForSession(sessionId);
    if (!incarnation && !m_waitingForFreshCatalog) {
        return reject(tr("This session is no longer available."));
    }
    const auto session = m_sessions.presentationSession(sessionId);
    if (session && !session->canAttach) {
        return reject(tr("This session can no longer be shown."));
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
        binding->runtimeIncarnationId = incarnation.value_or(QString {});
    }
    view->setCanSendInput(session && session->canType);
    tryAttach(*binding);
    return true;
}

bool TerminalSurfaceController::retry(TerminalView* view, const QString& sessionId)
{
    const auto session = m_sessions.presentationSession(sessionId);
    if (!session || !session->canAttach || !m_sessions.incarnationForSession(sessionId)) {
        emit attachmentRejected(view, sessionId, tr("This session is no longer available."));
        return false;
    }
    if (auto* binding = bindingOf(view)) {
        release(*binding);
        binding->sessionId.clear();
    }
    return bind(view, sessionId);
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
    connect(view, &TerminalView::connectionCompleted, this, [this, view](const bool connected, const std::int32_t result) {
        auto* binding = bindingOf(view);
        if (binding == nullptr) {
            return;
        }
        if (!connected) {
            release(*binding);
            const auto words = failureWords(result);
            scheduleRemoteRetry(*binding, words.isEmpty() ? tr("The session could not connect.") : words);
        } else if (binding->checkpointTimer == nullptr) {
            emit attachmentReady(view, binding->sessionId);
        }
    });
    connect(view, &TerminalView::terminalClosed, this, [this, view] {
        if (auto* binding = bindingOf(view)) {
            release(*binding);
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

void TerminalSurfaceController::waitForCatalog()
{
    m_waitingForFreshCatalog = true;
    for (auto& binding : m_bindings) {
        binding.view->setCanSendInput(false);
        release(binding);
        binding.runtimeIncarnationId.clear();
    }
}

void TerminalSurfaceController::reconcile()
{
    m_waitingForFreshCatalog = false;
    QVector<Binding> gone;
    for (auto& binding : m_bindings) {
        const auto incarnation = m_sessions.incarnationForSession(binding.sessionId);
        const auto session = m_sessions.presentationSession(binding.sessionId);
        if (!incarnation || !session || !session->canAttach) {
            gone.push_back(binding);
            continue;
        }
        binding.view->setCanSendInput(session->canType);
        const auto connected = !session->isRemoteConnectable || session->canControl;
        if (std::exchange(binding.runtimeConnected, connected) != connected) {
            binding.retryPending = false;
        }
        const auto restarted = std::exchange(binding.runtimeIncarnationId, *incarnation) != *incarnation;
        if (restarted || !connected || !m_runtime.isRunning()) {
            release(binding);
        }
        tryAttach(binding);
    }
    for (const auto& binding : std::as_const(gone)) {
        detach(binding.view);
        emit attachmentRejected(binding.view, binding.sessionId, tr("This session was replaced or closed."));
    }
}

void TerminalSurfaceController::tryAttach(Binding& binding)
{
    const auto session = m_sessions.presentationSession(binding.sessionId);
    if (binding.attached() || binding.retryPending || !m_runtime.isRunning()
        || m_waitingForFreshCatalog || binding.runtimeIncarnationId.isEmpty()
        || (session && session->isRemoteConnectable && (!session->canControl || session->away))) {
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
              .subscriptionId = QUuid::createUuidV7().toString(QUuid::WithoutBraces),
              .generation = ++m_nextSubscriptionGeneration,
          };
    if (!binding.view->attach(
            m_registry, m_runtime, subscription, binding.runtimeIncarnationId, ++m_nextSurfaceGeneration)) {
        scheduleRemoteRetry(binding, tr("The session could not connect."));
        return;
    }
    binding.subscription = subscription;
    if (joins && !binding.view->terminalReady()) {
        armCheckpointTimeout(binding);
    }
}

void TerminalSurfaceController::scheduleRemoteRetry(Binding& binding, const QString& reason)
{
    const auto session = m_sessions.presentationSession(binding.sessionId);
    if (!session || !session->isRemoteConnectable) {
        emit attachmentRejected(binding.view, binding.sessionId, reason);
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
            release(*late);
            emit attachmentRejected(view, late->sessionId, tr("The terminal's screen did not arrive in time."));
        }
    });
    timer->start(m_checkpointTimeoutMs);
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
