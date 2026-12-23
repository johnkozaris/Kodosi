#include "presentation/dosi/DosiFile.hpp"
#include "runtime/CommandSink.hpp"

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
DosiFile::DosiFile(CommandSink& commands, QString name)
    : m_commands(commands)
    , m_name(std::move(name))
{
}

void DosiFile::setText(const QString& text)
{
    if (!loaded() || m_text == text)
        return;
    m_text = text;
    emit changed();
}

void DosiFile::setProblem(const QString& problem)
{
    if (std::exchange(m_problem, problem) != problem)
        emit changed();
}

bool DosiFile::saving() const
{
    return m_commands.asks(this, "dosi.file.write"_L1);
}

void DosiFile::load(bool discardEdits)
{
    if (saving() || m_commands.asks(this, "dosi.file.read"_L1) || (!discardEdits && m_stored && m_text != m_stored->text))
        return;
    m_message.clear();
    m_commands.ask("dosi.file.read"_L1, { { u"file"_s, m_name } }, this, [this, asked = m_text](const CommandSink::Answer& answer) {
        // What the person typed while it loaded stays, and so does the text that it was typed into.
        if (!answer)
            m_message = answer.error().message;
        else if (m_text == asked)
            receive(answer->value("file"_L1).toObject(), asked);
        emit changed();
    });
    emit changed();
}

void DosiFile::save()
{
    if (dirty())
        write(m_text);
}

void DosiFile::restore()
{
    if (edited())
        write(QJsonValue::Null);
}

void DosiFile::write(const QJsonValue& text)
{
    if (saving())
        return;
    m_commands.forget(this, "dosi.file.read"_L1);
    m_message.clear();
    m_commands.ask("dosi.file.write"_L1, { { u"file"_s, m_name }, { u"text"_s, text }, { u"expectedRevision"_s, m_stored->revision } }, this,
        [this, asked = m_text](const CommandSink::Answer& answer) {
            if (answer)
                receive(answer->value("file"_L1).toObject(), asked);
            else
                m_message = answer.error().message;
            emit changed();
        });
    emit changed();
}

void DosiFile::receive(const QJsonObject& file, const QString& asked)
{
    const auto text = file["text"_L1];
    const auto revision = file["revision"_L1].toString();
    const auto edited = file["edited"_L1];
    if (revision.isEmpty() || !text.isString() || !edited.isBool()) {
        m_message = tr("Dosi returned an incomplete file. Try again.");
        return;
    }
    m_stored = Stored { .text = text.toString(), .revision = revision, .edited = edited.toBool() };
    if (m_text == asked)
        m_text = m_stored->text;
}

void DosiFile::reset()
{
    m_stored.reset();
    m_problem.clear();
    m_text.clear();
    m_message.clear();
    emit changed();
}
}
