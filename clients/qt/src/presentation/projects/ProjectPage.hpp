#pragma once

#include "presentation/chat/UnsentWords.hpp"

#include <QList>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

#include <tuple>

namespace kodosi {

/// The page of one project as the person left it: where they are in it, and what they wrote there.
class ProjectPage final : public QObject {
    Q_OBJECT
    Q_PROPERTY(Section section MEMBER m_section NOTIFY sectionChanged FINAL)
    /// Why there is nothing to see of the project yet.
    Q_PROPERTY(QString failure MEMBER m_failure NOTIFY failureChanged FINAL)

    /// The session that is open on the page, and the canvas beside it.
    Q_PROPERTY(QString session MEMBER m_session NOTIFY sessionChanged FINAL)
    Q_PROPERTY(bool showsCanvas MEMBER m_showsCanvas NOTIFY sessionChanged FINAL)
    Q_PROPERTY(bool canvasWide MEMBER m_canvasWide NOTIFY sessionChanged FINAL)
    Q_PROPERTY(qreal canvasWidth MEMBER m_canvasWidth NOTIFY sessionChanged FINAL)

    Q_PROPERTY(bool showsChat MEMBER m_showsChat NOTIFY readingChanged FINAL)
    /// Where the person reads in the chat. Without it the chat shows its end.
    Q_PROPERTY(QVariantMap reading MEMBER m_reading NOTIFY readingChanged FINAL)
    Q_PROPERTY(qreal chatWidth MEMBER m_chatWidth NOTIFY chatWidthChanged FINAL)
    /// The message that the person writes.
    Q_PROPERTY(kodosi::UnsentWords* message READ message CONSTANT FINAL)
    Q_PROPERTY(bool posting READ posting NOTIFY postingChanged FINAL)
    /// Why the last message came back, for as long as the person has it in the box.
    Q_PROPERTY(QString returned READ returned NOTIFY returnedChanged FINAL)

    /// The task that the person writes.
    Q_PROPERTY(QString taskTitle MEMBER m_taskTitle NOTIFY taskChanged FINAL)
    Q_PROPERTY(QString taskDescription MEMBER m_taskDescription NOTIFY taskChanged FINAL)
    Q_PROPERTY(QStringList taskRepositories MEMBER m_taskRepositories NOTIFY taskChanged FINAL)
    Q_PROPERTY(QString taskIssueRepository MEMBER m_taskIssueRepository NOTIFY taskChanged FINAL)
    /// What the list of tasks shows: those of one repository, one of them whole, and the ones that are done.
    Q_PROPERTY(QString taskFilter MEMBER m_taskFilter NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QString openTask MEMBER m_openTask NOTIFY tasksChanged FINAL)
    Q_PROPERTY(bool showsDone MEMBER m_showsDone NOTIFY tasksChanged FINAL)
    /// What the person wrote about a task and did not save.
    Q_PROPERTY(QVariantMap notes MEMBER m_notes NOTIFY notesChanged FINAL)

    /// The repository whose issues show.
    Q_PROPERTY(QString repository MEMBER m_repository NOTIFY repositoryChanged FINAL)

public:
    /// In the order of the page.
    enum Section { Sessions, Tasks, Repositories };
    Q_ENUM(Section)
    using Task = std::tuple<QString, QString, QStringList, QString>;

    ProjectPage(CommandSink& commands, QObject* parent);

    [[nodiscard]] Section section() const { return m_section; }
    [[nodiscard]] QString session() const { return m_session; }
    [[nodiscard]] bool showsCanvas() const { return m_showsCanvas; }
    /// The chat shows, down to its end.
    [[nodiscard]] bool showsLatest() const { return m_showsChat && m_reading.isEmpty(); }
    [[nodiscard]] UnsentWords* message() { return &m_message; }
    [[nodiscard]] Task task() const { return { m_taskTitle, m_taskDescription, m_taskRepositories, m_taskIssueRepository }; }

    void showSession(const QString& id);
    /// A session started again under another id.
    void followSession(const QString& replaced, const QString& id);
    void showCanvas(bool shown);
    void setFailure(const QString& failure);

    /// The message on its way to the project. It stands in the chat until the runtime says that it is there.
    [[nodiscard]] QVariantMap post() const { return m_post; }
    [[nodiscard]] bool posting() const { return !m_post.isEmpty(); }
    void beginPost(const QVariantMap& message);
    void endPost();
    void returnPost(const MessageWords& message, const QString& reason);
    [[nodiscard]] QString returned() const { return posting() || m_message.blank() ? QString {} : m_refusal; }

    /// The task is in the project. What the person changed since then stays.
    void added(const Task& task);
    Q_INVOKABLE void setNote(const QString& task, const QString& words);
    void savedNote(const QString& task, const QString& words);

signals:
    void sectionChanged();
    void failureChanged();
    void sessionChanged();
    void readingChanged();
    void chatWidthChanged();
    void postingChanged();
    void returnedChanged();
    void taskChanged();
    void tasksChanged();
    void notesChanged();
    void repositoryChanged();

private:
    Section m_section = Sessions;
    QString m_failure;
    QString m_session;
    bool m_showsCanvas = false;
    bool m_canvasWide = false;
    qreal m_canvasWidth = 0;
    bool m_showsChat = true;
    QVariantMap m_reading;
    qreal m_chatWidth = 372;
    UnsentWords m_message;
    QVariantMap m_post;
    QString m_refusal;
    QString m_taskTitle;
    QString m_taskDescription;
    QStringList m_taskRepositories;
    QString m_taskIssueRepository;
    QString m_taskFilter;
    QString m_openTask;
    bool m_showsDone = false;
    QVariantMap m_notes;
    QString m_repository;
};
}
