#pragma once

#include "presentation/chat/ChatProse.hpp"
#include "presentation/dosi/DosiFile.hpp"
#include "presentation/chat/DraftAttachments.hpp"
#include "presentation/chat/UnsentWords.hpp"

#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class CanvasModel;
class CommandSink;
class ProjectsModel;
class SessionOpener;
class StageModel;
class WorkbenchModel;
class SessionCatalogModel;

/// The conversation with Dosi, and what Dosi does with the sessions and the projects of the person.
class DosiModel final : public QObject {
    Q_OBJECT
    /// How Dosi is, as the runtime tells it: `state`, `turn`, `workingOn`, `mood`, `line`, `pending`,
    /// `questions`, `news` and `takesMessages`.
    Q_PROPERTY(QVariantMap status MEMBER m_status NOTIFY statusChanged FINAL)
    Q_PROPERTY(bool on READ on NOTIFY statusChanged FINAL)
    Q_PROPERTY(bool busy READ busy NOTIFY statusChanged FINAL)
    Q_PROPERTY(bool worksHere READ worksHere NOTIFY statusChanged FINAL)
    Q_PROPERTY(QVariantList touched READ touched NOTIFY changed FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::ChatTranscript* thread READ thread CONSTANT FINAL)
    Q_PROPERTY(QVariantMap terminalQuestions MEMBER m_terminalQuestions NOTIFY changed FINAL)
    /// What Dosi last did in each session.
    Q_PROPERTY(QVariantMap touches MEMBER m_touches NOTIFY touchesChanged FINAL)
    Q_PROPERTY(QVariantMap details READ details NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::DosiFile* instructions READ instructions CONSTANT FINAL)
    Q_PROPERTY(kodosi::DosiFile* memory READ memory CONSTANT FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(kodosi::DraftAttachments* attachments READ attachments CONSTANT FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY draftChanged FINAL)
    Q_PROPERTY(QVariantMap canvas READ canvas NOTIFY canvasChanged FINAL)

public:
    DosiModel(CommandSink& commands, SessionCatalogModel& sessions, CanvasModel& canvas, const StageModel& stage,
        WorkbenchModel& workbench, ProjectsModel& projects, SessionOpener& opener);

    [[nodiscard]] bool on() const;
    [[nodiscard]] bool busy() const;
    [[nodiscard]] bool worksHere() const;
    [[nodiscard]] QVariantList touched() const;
    [[nodiscard]] bool empty() const { return m_items.isEmpty(); }
    [[nodiscard]] ChatTranscript* thread() { return &m_thread; }
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(const QString& id) const { return m_thread.prose(id); }
    [[nodiscard]] QVariantMap details() const;
    [[nodiscard]] DosiFile* instructions() { return &m_instructions; }
    [[nodiscard]] DosiFile* memory() { return &m_memory; }
    [[nodiscard]] QString draft() const { return m_unsent.text(); }
    void setDraft(const QString& draft) { m_unsent.setText(draft); }
    [[nodiscard]] DraftAttachments* attachments() { return &m_attachments; }
    [[nodiscard]] bool sending() const { return m_attachments.sending(); }
    void addPicked(const QList<QUrl>& files, quint64 version);
    [[nodiscard]] QVariantMap canvas() const;

    /// Sends the draft, or these words and nothing of the draft.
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
    /// Opens the conversation, or the settings when nobody here can be Dosi.
    Q_INVOKABLE void openConversation();
    Q_INVOKABLE void toggleConversation();
    Q_INVOKABLE static QString moodLabel(const QString& name);
    void reset();

signals:
    void changed();
    void statusChanged();
    void touchesChanged();
    void draftChanged();
    void canvasChanged();
    void asked();
    void saved();

private:
    struct Named {
        QString id;
        QString name;
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    CanvasModel& m_canvas;
    const StageModel& m_stage;
    WorkbenchModel& m_workbench;
    ProjectsModel& m_projects;
    SessionOpener& m_opener;
    QVariantMap m_status;
    QJsonObject m_snapshot;
    QList<QJsonObject> m_items;
    /// How the conversation lies in lines, as the runtime said, and what of it is on Dosi's canvas now.
    QList<QJsonObject> m_lines;
    QHash<QString, QJsonObject> m_places;
    ChatTranscript m_thread;
    QVariantMap m_terminalQuestions;
    QVariantMap m_touches;
    QSet<QString> m_touched;
    DosiFile m_instructions;
    DosiFile m_memory;
    UnsentWords m_unsent;
    DraftAttachments m_attachments;
    bool m_earlier = false;

    /// The one session or project that a step names by its ID, the end of its ID, or its name.
    [[nodiscard]] Named named(const QString& kind, const QString& reference) const;
    /// Whether the settings opened, because nobody here can be Dosi.
    bool asksForSettings();
    void setStatus(const QVariantMap& status);
    void receive(const QJsonObject& snapshot);
    void upsert(const QJsonObject& item);
    void touch(const QJsonObject& item);
    void prepend(const QJsonObject& page);
    [[nodiscard]] QJsonObject context() const;

    void rebuild(bool alwaysNotify = true);
    [[nodiscard]] bool grow(const QJsonObject& item);
    void showRows(const QVariantList& rows);
    [[nodiscard]] QVariantList rows() const;
    [[nodiscard]] QVariantMap row(const QJsonObject& item, bool starts, const QVariantMap& file) const;
    [[nodiscard]] QVariantMap workRow(const QList<QJsonObject>& items, const QJsonObject& work, bool starts) const;
    [[nodiscard]] QVariantMap step(const QJsonObject& item) const;
    void arrange(const QJsonObject& event);
    /// Where a thing that a step showed is on a canvas now.
    [[nodiscard]] QVariantMap place(const QString& itemId) const;
};

}
