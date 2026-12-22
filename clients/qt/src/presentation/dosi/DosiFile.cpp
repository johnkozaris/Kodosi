#include "presentation/dosi/DosiFile.hpp"
#include "presentation/dosi/DosiModel.hpp"

#include <utility>

namespace kodosi {
DosiFile::DosiFile(DosiModel& owner, QString name)
    : m_owner(owner)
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

void DosiFile::load(bool discardEdits)
{
    if (m_request.isEmpty() && (discardEdits || !m_stored || m_text == m_stored->text))
        submit(QJsonValue::Undefined);
}

void DosiFile::save()
{
    if (dirty())
        submit(m_text);
}

void DosiFile::restore()
{
    if (edited())
        submit(QJsonValue::Null);
}

void DosiFile::submit(QJsonValue text)
{
    if (m_saving)
        return;
    const bool writing = !text.isUndefined();
    const auto type = writing ? QStringLiteral("dosi.file.write") : QStringLiteral("dosi.file.read");
    QJsonObject values { { QStringLiteral("file"), m_name } };
    if (writing) {
        values.insert(QStringLiteral("text"), text);
        values.insert(QStringLiteral("expectedRevision"), m_stored->revision);
    }
    const auto id = m_owner.request(type, std::move(values), m_text, this);
    if (id.isEmpty())
        return;
    m_request = id;
    m_saving = writing;
    m_message.clear();
    emit changed();
}

void DosiFile::finish(const QJsonObject& event, const QString& submitted)
{
    if (m_request != event.value(QStringLiteral("requestId")).toString())
        return;
    m_request.clear();
    const bool wrote = std::exchange(m_saving, false);
    m_message = event.value(QStringLiteral("message")).toString();
    // A background read must not silently rebase a draft typed while it was loading.
    if (event.value(QStringLiteral("type")) == QStringLiteral("dosi.result") && (wrote || m_text == submitted)) {
        const auto file = event.value(QStringLiteral("file")).toObject();
        const auto text = file.value(QStringLiteral("text"));
        const auto revision = file.value(QStringLiteral("revision")).toString();
        const auto edited = file.value(QStringLiteral("edited"));
        if (revision.isEmpty() || !text.isString() || !edited.isBool()) {
            m_message = tr("Dosi returned an incomplete file. Try again.");
        } else {
            m_stored = Stored { text.toString(), revision, edited.toBool() };
            if (m_text == submitted)
                m_text = m_stored->text;
        }
    }
    emit changed();
}

void DosiFile::clear()
{
    m_stored.reset();
    m_problem.clear();
    m_text.clear();
    m_request.clear();
    m_message.clear();
    m_saving = false;
    emit changed();
}
}
