#include "presentation/providers/ConversationHistoryModel.hpp"

#include <QJsonArray>
#include <QSet>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qsizetype mostConversations = 1000;

QString idOf(const QVariant& conversation)
{
    return conversation.toMap().value(u"nativeConversationId"_s).toString();
}
}

void ConversationHistoryModel::open(const QString& provider, const QString& directory)
{
    m_provider = provider;
    m_directory = directory;
    emit selectionChanged();
    reset();
    discover();
}

void ConversationHistoryModel::reset()
{
    clearQueries();
    m_conversations.clear();
    m_cursor.clear();
    m_selected.clear();
    clearPreview();
    emit conversationsChanged();
    emit entriesChanged();
    emit statusChanged();
}

void ConversationHistoryModel::discover()
{
    QJsonObject fields;
    if (!m_cursor.isEmpty())
        fields.insert("cursor"_L1, m_cursor);
    request("provider.discoverConversations"_L1, m_provider, m_directory, fields,
        [this](const QJsonObject& result) { append(result); });
}

void ConversationHistoryModel::loadMore()
{
    if (!busy() && hasMore())
        discover();
}

void ConversationHistoryModel::append(const QJsonObject& page)
{
    QSet<QString> seen;
    for (const auto& conversation : std::as_const(m_conversations))
        seen.insert(idOf(conversation));
    for (const auto& conversation : page["items"_L1].toArray().toVariantList()) {
        if (const auto id = idOf(conversation); !seen.contains(id)) {
            seen.insert(id);
            m_conversations.append(conversation);
        }
    }
    m_cursor = page["nextCursor"_L1].toString();
    if (m_conversations.size() > mostConversations || (m_conversations.size() == mostConversations && hasMore())) {
        m_conversations.resize(mostConversations);
        m_cursor.clear();
        m_error = tr("The list shows the first 1,000 conversations. Choose a folder to narrow it.");
    }
    emit conversationsChanged();
}

void ConversationHistoryModel::clearPreview()
{
    m_entries.clear();
    m_page = 0;
    m_boundaries.clear();
}

void ConversationHistoryModel::preview(const QVariantMap& conversation)
{
    m_selected = conversation;
    clearPreview();
    readPage(0);
    emit entriesChanged();
}

void ConversationHistoryModel::readPage(qsizetype page)
{
    QJsonObject fields { { u"nativeConversationId"_s, idOf(m_selected) } };
    if (page > 0)
        fields.insert("beforeByte"_L1, m_boundaries.at(page - 1));
    request("provider.readConversation"_L1, m_provider, m_selected.value(u"workingDirectory"_s).toString(), fields,
        [this, page](const QJsonObject& result) {
            m_page = page;
            m_boundaries.resize(page);
            if (const auto next = result["nextBeforeByte"_L1].toInteger(); next > 0)
                m_boundaries.append(next);
            m_entries = result["entries"_L1].toArray().toVariantList();
            m_prose.retain({});
            for (qsizetype entry = 0; entry < m_entries.size(); ++entry) {
                const auto said = m_entries.at(entry).toMap();
                if (said.value(u"role"_s) == u"assistant"_s)
                    m_prose.show(QString::number(entry), said.value(u"content"_s).toString());
            }
            m_error = result["degradedReason"_L1].toString();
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
