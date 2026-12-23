#include "presentation/LaunchDraft.hpp"

namespace kodosi {

void LaunchDraft::selectComputer(const QString& computer)
{
    if (m_words.computer.isValid() && m_words.computer.toString() == computer)
        return;
    m_words.computer = computer;
    emit changed();
}

void LaunchDraft::setFolder(const QString& computer, const QString& path)
{
    m_words.folders.insert(computer, path);
    m_words.computer = computer;
    emit changed();
}

void LaunchDraft::edit(bool command, const QString& text, const QString& computer, const QString& directory)
{
    auto& words = command ? m_words.command : m_words.prompt;
    if (words == text)
        return;
    words = text;
    // The default folder and the preferred computer can both change while the person is typing.
    setFolder(computer, directory);
}

bool LaunchDraft::finish(const Words& sent, Input input)
{
    if (m_words != sent)
        return false;
    if (input == Input::Command)
        m_words.command.clear();
    if (input == Input::Prompt)
        m_words.prompt.clear();
    if (m_words.command.isEmpty() && m_words.prompt.isEmpty())
        m_words = {};
    emit changed();
    return true;
}

void LaunchDraft::clear()
{
    m_words = {};
    emit changed();
}

}
