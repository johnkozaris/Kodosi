#include "presentation/SharingModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "runtime/CommandSink.hpp"

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
// A person has to read what they agree to, so a question without its words is none.
bool complete(const QJsonObject& question)
{
    const auto asker = question["asker"_L1];
    return std::ranges::none_of(std::initializer_list { "approvalId"_L1, "title"_L1, "message"_L1, "consent"_L1, "confirm"_L1 },
               [&](QLatin1StringView words) { return question[words].toString().isEmpty(); })
        && (asker.isString() || asker.isNull()) && question["readSeconds"_L1].toInteger(-1) >= 0;
}
}

SharingModel::SharingModel(CommandSink& commands, DesktopStateModel& desktop)
    : m_commands(commands)
{
    commands.hear("sharing.approval"_L1, this, [this, &desktop](const QJsonObject& event) {
        if (!complete(event)) {
            m_commands.unreadable(event["type"_L1].toString(), u"its question is incomplete"_s);
            return;
        }
        if (placeOf(event["approvalId"_L1].toString()) >= 0)
            return;
        const auto asker = event["asker"_L1].toString();
        auto question = event.toVariantMap();
        question.insert(u"asker"_s, asker);
        m_questions.append(question);
        if (m_questions.size() == 1)
            emit questionChanged();
        // The person did not ask for it here.
        if (!asker.isEmpty())
            desktop.askForAttention();
    });
    commands.hear("sharing.approvalEnded"_L1, this, [this](const QJsonObject& event) { forget(event["approvalId"_L1].toString()); });
}

void SharingModel::answer(const QString& approvalId, bool allow)
{
    if (placeOf(approvalId) >= 0
        && m_commands.perform("sharing.answer"_L1, { { u"approvalId"_s, approvalId }, { u"allow"_s, allow } }))
        forget(approvalId);
}

qsizetype SharingModel::placeOf(const QString& approvalId) const
{
    const auto asked = std::ranges::find_if(
        m_questions, [&](const QVariant& question) { return question.toMap().value(u"approvalId"_s).toString() == approvalId; });
    return asked == m_questions.end() ? -1 : asked - m_questions.begin();
}

void SharingModel::forget(const QString& approvalId)
{
    const auto place = placeOf(approvalId);
    if (place < 0)
        return;
    m_questions.removeAt(place);
    if (place == 0)
        emit questionChanged();
}

void SharingModel::reset()
{
    if (m_questions.isEmpty())
        return;
    m_questions.clear();
    emit questionChanged();
}
}
