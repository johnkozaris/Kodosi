#include "terminal/TerminalSessionRegistry.hpp"
#include "logging/PerformanceSpan.hpp"

#include <QJsonDocument>
#include <QJsonObject>

#include <algorithm>
#include <atomic>
#include <deque>
#include <mutex>
#include <ranges>
#include <unordered_map>
#include <utility>
#include <vector>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

struct Entry {
    Entry(TerminalSessionRegistry::Listener listens, const TerminalKernelSettings& settings)
        : kernel(settings)
        , listener(std::move(listens))
    {
    }

    GhosttyTerminalKernel kernel;
    std::atomic_bool needsCheckpoint = true;
    std::mutex listenerMutex;
    /// Empty once the surface is gone.
    TerminalSessionRegistry::Listener listener;

    [[nodiscard]] bool waits() const { return needsCheckpoint.load(std::memory_order_acquire); }

    /// Answers whether the surface is still there.
    bool tell(TerminalEvent event)
    {
        std::scoped_lock lock(listenerMutex);
        if (listener)
            listener(std::move(event));
        return static_cast<bool>(listener);
    }

    bool show(GhosttyTerminalKernel::Result made)
    {
        return tell(made ? TerminalEvent(std::move(*made)) : TerminalEvent(std::move(made.error())));
    }

    void leave()
    {
        std::scoped_lock lock(listenerMutex);
        listener = nullptr;
    }
};

using Entries = std::vector<std::shared_ptr<Entry>>;

struct SessionEntry {
    TerminalSubscription subscription;
    std::unordered_map<std::uint64_t, std::shared_ptr<Entry>> surfaces;
    std::deque<std::uint64_t> seedRefreshSurfaceGenerations;
    bool checkpointAdmitted = false;

    Entries entriesThat(auto matches) const
    {
        Entries entries;
        for (const auto& [_, entry] : surfaces) {
            if (matches(entry))
                entries.push_back(entry);
        }
        return entries;
    }
};

bool waits(const std::shared_ptr<Entry>& entry)
{
    return entry->waits();
}

}

class TerminalSessionRegistry::Impl final {
public:
    static constexpr std::size_t maximumSurfacesPerSession = 8;
    static constexpr std::size_t maximumSeedRefreshCorrelations = 64;

    std::mutex mutex;
    std::unordered_map<QString, SessionEntry> sessions;

    /// The session, as long as it has this subscription. The caller holds the mutex.
    SessionEntry* current(const TerminalSubscription& subscription)
    {
        const auto session = sessions.find(subscription.sessionId);
        return session != sessions.end() && session->second.subscription == subscription
            ? &session->second
            : nullptr;
    }

    Entries exact(const TerminalSubscription& subscription)
    {
        std::scoped_lock lock(mutex);
        const auto* session = current(subscription);
        return session == nullptr ? Entries {} : session->entriesThat([](const auto&) { return true; });
    }

    struct CheckpointTargets {
        Entries entries;
        bool seedOnly;
    };

    std::optional<CheckpointTargets> checkpointTargets(
        const TerminalSubscription& subscription,
        const std::uint64_t nextSequence)
    {
        std::scoped_lock lock(mutex);
        auto* session = current(subscription);
        if (session == nullptr) {
            return std::nullopt;
        }
        const auto displaced = [nextSequence](const std::shared_ptr<Entry>& entry) {
            const auto applied = entry->kernel.nextSequence();
            return !waits(entry) && applied && *applied != nextSequence;
        };
        auto& seeds = session->seedRefreshSurfaceGenerations;
        if (std::ranges::any_of(std::views::values(session->surfaces), displaced)) {
            seeds.clear();
        }
        if (seeds.empty()) {
            return CheckpointTargets {
                .entries = session->entriesThat([&](const auto& entry) { return waits(entry) || displaced(entry); }),
                .seedOnly = false,
            };
        }
        // A surface that joined an open session asked for this checkpoint. The others go on from their own.
        CheckpointTargets targets {.entries = {}, .seedOnly = true};
        while (targets.entries.empty() && !seeds.empty()) {
            const auto surface = session->surfaces.find(seeds.front());
            seeds.pop_front();
            if (surface != session->surfaces.end() && waits(surface->second)) {
                targets.entries.push_back(surface->second);
            }
        }
        return targets;
    }

    /// The surfaces that joined while a checkpoint was installed.
    std::optional<Entries> pendingCheckpointTargets(const TerminalSubscription& subscription)
    {
        std::scoped_lock lock(mutex);
        auto* session = current(subscription);
        if (session == nullptr) {
            return std::nullopt;
        }
        auto entries = session->entriesThat(waits);
        if (entries.empty()) {
            session->checkpointAdmitted = true;
        }
        return entries;
    }
};

TerminalSessionRegistry::TerminalSessionRegistry()
    : m_impl(std::make_unique<Impl>())
{
}

TerminalSessionRegistry::~TerminalSessionRegistry()
{
    std::scoped_lock lock(m_impl->mutex);
    for (const auto& [_, session] : m_impl->sessions) {
        for (const auto& [__, entry] : session.surfaces)
            entry->leave();
    }
}

