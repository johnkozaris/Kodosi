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

/// Written words as a view shows them and as a person hears them.
struct ProseLines {
    QString rich;
    QString plain;
};

/// The blocks of one text. While the text grows, only its end is read again.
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

/// The rows of a conversation. A message keeps the same model while its text grows. A removed row releases its text.
/// The rows and parts that a person opened stay open while the view draws anew.
class ChatTranscript : public KeyedListModel {
    Q_OBJECT
    Q_PROPERTY(QStringList opened READ opened NOTIFY openedChanged FINAL)
public:
    /// Where a path in the words starts, and the files that the words can name without one.
    void setPlace(const QString& folder, const QStringList& files);
    KeyedListModel* show(const QString& id, const QString& text);
    /// A short text in one go. It is read again only when it changed.
    [[nodiscard]] ProseLines said(const QString& id, const QString& text);
    [[nodiscard]] KeyedListModel* prose(const QString& id) const { return m_prose.value(id); }
    void retain(const QSet<QString>& ids);
    [[nodiscard]] QStringList opened() const { return m_opened; }
    Q_INVOKABLE void toggle(const QString& id);
    Q_INVOKABLE void open(const QString& id);
    void closeAllBut(const QSet<QString>& ids);

signals:
    void openedChanged();

private:
    struct Said {
        QString text;
        ProseLines lines;
    };

    QString m_folder;
    QStringList m_files;
    QHash<QString, ProseReading*> m_prose;
    QHash<QString, Said> m_said;
    QStringList m_opened;
};

/// The words of people, and where their links lead.
class ChatProse final : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    Q_INVOKABLE [[nodiscard]] QVariantList said(const QString& text, const QJsonArray& names);
    Q_INVOKABLE [[nodiscard]] static QVariantMap follow(const QString& link, const QString& otherComputer);

private:
    QCache<QByteArray, QVariantList> m_said { 1 << 21 };
    static constexpr qsizetype runCost = 64;
};

}
