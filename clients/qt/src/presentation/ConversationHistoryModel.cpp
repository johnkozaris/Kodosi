#include "presentation/ConversationHistoryModel.hpp"

#include <QDir>
#include <QJsonArray>
#include <QSet>
#include <QUuid>

#include <algorithm>
#include <utility>

namespace kodosi {
namespace {
QString normalizeDirectory(const QString& path)
{
    auto clean = QDir::cleanPath(QDir::fromNativeSeparators(path));
#ifdef Q_OS_WIN
    clean = clean.toLower();
#endif
    return clean;
}
}

void ConversationHistoryModel::open(const QString& provider, const QString& directory)
{
    m_provider = provider;
    m_directory = directory;
    clear();
    discover();
    emit selectionChanged();
    emit conversationsChanged();
    emit entriesChanged();
}

void ConversationHistoryModel::clear()
{
    clearQueries();
    m_conversations.clear();
    m_cursor.clear();
    m_selected.clear();
    clearPreview();
}

void ConversationHistoryModel::reset()
{
    clear();
    emit conversationsChanged();
    emit entriesChanged();
    emit statusChanged();
}

void ConversationHistoryModel::discover()
{
    QJsonObject fields { { QStringLiteral("limit"), 50 }, { QStringLiteral("maxBytes"), 262144 } };
    if (!m_cursor.isEmpty())
        fields.insert(QStringLiteral("cursor"), m_cursor);
    request(QStringLiteral("provider.discoverConversations"), m_provider, m_directory, fields,
        [this](const QJsonObject& result) { appendConversations(result); });
}

void ConversationHistoryModel::loadMore()
{
    if (!busy() && hasMore())
        discover();
}

void ConversationHistoryModel::appendConversations(const QJsonObject& result)
{
    const auto items = result.value(QStringLiteral("items"));
    if (!items.isArray()) {
        m_error = tr("The provider returned an unexpected response.");
        return;
    }
    const auto page = items.toArray();
    if (page.size() > 100) {
        m_error = tr("The conversation list reached its display limit.");
        return;
    }
    const auto expectedDirectory = m_directory.isEmpty() ? QString {} : normalizeDirectory(m_directory);
    QSet<QString> seen;
    for (const auto& item : std::as_const(m_conversations))
        seen.insert(item.toMap().value(QStringLiteral("nativeConversationId")).toString());
    QVariantList accepted;
    for (const auto& value : page) {
        const auto item = value.toObject();
        const auto id = item.value(QStringLiteral("nativeConversationId")).toString();
        const auto directory = item.value(QStringLiteral("workingDirectory")).toString();
        if (item.value(QStringLiteral("provider")).toString() != m_provider || directory.isEmpty()
            || (!expectedDirectory.isEmpty() && normalizeDirectory(directory) != expectedDirectory)
            || QUuid(id).isNull()) {
            m_error = tr("A conversation did not match this folder.");
            return;
        }
        if (!seen.contains(id)) {
            seen.insert(id);
            accepted.append(item.toVariantMap());
        }
    }
    m_cursor = result.value(QStringLiteral("nextCursor")).toString();
    const auto room = 1000 - m_conversations.size();
    if (accepted.size() > room || (accepted.size() == room && hasMore())) {
        accepted.resize(room);
        m_cursor.clear();
        m_error = tr("The conversation list reached its display limit.");
    }
    m_conversations.append(accepted);
    emit conversationsChanged();
}

void ConversationHistoryModel::clearPreview()
{
    m_entries.clear();
    m_page = 0;
    m_boundaries.clear();
}

void ConversationHistoryModel::preview(const QString& nativeId)
{
    const auto selected = std::ranges::find(m_conversations, nativeId, [](const QVariant& item) {
        return item.toMap().value(QStringLiteral("nativeConversationId")).toString();
    });
    if (selected == m_conversations.end()) {
        m_error = tr("Choose a conversation from this folder.");
        emit statusChanged();
        return;
    }
    m_selected = selected->toMap();
    clearPreview();
    readPage(0);
    emit entriesChanged();
}

void ConversationHistoryModel::readPage(qsizetype page)
{
    QJsonObject fields {
        { QStringLiteral("nativeConversationId"), m_selected.value(QStringLiteral("nativeConversationId")).toString() },
        { QStringLiteral("limit"), 50 }, { QStringLiteral("maxBytes"), 131072 }
    };
    if (page > 0)
        fields.insert(QStringLiteral("beforeByte"), m_boundaries.at(page - 1));
    request(QStringLiteral("provider.readConversation"), m_provider,
        m_selected.value(QStringLiteral("workingDirectory")).toString(), fields, [this, page](const QJsonObject& result) {
            const auto entries = result.value(QStringLiteral("entries"));
            const auto next = result.value(QStringLiteral("nextBeforeByte")).toInteger();
            if (!entries.isArray() || (page > 0 && next >= m_boundaries.at(page - 1))) {
                m_error = tr("The provider returned an unexpected response.");
                return;
            }
            m_page = page;
            m_boundaries.resize(page);
            if (next > 0)
                m_boundaries.append(next);
            m_entries = entries.toArray().toVariantList();
            const auto degraded = result.value(QStringLiteral("degradedReason")).toString();
            if (!degraded.isEmpty())
                m_error = degraded;
            emit entriesChanged();
        });
}

void ConversationHistoryModel::loadOlder()
{
    if (!busy() && hasOlder())
        readPage(m_page + 1);
}

void ConversationHistoryModel::loadNewer()
{
    if (!busy() && hasNewer())
        readPage(m_page - 1);
}

void ConversationHistoryModel::loadLatest()
{
    if (!busy() && !m_selected.isEmpty())
        readPage(0);
}
}
