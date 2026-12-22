#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatItem.hpp"
#include "presentation/CanvasDocuments.hpp"

#include <kodosi_runtime.h>

#include <QUuid>

#include <algorithm>
#include <utility>

namespace kodosi {
using namespace chat;
namespace {
/// Two pieces of a draft as one, with a space between them where neither brings one.
QString joined(const QString& before, const QString& after)
{
    return before.isEmpty() ? after : after.isEmpty() || before.back().isSpace() ? before + after : before + u' ' + after;
}
}

bool SessionChat::asking() const
{
    return m_chat && m_current < m_replies.size();
}

bool SessionChat::waitingForAgent() const
{
    return m_chat && !m_replies.isEmpty() && !asking();
}

bool SessionChat::acceptsWords() const
{
    return asking() && kindOf(m_replies.at(m_current).question) != QStringLiteral("terminal");
}

bool SessionChat::unconfirmed() const
{
    return asking() && m_replies.at(m_current).state == Reply::State::Unconfirmed;
}

QVariantMap SessionChat::picks() const
{
    return asking() ? m_replies.at(m_current).picks : QVariantMap {};
}

void SessionChat::pick(quint32 version, int index, const QStringList& values)
{
    if (version != m_askVersion || !m_visible || !asking() || index < 0 || index >= m_ask.value(QStringLiteral("questions")).toList().size())
        return;
    m_replies[m_current].picks.insert(QString::number(index), values);
    emit picksChanged();
}

QString SessionChat::draft() const
{
    return acceptsWords() ? m_replies.at(m_current).words : m_draft.text;
}

void SessionChat::setDraft(const QString& draft)
{
    // TextArea echoes programmatic writes. Only an actual edit makes a literal draft a command.
    if (this->draft() == draft)
        return;
    if (!acceptsWords()) {
        changeDraft({ draft });
        return;
    }
    m_replies[m_current].words = draft;
    emit draftChanged();
}

// Only direct typing can turn a leading slash into a command.
SessionChat::Draft SessionChat::Draft::inserted(const QString& words)
{
    return { words, words.trimmed().startsWith(u'/') };
}

SessionChat::Draft SessionChat::Draft::stored(const QJsonObject& value)
{
    return { value.value(QStringLiteral("text")).toString(), value.value(QStringLiteral("literal")).toBool() };
}

QJsonObject SessionChat::Draft::json() const
{
    return { { QStringLiteral("text"), text }, { QStringLiteral("literal"), literal } };
}

void SessionChat::changeDraft(Draft draft, bool save)
{
    if (m_draft == draft)
        return;
    m_draft = std::move(draft);
    if (save)
        saveDraft();
    emit draftChanged();
}

void SessionChat::saveDraft()
{
    storeDraft(m_draftKey, QStringLiteral("chat.saveDraft"), { { QStringLiteral("draft"), m_draft.json() } });
}

void SessionChat::storeDraft(const QString& key, const QString& operation, QJsonObject fields)
{
    if (!m_documents || key.isEmpty())
        return;
    fields.insert(QStringLiteral("type"), operation);
    fields.insert(QStringLiteral("requestId"), QUuid::createUuidV7().toString(QUuid::WithoutBraces));
    fields.insert(QStringLiteral("sessionId"), m_sessionId);
    fields.insert(QStringLiteral("key"), key);
    (void)m_documents->commands().send(fields);
}

void SessionChat::followDraft()
{
    const auto key = text(m_chat->facts, "draftKey");
    const bool reset = m_destination != m_chat->destination;
    // A new connection can still belong to the same saved conversation.
    if (m_draftKey.isEmpty() ? reset && !m_destination.isEmpty() : key != m_draftKey) {
        m_attachments.clear();
        m_message = {};
    }
    if (reset) {
        // A reset closes the old questions, even if it reopens the same saved conversation.
        const auto replies = std::exchange(m_replies, {});
        if (!m_draftKey.isEmpty()) {
            for (const auto& reply : replies) {
                if (reply.unsent())
                    write(reply.words);
            }
        }
    }
    if (key == m_draftKey)
        return;
    const auto stored = std::exchange(m_storedDraft, {});
    const auto kept = text(stored, "key") == key ? Draft::stored(stored.value(QStringLiteral("draft")).toObject()) : Draft {};
    auto next = kept;
    // What was begun before the chat knew its conversation joins the unsent message of that conversation.
    if (m_draftKey.isEmpty() && !m_draft.text.isEmpty())
        next = kept.text.isEmpty() ? m_draft : Draft::inserted(joined(kept.text, m_draft.text));
    m_draftKey = key;
    changeDraft(next, false);
    if (next != kept)
        saveDraft();
}

void SessionChat::write(const QString& words, bool replace)
{
    changeDraft(Draft::inserted(replace ? words : joined(m_draft.text, words)));
}

bool SessionChat::submit()
{
    const auto words = draft().trimmed();
    if (!canWrite() || sending())
        return false;
    if (asking())
        return !words.isEmpty() && sendAnswer({ { QStringLiteral("kind"), QStringLiteral("deny") }, { QStringLiteral("text"), words } });
    if ((words.isEmpty() && m_attachments.empty()) || m_attachments.preparing() > 0 || !m_documents || m_pipe.isEmpty())
        return false;
    const auto attached = m_attachments.contents();
    if (m_message.id.isEmpty() || m_message.draft != m_draft || m_message.attached != attached)
        m_message = { .id = QUuid::createUuidV7().toString(QUuid::WithoutBraces), .draft = m_draft, .attached = attached };
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject message { { QStringLiteral("type"), QStringLiteral("chat.send") }, { QStringLiteral("requestId"), request },
        { QStringLiteral("destination"), m_chat->destination },
        { QStringLiteral("literal"), m_draft.literal },
        { QStringLiteral("pipe"), m_documents->connection(m_pipe) }, { QStringLiteral("messageId"), m_message.id }, { QStringLiteral("text"), words },
        { QStringLiteral("pictures"), QJsonArray::fromStringList(attached.pictures) },
        { QStringLiteral("files"), QJsonArray::fromStringList(attached.files) } };
    if (const auto sent = m_documents->commands().send(message); !sent) {
        refuse(sent.error().message);
        return false;
    }
    m_sent = { .draftVersion = m_attachments.version(), .request = request, .draft = m_draft, .draftKey = m_draftKey };
    m_attachments.beginSend();
    refuse({});
    emit sendingChanged();
    return true;
}

void SessionChat::sendAlone(const QString& words, const QString& agent, const QString& incarnation, std::function<void(bool)> done)
{
    if (m_alone || words.isEmpty()) {
        done(false);
        return;
    }
    m_alone = Alone { .words = words, .agent = agent, .incarnation = incarnation, .request = {}, .done = std::move(done) };
    m_aloneWait.start();
    watch(false);
    deliverAlone();
}

void SessionChat::deliverAlone()
{
    if (!m_alone || !m_alone->request.isEmpty() || !m_linked || !m_chat)
        return;
    // The words reach only the agent that the person chose: another agent in this session, or a question of this one, takes none.
    if (!canWrite() || asking() || text(m_chat->facts, "agent") != m_alone->agent || !m_documents || m_pipe.isEmpty()) {
        finishAlone(false);
        return;
    }
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject message { { QStringLiteral("type"), QStringLiteral("chat.send") }, { QStringLiteral("requestId"), request },
        { QStringLiteral("destination"), m_chat->destination },
        { QStringLiteral("pipe"), m_documents->connection(m_pipe) }, { QStringLiteral("messageId"), QUuid::createUuidV7().toString(QUuid::WithoutBraces) },
        { QStringLiteral("text"), m_alone->words },
        { QStringLiteral("promptFor"), QJsonObject { { QStringLiteral("agent"), m_alone->agent },
                                             { QStringLiteral("incarnationId"), m_alone->incarnation } } } };
    if (!m_documents->commands().send(message)) {
        finishAlone(false);
        return;
    }
    m_alone->request = request;
}

void SessionChat::finishAlone(const bool sent)
{
    if (!m_alone)
        return;
    m_aloneWait.stop();
    const auto done = std::exchange(m_alone, std::nullopt)->done;
    unwatch(false);
    done(sent);
}

bool SessionChat::answered(const QJsonObject& event)
{
    if (m_alone && !m_alone->request.isEmpty() && event.value(QStringLiteral("requestId")).toString() == m_alone->request) {
        finishAlone(event.value(QStringLiteral("type")).toString() == QStringLiteral("chat.result"));
        return true;
    }
    if (!sending() || event.value(QStringLiteral("requestId")).toString() != m_sent.request)
        return false;
    finishSend(event.value(QStringLiteral("type")).toString() == QStringLiteral("chat.result"),
        text(event, "message"), text(event, "cause") == QStringLiteral("notSent"));
    return true;
}

void SessionChat::abandonSend(const QString& reason)
{
    finishAlone(false);
    if (sending())
        finishSend(false, reason, false);
}

void SessionChat::finishSend(bool accepted, const QString& reason, bool notSent)
{
    const auto sent = std::exchange(m_sent, {});
    const bool current = sent.draftVersion == m_attachments.version();
    m_attachments.endSend(accepted);
    if (!current) {
        if (accepted && !sent.draftKey.isEmpty()) {
            storeDraft(sent.draftKey, QStringLiteral("chat.saveDraft"),
                { { QStringLiteral("expected"), sent.draft.json() }, { QStringLiteral("draft"), Draft {}.json() } });
            // That conversation can be open again, with the message in the box.
            if (sent.draftKey == m_draftKey && sent.draft == m_draft)
                changeDraft({}, false);
        }
    } else if (accepted) {
        const auto& words = sent.draft.text;
        if (!words.isEmpty() && m_draft.text.startsWith(words)) {
            auto rest = m_draft.text.sliced(words.size());
            if (rest.startsWith(u' ') && (rest.size() == 1 || !rest.at(1).isSpace()))
                rest.removeFirst();
            changeDraft(Draft::inserted(rest));
        }
        m_message = {};
    } else {
        if (notSent)
            m_message = {};
        refuse(reason);
    }
    closeIfIdle();
    emit sendingChanged();
}

void SessionChat::refuse(const QString& reason)
{
    if (m_refusal == reason)
        return;
    m_refusal = reason;
    emit refusalChanged();
}

void SessionChat::answer(quint32 version, const QVariantMap& answer)
{
    if (version == m_askVersion && m_visible)
        sendAnswer(answer);
}

bool SessionChat::sendAnswer(const QVariantMap& answer)
{
    if (!canWrite() || !acceptsWords())
        return false;
    auto& reply = m_replies[m_current];
    const auto ask = text(reply.question, "id");
    const auto kind = answer.value(QStringLiteral("kind")).toString();
    QJsonObject given { { QStringLiteral("kind"), kind } };
    if (kind == QStringLiteral("deny") && !answer.value(QStringLiteral("text")).toString().isEmpty())
        given.insert(QStringLiteral("text"), answer.value(QStringLiteral("text")).toString());
    else if (kind == QStringLiteral("answers"))
        given.insert(QStringLiteral("answers"), QJsonArray::fromVariantList(answer.value(QStringLiteral("answers")).toList()));
    else if (kind == QStringLiteral("plan"))
        given.insert(QStringLiteral("choice"), answer.value(QStringLiteral("choice")).toString());
    else if (kind != QStringLiteral("allow") && kind != QStringLiteral("always") && kind != QStringLiteral("deny"))
        return false;
    const bool sent = request({ { QStringLiteral("do"), QStringLiteral("answer") }, { QStringLiteral("ask"), ask }, { QStringLiteral("answer"), given } });
    reply.state = sent ? Reply::State::Sent : Reply::State::Unconfirmed;
    if (sent) {
        // Only a denial carries the typed words. With any other answer they stay, for the message.
        reply.submitted = text(given, "text");
        if (!reply.submitted.isEmpty())
            reply.words = reply.submitted;
    }
    refreshQuestion();
    return sent;
}

void SessionChat::refreshQuestion()
{
    m_current = 0;
    while (m_current < m_replies.size() && m_replies.at(m_current).state == Reply::State::Sent)
        ++m_current;
    ++m_askVersion;
    m_ask = asking() ? shapedAsk(m_replies.at(m_current).question) : QVariantMap {};
    emit asksChanged();
    emit draftChanged();
}

void SessionChat::reconcileReplies(bool snapshot)
{
    const auto previous = std::exchange(m_replies, {});
    // Words under a question that closed were never sent. They become the message.
    for (const auto& reply : previous) {
        if (reply.unsent() && !m_chat->asks.contains(reply.question))
            write(reply.words);
    }
    for (const auto& value : std::as_const(m_chat->asks)) {
        const auto ask = value.toObject();
        const auto kept = std::ranges::find(previous, ask, &Reply::question);
        auto& next = m_replies.emplaceBack();
        if (kept == previous.cend())
            next.question = ask;
        else
            next = *kept;
        if (snapshot && next.state == Reply::State::Sent)
            next.state = Reply::State::Unconfirmed;
    }
    refreshQuestion();
}

QString SessionChat::control(const QString& draft) const
{
    const auto words = draft.trimmed();
    if (m_draft.literal || asking() || !words.startsWith(u'/'))
        return {};
    const auto name = words.sliced(1);
    for (const auto& command : m_commands) {
        const auto values = command.toMap();
        if (values.value(QStringLiteral("name")).toString() == name)
            return values.value(QStringLiteral("opens")).toString();
    }
    return {};
}

}
