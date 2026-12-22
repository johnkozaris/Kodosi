#pragma once

#include "presentation/ProviderQueries.hpp"

#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class ConversationHistoryModel final : public ProviderQueries {
    Q_OBJECT
    Q_PROPERTY(QString provider READ provider NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QString directory READ directory NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantList conversations READ conversations NOTIFY conversationsChanged FINAL)
    Q_PROPERTY(QVariantList entries READ entries NOTIFY entriesChanged FINAL)
    Q_PROPERTY(QVariantMap selectedConversation READ selectedConversation NOTIFY entriesChanged FINAL)
    Q_PROPERTY(bool hasMore READ hasMore NOTIFY conversationsChanged FINAL)
    Q_PROPERTY(bool hasOlder READ hasOlder NOTIFY entriesChanged FINAL)
    Q_PROPERTY(bool hasNewer READ hasNewer NOTIFY entriesChanged FINAL)

public:
    using ProviderQueries::ProviderQueries;

    QString provider() const { return m_provider; }
    QString directory() const { return m_directory; }
    QVariantList conversations() const { return m_conversations; }
    QVariantList entries() const { return m_entries; }
    QVariantMap selectedConversation() const { return m_selected; }
    bool hasMore() const { return !m_cursor.isEmpty(); }
    bool hasOlder() const { return m_page < m_boundaries.size(); }
    bool hasNewer() const { return m_page > 0; }

    Q_INVOKABLE void open(const QString& provider, const QString& directory);
    Q_INVOKABLE void loadMore();
    Q_INVOKABLE void preview(const QString& nativeId);
    Q_INVOKABLE void loadOlder();
    Q_INVOKABLE void loadNewer();
    Q_INVOKABLE void loadLatest();
    Q_INVOKABLE void reset();

signals:
    void selectionChanged();
    void conversationsChanged();
    void entriesChanged();

private:
    QString m_provider = QStringLiteral("claude");
    QString m_directory;
    QString m_cursor;
    QVariantList m_conversations;
    QVariantList m_entries;
    QVariantMap m_selected;
    QList<qint64> m_boundaries;
    qsizetype m_page = 0;

    void clear();
    void discover();
    void appendConversations(const QJsonObject& result);
    void clearPreview();
    void readPage(qsizetype page);
};
}