std::optional<TerminalSessionRegistry::SurfaceRegistration> TerminalSessionRegistry::registerSurface(
    const TerminalSurfaceIdentity& identity,
    Listener listener,
    TerminalKernelSettings settings)
{
    const auto& [subscription, generation] = identity;
    if (subscription.sessionId.isEmpty() || subscription.subscriptionId.isEmpty() || generation == 0) {
        return std::nullopt;
    }
    std::scoped_lock lock(m_impl->mutex);
    const auto [session, created] = m_impl->sessions.try_emplace(subscription.sessionId);
    auto& [owner, surfaces, seeds, checkpointAdmitted] = session->second;
    if (created) {
        owner = subscription;
    } else if (owner != subscription || surfaces.contains(generation)
        || surfaces.size() >= Impl::maximumSurfacesPerSession
        || (checkpointAdmitted && seeds.size() >= Impl::maximumSeedRefreshCorrelations)) {
        return std::nullopt;
    }
    if (checkpointAdmitted) {
        seeds.push_back(generation);
    }
    const auto entry = std::make_shared<Entry>(std::move(listener), settings);
    surfaces.emplace(generation, entry);
    return SurfaceRegistration {
        .kernel = {entry, &entry->kernel},
        .requiresConnection = created,
        .requiresRefresh = checkpointAdmitted,
    };
}

bool TerminalSessionRegistry::unregisterSurface(const TerminalSurfaceIdentity& identity)
{
    std::scoped_lock lock(m_impl->mutex);
    auto* session = m_impl->current(identity.subscription);
    if (session == nullptr) {
        return false;
    }
    const auto surface = session->surfaces.find(identity.surfaceGeneration);
    if (surface == session->surfaces.end()) {
        return false;
    }
    std::erase(session->seedRefreshSurfaceGenerations, identity.surfaceGeneration);
    surface->second->leave();
    session->surfaces.erase(surface);
    if (!session->surfaces.empty()) {
        return false;
    }
    m_impl->sessions.erase(identity.subscription.sessionId);
    return true;
}

void TerminalSessionRegistry::receiveData(TerminalData data) noexcept
{
    ScopedPerformanceSpan span(u"frame.apply"_s, 8);
    const auto entries = m_impl->exact(data.subscription);
    if (entries.empty())
        return span.setOutcome(u"stale"_s);
    for (const auto& entry : entries) {
        if (entry->waits())
            continue;
        if (auto written = entry->kernel.writeData(data); !written)
            entry->tell(std::move(written.error()));
        else if (*written)
            entry->tell(TerminalOutput {});
        if (auto clipboard = entry->kernel.takeClipboardOperations(); !clipboard.empty())
            entry->tell(std::move(clipboard));
    }
}

void TerminalSessionRegistry::receiveControl(TerminalControl control) noexcept
{
    ScopedPerformanceSpan span(u"frame.control"_s, 8);
    const auto entries = m_impl->exact(control.subscription);
    if (entries.empty())
        return span.setOutcome(u"stale"_s);
    const auto object = QJsonDocument::fromJson(control.json).object();
    const auto type = object["type"_L1].toString();
    const auto text = [&object](QLatin1StringView field) { return object[field].toString(); };
    const auto number = [&object](QLatin1StringView field) { return object[field].toInteger(); };
    std::optional<TerminalEvent> event;
    if (type == "term.closed"_L1)
        event = TerminalClosed { text("reason"_L1) };
    else if (type == "term.focusApplied"_L1 || type == "term.focusRejected"_L1)
        event = TerminalFocusOutcome { type == "term.focusApplied"_L1, text("requestId"_L1), text("reason"_L1) };
    else if (type == "term.resizeApplied"_L1 || type == "term.resizeRejected"_L1)
        event = TerminalResizeOutcome { type == "term.resizeApplied"_L1, text("requestId"_L1) };
    for (const auto& entry : entries) {
        if (event)
            entry->tell(*event);
        else if (type == "term.resize"_L1 && !entry->waits())
            entry->show(entry->kernel.applyResize(static_cast<std::uint64_t>(number("atSequence"_L1)),
                static_cast<std::uint16_t>(number("rows"_L1)), static_cast<std::uint16_t>(number("cols"_L1)),
                static_cast<std::uint32_t>(number("cellWidthPixels"_L1)), static_cast<std::uint32_t>(number("cellHeightPixels"_L1))));
    }
}

void TerminalSessionRegistry::receiveConnectResult(TerminalConnectResult result) noexcept
{
    for (const auto& entry : m_impl->exact(result.subscription))
        entry->tell(TerminalConnected { result.result });
}

bool TerminalSessionRegistry::installCheckpoint(
    TerminalCheckpoint checkpoint) noexcept
{
    ScopedPerformanceSpan span(u"frame.checkpoint"_s, 16);
    const auto targets = m_impl->checkpointTargets(checkpoint.subscription, checkpoint.nextSequence);
    if (!targets) {
        span.setOutcome(u"stale"_s);
        return false;
    }
    if (targets->entries.empty()) {
        return true;
    }
    bool allAccepted = true;
    bool anyCurrent = false;
    const auto install = [&](const Entries& entries) {
        for (const auto& entry : entries) {
            auto result = entry->kernel.installCheckpoint(checkpoint);
            const auto accepted = result.has_value();
            if (accepted) {
                entry->needsCheckpoint.store(false, std::memory_order_release);
            }
            if (entry->show(std::move(result))) {
                anyCurrent = true;
                allAccepted = allAccepted && accepted;
            }
        }
    };
    install(targets->entries);
    while (allAccepted && !targets->seedOnly) {
        const auto additional = m_impl->pendingCheckpointTargets(checkpoint.subscription);
        if (!additional) {
            allAccepted = false;
        } else if (additional->empty()) {
            break;
        } else {
            install(*additional);
        }
    }
    if (!allAccepted) {
        span.setOutcome(u"rejected"_s);
    } else if (!anyCurrent) {
        span.setOutcome(u"inactive"_s);
    }
    return allAccepted && anyCurrent;
}

}
