#pragma once

#include "presentation/chat/ChatProse.hpp"
#include "presentation/providers/ProviderQueries.hpp"

#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class ConversationHistoryModel final : public ProviderQueries {
    Q_OBJECT
    Q_PROPERTY(QString provider MEMBER m_provider NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QString directory MEMBER m_directory NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantList conversations MEMBER m_conversations NOTIFY conversationsChanged FINAL)
    Q_PROPERTY(QVariantList entries MEMBER m_entries NOTIFY entriesChanged FINAL)
    Q_PROPERTY(QVariantMap selectedConversation MEMBER m_selected NOTIFY entriesChanged FINAL)
    Q_PROPERTY(bool hasMore READ hasMore NOTIFY conversationsChanged FINAL)
    Q_PROPERTY(bool hasOlder READ hasOlder NOTIFY entriesChanged FINAL)
    Q_PROPERTY(bool hasNewer READ hasNewer NOTIFY entriesChanged FINAL)

public:
    using ProviderQueries::ProviderQueries;

    [[nodiscard]] bool hasMore() const { return !m_cursor.isEmpty(); }
    [[nodiscard]] bool hasOlder() const { return m_page < m_boundaries.size(); }
    [[nodiscard]] bool hasNewer() const { return m_page > 0; }

    Q_INVOKABLE void open(const QString& provider, const QString& directory);
    Q_INVOKABLE void loadMore();
    Q_INVOKABLE void preview(const QVariantMap& conversation);
    Q_INVOKABLE void loadOlder();
    Q_INVOKABLE void loadNewer();
    Q_INVOKABLE void loadLatest();
    Q_INVOKABLE void reset();
    /// The words of the agent in this entry, as its chat draws them.
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(int entry) const { return m_prose.prose(QString::number(entry)); }

signals:
    void selectionChanged();
    void conversationsChanged();
    void entriesChanged();

private:
    QString m_provider = QStringLiteral("claude");
    QString m_directory;
    QString m_cursor;
    QVariantList m_conversations;
    QVariantMap m_selected;
    QVariantList m_entries;
    ChatTranscript m_prose;
    /// Where each page after the newest one ends, in the words of the provider.
    QStringList m_boundaries;
    qsizetype m_page = 0;

    void discover();
    void append(const QJsonObject& page);
    void clearPreview();
    void readPage(qsizetype page);
};
}
