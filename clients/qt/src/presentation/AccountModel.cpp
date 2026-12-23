#include "presentation/AccountModel.hpp"
#include "app/AppLanguage.hpp"

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
AccountModel::AccountModel(CommandSink& commands)
    : m_commands(commands)
{
    commands.hear("auth.finalizing"_L1, this, [this](const QJsonObject&) {
        const bool fromBrowser = !std::exchange(m_signInPage, {}).isEmpty();
        m_finalizing = true;
        m_restoring.clear();
        emit loginChanged();
        if (fromBrowser)
            emit browserAnswered();
    });
    commands.hear("auth.browser"_L1, this, [this](const QJsonObject& event) {
        m_finalizing = false;
        m_restoring.clear();
        m_signInPage = event["url"_L1].toString();
        emit loginChanged();
        emit signInPageReady(m_signInPage);
    });
    commands.hear("auth.deletion_pending"_L1, this, [this](const QJsonObject& event) {
        m_deleting = true;
        m_deletionUri = event["confirmationUri"_L1].toString();
        emit deletionChanged();
    });
    commands.hear("connection.state"_L1, this, [this](const QJsonObject& event) { setOnline(event["online"_L1].toBool(true)); });
}

void AccountModel::login()
{
    m_cancelling = false;
    m_commands.ask("auth.login.start"_L1, { { u"browser"_s, u"system"_s }, { u"language"_s, AppLanguage::current() } }, this,
        [this](const CommandSink::Answer& answer) {
            if (answer)
                return;
            m_finalizing = false;
            m_signInPage.clear();
            emit loginChanged();
            // A person who cancels the sign-in needs no notice that it was cancelled.
            if (!std::exchange(m_cancelling, false))
                m_commands.report(answer.error());
        });
}

void AccountModel::cancelLogin()
{
    m_cancelling = true;
    m_commands.perform("auth.login.cancel"_L1);
}

void AccountModel::deleteAccount()
{
    m_commands.ask("auth.deleteAccount"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (answer)
            return;
        endDeletion();
        m_commands.report(answer.error());
    });
}

void AccountModel::cancelDeletion()
{
    endDeletion();
    m_commands.perform("auth.deleteAccount.cancel"_L1);
}

void AccountModel::endDeletion()
{
    if (!m_deleting && m_deletionUri.isEmpty())
        return;
    m_deleting = false;
    m_deletionUri.clear();
    emit deletionChanged();
}

void AccountModel::receivePlace(const QJsonObject& event)
{
    m_finalizing = false;
    m_credentialStore = event["credentialStore"_L1].toString();
    m_credentialFolder = event["credentialFolder"_L1].toString();
}

void AccountModel::restore(const QJsonObject& event)
{
    m_restoring = event["reason"_L1].toString();
    receivePlace(event);
    emit loginChanged();
}

void AccountModel::settle(const QJsonObject& event)
{
    m_restoring.clear();
    m_signInPage.clear();
    endDeletion();
    if (const auto name = event["displayName"_L1].toString(); !name.isEmpty())
        m_displayName = name;
    receivePlace(event);
    emit accountChanged();
    emit loginChanged();
}

void AccountModel::setOnline(bool value)
{
    if (std::exchange(m_online, value) != value)
        emit onlineChanged();
}

void AccountModel::reset()
{
    m_displayName.clear();
    m_signInPage.clear();
    m_restoring.clear();
    m_credentialStore.clear();
    m_credentialFolder.clear();
    m_finalizing = true;
    endDeletion();
    setOnline(true);
    emit accountChanged();
    emit loginChanged();
}
}
