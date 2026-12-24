#include "canvas/KeptFeeds.hpp"
#include "presentation/canvas/CanvasModel.hpp"

namespace kodosi {
namespace {
constexpr qsizetype mostKeptBytes = 64 * 1024 * 1024;
}

KeptFeeds& KeptFeeds::of(CanvasModel& canvas)
{
    if (auto* kept = canvas.findChild<KeptFeeds*>(QString(), Qt::FindDirectChildrenOnly))
        return *kept;
    return *new KeptFeeds(canvas);
}

KeptFeeds::KeptFeeds(CanvasModel& canvas)
    : QObject(&canvas)
    , m_canvas(canvas)
{
    connect(&canvas, &CanvasModel::changed, this, &KeptFeeds::prune);
}

void KeptFeeds::keep(const QString& sessionId, const QString& key, Feed feed)
{
    if (!m_canvas.holds(sessionId, key))
        return;
    const auto id = feedId(sessionId, key);
    auto still = feed.still;
    m_order.removeOne(id);
    m_order.append(id);
    m_feeds.insert(id, std::move(feed));
    if (still && still->onGpu()) {
        copyIntoMemory(std::move(still), *this, [this, id](const auto& picture, const auto& copy) {
            const auto found = m_feeds.find(id);
            if (found != m_feeds.end() && found->still == picture)
                found->still = copy;
        });
    }
    fit();
}

std::optional<KeptFeeds::Feed> KeptFeeds::take(const QString& sessionId, const QString& key)
{
    const auto id = feedId(sessionId, key);
    m_order.removeOne(id);
    const auto found = m_feeds.find(id);
    if (found == m_feeds.end())
        return std::nullopt;
    auto feed = std::move(*found);
    m_feeds.erase(found);
    return feed;
}

void KeptFeeds::prune()
{
    for (const auto& id : QStringList(m_order)) {
        if (!m_canvas.holds(id.section(u'\n', 0, 0), id.section(u'\n', 1))) {
            m_feeds.remove(id);
            m_order.removeOne(id);
        }
    }
}

void KeptFeeds::fit()
{
    qsizetype bytes = 0;
    for (auto id = m_order.crbegin(); id != m_order.crend(); ++id) {
        const auto found = m_feeds.find(*id);
        if (found == m_feeds.end() || !found->still)
            continue;
        const auto size = found->still->size();
        bytes += found->still->image().isNull() ? qsizetype(size.width()) * size.height() * 3 / 2
                                               : found->still->image().sizeInBytes();
        if (bytes > mostKeptBytes)
            found->still.reset();
    }
}
}
