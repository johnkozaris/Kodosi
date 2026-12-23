#include "runtime/CommandSink.hpp"

#include <kodosi_runtime.h>

#include <QDebug>
#include <QJsonDocument>
#include <QMetaObject>
#include <QUuid>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

bool Refusal::quiet() const
{
    return cause == "declined"_L1 || cause == "refresh"_L1 || cause == "ended"_L1;
}

bool Refusal::unknown() const
{
    return cause == "timedOut"_L1 || renewed();
}

bool Refusal::renewed() const
{
    return cause == "lost"_L1 || cause == "ended"_L1;
}

QString CommandSink::newId()
{
    return QUuid::createUuidV7().toString(QUuid::WithoutBraces);
}

CommandSink::Sent CommandSink::send(QLatin1StringView type, QJsonObject fields)
{
    fields.insert("type"_L1, type);
    if (!fields.contains("requestId"_L1))
        fields.insert("requestId"_L1, newId());
    fields.insert("accountUserId"_L1, m_account.userId.isEmpty() ? QJsonValue() : QJsonValue(m_account.userId));
    fields.insert("accountEpoch"_L1, static_cast<qint64>(m_account.epoch));
    return taken(post(QJsonDocument(fields).toJson(QJsonDocument::Compact)), tr("Command"));
}

CommandSink::Sent CommandSink::taken(std::int32_t code, const QString& operation)
{
    Refusal why { .message = {}, .cause = {}, .code = code };
    switch (code) {
    case KODOSI_FFI_OK:
        return {};
    case KODOSI_FFI_RUNTIME_STOPPED:
        // The window says so itself.
        why.message = tr("Kodosi is not ready.");
        why.cause = u"ended"_s;
        break;
    case KODOSI_FFI_PAYLOAD_TOO_LARGE:
        why.message = tr("The command is too large.");
        break;
    case KODOSI_FFI_BUSY:
        why.message = tr("Wait for the current operations to finish.");
        break;
    default:
        why.message = tr("%1 failed (%2).").arg(operation, QString::number(code));
    }
    return std::unexpected(why);
}

bool CommandSink::perform(QLatin1StringView type, QJsonObject fields)
{
    const auto id = ask(type, std::move(fields), this, [this](const Answer& answer) {
        if (!answer)
            report(answer.error());
    });
    return !id.isEmpty();
}

QString CommandSink::ask(QLatin1StringView type, QJsonObject fields, QObject* owner, Answered answered)
{
    const auto id = newId();
    fields.insert("requestId"_L1, id);
    m_questions.insert(id, { .type = type, .fields = fields, .owner = owner, .answered = std::move(answered) });
    const auto sent = send(type, std::move(fields));
    if (sent)
        return id;
    QMetaObject::invokeMethod(
        this, [this, id, refusal = sent.error()] { answer(id, std::unexpected(refusal)); }, Qt::QueuedConnection);
    return {};
}

bool CommandSink::asks(const QObject* owner, QLatin1StringView type) const
{
    return asks(owner, [type](const QString& asked, const QJsonObject&) { return asked == type; });
}

bool CommandSink::asks(const QObject* owner, const Which& which) const
{
    return std::ranges::any_of(m_questions,
        [&](const Question& question) { return question.owner == owner && which(question.type, question.fields); });
}

void CommandSink::forget(const QObject* owner, QLatin1StringView type)
{
    forget(owner, [type](const QString& asked, const QJsonObject&) { return asked == type; });
}

void CommandSink::forget(const QObject* owner, const Which& which)
{
    m_questions.removeIf([&](const auto& entry) { return entry->owner == owner && which(entry->type, entry->fields); });
}

void CommandSink::hear(QLatin1StringView type, QObject* owner, Heard heard)
{
    Q_ASSERT(!m_hearers.value(type).owner);
    m_hearers.insert(type, { .owner = owner, .heard = std::move(heard) });
}

void CommandSink::receive(const QJsonObject& event)
{
    const auto type = event["type"_L1].toString();
    const auto epoch = event["accountEpoch"_L1].toInteger(-1);
    if (epoch < 0) {
        unreadable(type, u"its account epoch is missing or not a whole number"_s);
        return;
    }
    if (!admits(type, { .userId = event["accountUserId"_L1].toString(), .epoch = static_cast<std::uint64_t>(epoch) }))
        return;
    const auto id = event["requestId"_L1].toString();
    if (type == "command.done"_L1 || type == "command.result"_L1)
        answer(id, event);
    else if (type == "command.error"_L1)
        answer(id, std::unexpected(Refusal { .message = event["message"_L1].toString(), .cause = event["cause"_L1].toString() }));
    else if (const auto hearer = m_hearers.value(type); hearer.owner)
        hearer.heard(event);
}

// The notebook belongs to the device, not to the sign-in. Any other event of another account is not for this window,
// unless it brings that account.
bool CommandSink::admits(const QString& type, const Account& from)
{
    if (from == m_account || type.startsWith("notes."_L1))
        return true;
    const bool signs = type == "auth.ready"_L1 || type == "auth.required"_L1;
    if (from.epoch < m_account.epoch || (!signs && (type != "system.ready"_L1 || from.epoch == m_account.epoch)))
        return false;
    setAccount(from);
    return true;
}

void CommandSink::setAccount(const Account& account)
{
    m_account = account;
    endQuestions({ .message = {}, .cause = u"ended"_s });
    emit accountChanged();
}

void CommandSink::answer(const QString& id, const Answer& answer)
{
    if (const auto question = m_questions.take(id); question.owner)
        question.answered(answer);
}

void CommandSink::endQuestions(const Refusal& why)
{
    for (const auto& id : m_questions.keys())
        answer(id, std::unexpected(why));
}

void CommandSink::report(const Refusal& refusal)
{
    if (!refusal.quiet())
        emit failed(refusal.message);
}

void CommandSink::unreadable(const QString& type, const QString& reason)
{
    const auto fault = type.isEmpty() ? u"the app could not read an event: %1"_s.arg(reason)
                                      : u"the app could not read the event %1: %2"_s.arg(type, reason);
    if (std::exchange(m_lastFault, fault) != fault)
        qWarning().noquote() << fault;
}

}
