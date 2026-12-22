#include "presentation/ProviderFilesModel.hpp"

namespace kodosi {
void ProviderFilesModel::inspect(const QString& provider, const QString& directory)
{
    m_installation.clear();
    request(QStringLiteral("provider.inspect"), provider, directory, {}, [this, provider](const QJsonObject& result) {
        if (result.value(QStringLiteral("provider")).toString() != provider
            || !result.value(QStringLiteral("files")).isArray()) {
            m_error = tr("The provider returned an unexpected response.");
            return;
        }
        m_installation = result.toVariantMap();
        emit installationChanged();
    });
    emit installationChanged();
}

void ProviderFilesModel::reset()
{
    clearQueries();
    m_installation.clear();
    emit installationChanged();
    emit statusChanged();
}
}
