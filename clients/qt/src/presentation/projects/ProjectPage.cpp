#include "presentation/projects/ProjectPage.hpp"

#include <utility>

namespace kodosi {

ProjectPage::ProjectPage(CommandSink& commands, QObject* parent)
    : QObject(parent)
    , m_message(commands)
{
    connect(&m_message, &UnsentWords::changed, this, &ProjectPage::returnedChanged);
    connect(this, &ProjectPage::postingChanged, this, &ProjectPage::returnedChanged);
}

void ProjectPage::showSession(const QString& id)
{
    if (std::exchange(m_session, id) != id)
        emit sessionChanged();
    if (std::exchange(m_section, Sessions) != Sessions)
        emit sectionChanged();
}

void ProjectPage::followSession(const QString& replaced, const QString& id)
{
    if (m_session != replaced)
        return;
    m_session = id;
    emit sessionChanged();
}

void ProjectPage::showCanvas(bool shown)
{
    if (m_showsCanvas == shown)
        return;
    m_showsCanvas = shown;
    if (!shown)
        m_canvasWide = false;
    emit sessionChanged();
}

void ProjectPage::setFailure(const QString& failure)
{
    if (std::exchange(m_failure, failure) != failure)
        emit failureChanged();
}

void ProjectPage::beginPost(const QVariantMap& message)
{
    m_post = message;
    m_refusal.clear();
    m_reading.clear();
    emit postingChanged();
    emit readingChanged();
}

void ProjectPage::endPost()
{
    if (!std::exchange(m_post, {}).isEmpty())
        emit postingChanged();
}

void ProjectPage::returnPost(const MessageWords& message, const QString& reason)
{
    m_refusal = reason;
    m_message.returned(message);
    endPost();
}

void ProjectPage::added(const Task& sent)
{
    if (task() != sent)
        return;
    m_taskTitle.clear();
    m_taskDescription.clear();
    m_taskRepositories.clear();
    m_taskIssueRepository.clear();
    emit taskChanged();
}

void ProjectPage::setNote(const QString& task, const QString& words)
{
    m_notes.insert(task, words);
    emit notesChanged();
}

void ProjectPage::savedNote(const QString& task, const QString& words)
{
    if (m_notes.value(task) != words)
        return;
    m_notes.remove(task);
    emit notesChanged();
}
}
