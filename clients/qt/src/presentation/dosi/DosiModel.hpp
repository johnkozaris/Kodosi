#pragma once

#include "presentation/chat/ChatProse.hpp"
#include "presentation/dosi/DosiFile.hpp"
#include "presentation/DraftAttachments.hpp"
#include "presentation/KeyedListModel.hpp"

#include <QByteArray>
#include <QDateTime>
#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <memory>
#include <optional>

namespace kodosi {
class SessionCatalogModel;
class Workspace;

class DosiModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString state READ state NOTIFY changed FINAL)
    Q_PROPERTY(bool busy READ busy NOTIFY changed FINAL)
    Q_PROPERTY(bool workingHere READ workingHere NOTIFY changed FINAL)
    Q_PROPERTY(QString mood READ mood NOTIFY changed FINAL)
    Q_PROPERTY(QString line READ line NOTIFY changed FINAL)
    Q_PROPERTY(bool unseen READ unseen NOTIFY changed FINAL)
    Q_PROPERTY(bool asking READ asking NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList touched READ touched NOTIFY changed FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY changed FINAL)
    Q_PROPERTY(QString liveTurn READ liveTurn NOTIFY changed FINAL)
    Q_PROPERTY(bool pending READ pending NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::ChatTranscript* thread READ thread CONSTANT FINAL)
    Q_PROPERTY(QVariantMap terminalQuestions READ terminalQuestions NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap touches READ touches NOTIFY touchesChanged FINAL)
    Q_PROPERTY(QVariantMap details READ details NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::DosiFile* instructions READ instructions CONSTANT FINAL)
    Q_PROPERTY(kodosi::DosiFile* memory READ memory CONSTANT FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(kodosi::DraftAttachments* attachments READ attachments CONSTANT FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY draftChanged FINAL)
    Q_PROPERTY(QVariantMap canvas READ canvas NOTIFY canvasChanged FINAL)

public:
    DosiModel(Workspace& workspace, SessionCatalogModel& sessions);

    QString state() const;
    bool busy() const;
    bool workingHere() const;
    QString mood() const;
    QString line() const;
    bool unseen() const;
    bool asking() const;
    QVariantList touched() const;
    bool empty() const { return m_items.isEmpty(); }
    QString liveTurn() const;
    bool pending() const;
    ChatTranscript* thread() { return &m_thread; }
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(const QString& id) const { return m_thread.prose(id); }
    QVariantMap terminalQuestions() const { return m_terminalQuestions; }
    QVariantMap touches() const { return m_touches; }
    QVariantMap details() const;
    DosiFile* instructions() { return &m_instructions; }
    DosiFile* memory() { return &m_memory; }
    QString draft() const { return m_draft; }
    void setDraft(const QString& draft);
    DraftAttachments* attachments() { return &m_attachments; }
    bool sending() const { return m_attachments.sending(); }
    void addPicked(const QList<QUrl>& files, quint64 version);
    QVariantMap canvas() const;

    Q_INVOKABLE void send(const QString& text = {});
    Q_INVOKABLE void stop();
    Q_INVOKABLE void unqueue(const QString& id);
    Q_INVOKABLE void use(bool on);
    Q_INVOKABLE void answer(const QString& itemId, const QStringList& choices);
    Q_INVOKABLE void renew();
    Q_INVOKABLE void choose(const QVariantMap& change);
    Q_INVOKABLE static QVariantMap memoryUsage(const QString& text);
    Q_INVOKABLE void loadEarlier();
    Q_INVOKABLE void open(const QString& place, const QString& value);
    Q_INVOKABLE void show(const QString& itemId, const QString& sessionId, const QString& key);
    Q_INVOKABLE void ask(const QString& words);
    Q_INVOKABLE static QString moodLabel(const QString& name);
    QVariantList buildRows(const QDateTime& now) const;

signals:
    void changed();
    void touchesChanged();
    void draftChanged();
    void canvasChanged();
    void asked();
    void saved();

private:
    friend class Workspace;
    friend class DosiFile;

    struct Pending {
        QString operation;
        QString value;
        DosiFile* file = nullptr;
    };

    Workspace& m_workspace;
    SessionCatalogModel& m_sessions;
    QJsonObject m_snapshot;
    QVariantList m_items;
    ChatTranscript m_thread;
    QVariantMap m_terminalQuestions;
    QVariantMap m_touches;
    QSet<QString> m_touched;
    DosiFile m_instructions;
    DosiFile m_memory;
    QHash<QString, Pending> m_pending;
    QString m_seenTurn;
    QString m_draft;
    /// The words that are underway. They stay in the box until the receipt.
    QString m_sentWords;
    DraftAttachments m_attachments;
    bool m_primed = false;
    bool m_earlier = false;
    bool m_loadingEarlier = false;

    QString terminalId(const QString& reference) const;
    QString projectId(const QString& reference) const;
    void apply(const QString& type, const QJsonObject& event);
    void applySnapshot(const QJsonObject& dosi);
    void upsert(const QVariantMap& item);
    [[nodiscard]] bool grow(const QVariantMap& item);
    void showRows(const QVariantList& rows);
    void touch(const QVariantMap& item);
    void receive(const QJsonObject& event, bool accepted);
    QString request(const QString& type, QJsonObject values = {},
        std::optional<QString> tracked = std::nullopt, DosiFile* file = nullptr);
    void rebuild(bool alwaysNotify = true);
    void refreshSeen();
    QJsonObject context() const;
    QVariantMap confirmedCanvas(const QVariantMap& item) const;
    QVariantMap present(const QVariantMap& item) const;
    QVariantMap workRow(const QJsonArray& indices, const QJsonObject& work, bool starts) const;
    QVariantMap row(const QVariantMap& item, bool starts, const QVariantMap& file) const;
    void reset();
    void finishSend(bool accepted);
};

}
