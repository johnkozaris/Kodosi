#include "presentation/account/AccountModel.hpp"
#include "app/AppLanguage.hpp"

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
AccountModel::AccountModel(CommandSink& commands)
    : m_commands(commands)
{
    commands.hear("account.state"_L1, this, [this](const QJsonObject& event) { receive(event); });
    commands.hear("connection.state"_L1, this, [this](const QJsonObject& event) { setOnline(event["online"_L1].toBool(true)); });
}

void AccountModel::receive(const QJsonObject& event)
{
    const auto pages = [](const QVariantMap& state) {
        // A page that asks for a code belongs to the kodosi command.
        const auto page = state.contains(u"code"_s) ? QString {} : state.value(u"page"_s).toString();
        return std::pair { page, state.value(u"deletion"_s).toMap().value(u"page"_s).toString() };
    };
    const auto before = std::exchange(m_state, event.toVariantMap());
    const auto [page, deletionPage] = pages(m_state);
    const auto [pageBefore, deletionPageBefore] = pages(before);
    const bool heard = std::exchange(m_heard, true);
    const auto stepBefore = heard ? before.value(u"step"_s).toString() : QString {};
    emit changed();
    if (step() != stepBefore)
        emit stepChanged(stepBefore);
    if (!heard)
        return;
    if (!page.isEmpty() && page != pageBefore)
        emit signInPageReady(page);
    if (!deletionPage.isEmpty() && deletionPage != deletionPageBefore)
        emit deletionPageReady(deletionPage);
    if (stepBefore == "browser"_L1 && step() == "finishing"_L1)
        emit browserAnswered();
}

void AccountModel::go(const char* command, const QJsonObject& fields)
{
    m_commands.ask(QLatin1StringView(command), fields, this, [](const CommandSink::Answer&) {});
}

void AccountModel::login()
{
    go("auth.login.start", { { u"browser"_s, u"system"_s }, { u"language"_s, AppLanguage::current() } });
}

void AccountModel::stopReset()
{
    const auto reset = m_state.value(u"reset"_s).toMap();
    go("devices.reset.cancel", { { u"resetId"_s, reset.value(u"resetId"_s).toString() } });
}

void AccountModel::setOnline(bool value)
{
    if (std::exchange(m_online, value) != value)
        emit onlineChanged();
}

void AccountModel::forget()
{
    m_state = { { u"step"_s, u"restoring"_s } };
    m_heard = false;
    setOnline(true);
    emit changed();
}
}
