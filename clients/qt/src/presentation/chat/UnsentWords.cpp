#include "presentation/chat/UnsentWords.hpp"
#include "runtime/CommandSink.hpp"
#include "runtime/RuntimeCall.hpp"

#include <kodosi_runtime.h>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

MessageWords MessageWords::from(const QJsonObject& value)
{
    return { .text = value["text"_L1].toString(), .literal = value["literal"_L1].toBool() };
}

QJsonObject MessageWords::json() const
{
    return { { u"text"_s, text }, { u"literal"_s, literal } };
}

UnsentWords::UnsentWords(CommandSink& runtime, QObject* parent)
    : QObject(parent)
    , m_runtime(runtime)
{
}

// A text area echoes what it is given. Only an actual edit can make a slash at the start a command.
void UnsentWords::setText(const QString& text)
{
    if (text != m_words.text)
        put({ .text = text });
}

void UnsentWords::append(const QString& text)
{
    put(step({ { u"type"_s, u"append"_s }, { u"text"_s, text } }));
}

void UnsentWords::line(const QString& text)
{
    put(step({ { u"type"_s, u"line"_s }, { u"text"_s, text } }));
}

void UnsentWords::sent(const MessageWords& message)
{
    put(step({ { u"type"_s, u"sent"_s }, { u"draft"_s, message.json() } }));
}

QString UnsentWords::lend()
{
    m_lent = m_words;
    show({});
    return m_lent->text;
}

void UnsentWords::settle(bool arrived)
{
    const auto lent = std::exchange(m_lent, {});
    if (!lent)
        return;
    if (!arrived)
        show(step({ { u"type"_s, u"returned"_s }, { u"draft"_s, lent->json() } }));
    save();
}

void UnsentWords::open(const QJsonObject& place)
{
    if (m_place == place || m_runtime.asks(this, "draft.read"_L1))
        return;
    m_runtime.ask("draft.read"_L1, { { u"place"_s, place } }, this, [this, place](const CommandSink::Answer& answer) {
        if (answer)
            move(place, MessageWords::from(answer->value("draft"_L1).toObject()));
    });
}

void UnsentWords::move(const QJsonObject& place, const MessageWords& kept)
{
    if (m_place == place)
        return;
    const auto next = m_place.isEmpty() ? step({ { u"type"_s, u"join"_s }, { u"kept"_s, kept.json() } }) : kept;
    m_place = place;
    show(next);
    if (next != kept)
        save();
}

void UnsentWords::forget()
{
    m_runtime.forget(this, "draft.read"_L1);
    m_place = {};
    m_lent.reset();
    show({});
}

MessageWords UnsentWords::step(const QJsonObject& action) const
{
    const auto next = runtimeStep(kodosi_draft_step, m_words.json(), action);
    return next.isEmpty() ? m_words : MessageWords::from(next);
}

void UnsentWords::put(const MessageWords& next)
{
    if (next == m_words)
        return;
    show(next);
    save();
}

void UnsentWords::show(const MessageWords& next)
{
    if (std::exchange(m_words, next) != next)
        emit changed();
}

void UnsentWords::save()
{
    if (!m_place.isEmpty() && !m_lent)
        (void)m_runtime.send("draft.save"_L1, { { u"place"_s, m_place }, { u"draft"_s, m_words.json() } });
}

}
