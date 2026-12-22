#pragma once

#include "presentation/KeyedListModel.hpp"

#include <QByteArray>
#include <QHash>
#include <QSet>
#include <QCache>
#include <QJsonArray>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {

class ProseReading final : public KeyedListModel {
public:
    explicit ProseReading(QObject* parent = nullptr);
    void read(const QString& text, const QString& folder = {}, const QStringList& shown = {});

private:
    QString m_text;
    QString m_folder;
    QStringList m_shown;
    QByteArray m_unread;
    qsizetype m_settled = 0;
    qsizetype m_drawn = 0;
};

/// A message keeps the same model while its text grows. A removed row releases its text.
class ChatTranscript final : public KeyedListModel {
public:
    KeyedListModel* show(const QString& id, const QString& text, const QString& folder = {}, const QStringList& files = {});
    [[nodiscard]] KeyedListModel* prose(const QString& id) const { return m_prose.value(id); }
    void retain(const QSet<QString>& ids);

private:
    QHash<QString, ProseReading*> m_prose;
};

class ChatProse final : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    struct Lines {
        QString rich;
        QString plain;
    };
    [[nodiscard]] static Lines lines(const QString& text, const QString& folder = {}, const QStringList& shown = {});
    Q_INVOKABLE [[nodiscard]] QVariantList said(const QString& text, const QJsonArray& names);
    Q_INVOKABLE [[nodiscard]] static QVariantMap follow(const QString& link, const QString& otherComputer);

private:
    QCache<QByteArray, QVariantList> m_said { 1 << 21 };
    static constexpr qsizetype runCost = 64;
};

}
