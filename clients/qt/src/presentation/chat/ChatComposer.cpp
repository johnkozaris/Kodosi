#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatDock.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "runtime/CommandSink.hpp"

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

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
    return asking() && kindOf(m_replies.at(m_current).question) != "terminal"_L1;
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
    if (version != m_askVersion || !m_visible || !asking() || index < 0 || index >= m_ask.value(u"questions"_s).toList().size())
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
    return { value.value(u"text"_s).toString(), value.value(u"literal"_s).toBool() };
}

QJsonObject SessionChat::Draft::json() const
{
    return { { u"text"_s, text }, { u"literal"_s, literal } };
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
    storeDraft(m_draftKey, { { u"draft"_s, m_draft.json() } });
}

void SessionChat::storeDraft(const QString& key, QJsonObject fields)
{
    if (key.isEmpty())
        return;
    fields.insert("sessionId"_L1, m_sessionId);
    fields.insert("key"_L1, key);
    (void)m_runtime.send("chat.saveDraft"_L1, std::move(fields));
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
    const auto kept = text(stored, "key") == key ? Draft::stored(stored.value(u"draft"_s).toObject()) : Draft {};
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
        return !words.isEmpty() && sendAnswer({ { u"kind"_s, u"deny"_s }, { u"text"_s, words } });
    if ((words.isEmpty() && m_attachments.empty()) || m_attachments.preparing() > 0 || !m_documents || m_pipe.isEmpty())
        return false;
    const auto attached = m_attachments.contents();
    if (m_message.id.isEmpty() || m_message.draft != m_draft || m_message.attached != attached)
        m_message = { .id = CommandSink::newId(), .draft = m_draft, .attached = attached };
    const QJsonObject message { { u"destination"_s, m_chat->destination }, { u"literal"_s, m_draft.literal },
        { u"pipe"_s, m_documents->connection(m_pipe) }, { u"messageId"_s, m_message.id }, { u"text"_s, words },
        { u"pictures"_s, QJsonArray::fromStringList(attached.pictures) }, { u"files"_s, QJsonArray::fromStringList(attached.files) } };
    m_runtime.ask("chat.send"_L1, message, this,
        [this, version = m_attachments.version(), draft = m_draft, key = m_draftKey](const CommandSink::Answer& answer) {
            finishSend(answer, version, draft, key);
        });
    m_attachments.beginSend();
    refuse({});
    emit sendingChanged();
    return true;
}

void SessionChat::finishSend(const CommandSink::Answer& answer, quint64 version, const Draft& draft, const QString& key)
{
    const bool current = version == m_attachments.version();
    m_attachments.endSend(answer.has_value());
    if (!current) {
        if (answer && !key.isEmpty()) {
            storeDraft(key, { { u"expected"_s, draft.json() }, { u"draft"_s, Draft {}.json() } });
            // That conversation can be open again, with the message in the box.
            if (key == m_draftKey && draft == m_draft)
                changeDraft({}, false);
        }
    } else if (answer) {
        if (!draft.text.isEmpty() && m_draft.text.startsWith(draft.text)) {
            auto rest = m_draft.text.sliced(draft.text.size());
            if (rest.startsWith(u' ') && (rest.size() == 1 || !rest.at(1).isSpace()))
                rest.removeFirst();
            changeDraft(Draft::inserted(rest));
        }
        m_message = {};
    } else {
        if (answer.error().cause == "notSent"_L1)
            m_message = {};
        refuse(answer.error().message);
    }
    closeIfIdle();
    emit sendingChanged();
}

void SessionChat::sendAlone(const QString& words, const QString& agent, const QString& incarnation, std::function<void(bool)> done)
{
    if (m_alone || words.isEmpty()) {
        done(false);
        return;
    }
    m_alone = std::make_shared<Alone>(words, agent, incarnation, std::move(done));
    m_aloneWait.start();
    watch(false);
    deliverAlone();
}

void SessionChat::deliverAlone()
{
    if (!m_alone || m_alone->sent || !m_linked || !m_chat)
        return;
    // The words reach only the agent that the person chose: another agent in this session, or a question of this one, takes none.
    if (!canWrite() || asking() || text(m_chat->facts, "agent") != m_alone->agent || !m_documents || m_pipe.isEmpty()) {
        finishAlone(false);
        return;
    }
    m_alone->sent = true;
    const QJsonObject promptFor { { u"agent"_s, m_alone->agent }, { u"incarnationId"_s, m_alone->incarnation } };
    m_runtime.ask("chat.send"_L1, { { u"destination"_s, m_chat->destination }, { u"pipe"_s, m_documents->connection(m_pipe) },
        { u"messageId"_s, CommandSink::newId() }, { u"text"_s, m_alone->words }, { u"promptFor"_s, promptFor } }, this,
        [this, alone = m_alone](const CommandSink::Answer& answer) {
            if (m_alone == alone)
                finishAlone(answer.has_value());
        });
}

void SessionChat::finishAlone(const bool sent)
{
    if (!m_alone)
        return;
    m_aloneWait.stop();
    const auto done = std::exchange(m_alone, {})->done;
    unwatch(false);
    done(sent);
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
    const auto kind = answer.value(u"kind"_s).toString();
    QJsonObject given { { u"kind"_s, kind } };
    if (kind == "deny"_L1 && !answer.value(u"text"_s).toString().isEmpty())
        given.insert(u"text"_s, answer.value(u"text"_s).toString());
    else if (kind == "answers"_L1)
        given.insert(u"answers"_s, QJsonArray::fromVariantList(answer.value(u"answers"_s).toList()));
    else if (kind == "plan"_L1)
        given.insert(u"choice"_s, answer.value(u"choice"_s).toString());
    else if (kind != "allow"_L1 && kind != "always"_L1 && kind != "deny"_L1)
        return false;
    const bool sent = request({ { u"do"_s, u"answer"_s }, { u"ask"_s, ask }, { u"answer"_s, given } });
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
    m_ask = asking() ? dock::ask(m_replies.at(m_current).question, m_thread) : QVariantMap {};
    if (asking())
        m_ask.insert(u"version"_s, m_askVersion);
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
        if (values.value(u"name"_s).toString() == name)
            return values.value(u"opens"_s).toString();
    }
    return {};
}

}
