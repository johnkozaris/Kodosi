#include "presentation/AccountModel.hpp"
#include "app/AppLanguage.hpp"
#include "presentation/Workspace.hpp"

namespace kodosi {
AccountModel::AccountModel(Workspace& workspace)
    : m_workspace(workspace)
{
}

void AccountModel::login()
{
    m_cancelling = false;
    m_workspace.sendUntracked(QStringLiteral("auth.login.start"),
        { { QStringLiteral("browser"), QStringLiteral("system") }, { QStringLiteral("language"), AppLanguage::current() } });
}

void AccountModel::cancelLogin()
{
    m_cancelling = true;
    m_workspace.sendUntracked(QStringLiteral("auth.login.cancel"));
}

void AccountModel::deleteAccount()
{
    m_workspace.sendUntracked(QStringLiteral("auth.deleteAccount"));
}

void AccountModel::cancelDeletion()
{
    endDeletion();
    m_workspace.sendUntracked(QStringLiteral("auth.deleteAccount.cancel"));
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
    m_credentialStore = event.value(QStringLiteral("credentialStore")).toString();
    m_credentialFolder = event.value(QStringLiteral("credentialFolder")).toString();
}

void AccountModel::logout()
{
    m_workspace.sendUntracked(QStringLiteral("auth.logout"));
}

void AccountModel::retryConnection()
{
    m_workspace.sendUntracked(QStringLiteral("connection.retry"));
}

void AccountModel::setOnline(bool value)
{
    if (m_online == value)
        return;
    m_online = value;
    emit onlineChanged();
}

void AccountModel::reset()
{
    m_userId.clear();
    m_displayName.clear();
    m_signInPage.clear();
    m_restoring.clear();
    m_credentialStore.clear();
    m_credentialFolder.clear();
    m_epoch.reset();
    m_finalizing = true;
    endDeletion();
    emit accountChanged();
    emit loginChanged();
}
}
