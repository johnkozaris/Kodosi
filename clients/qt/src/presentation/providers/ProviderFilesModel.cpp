#include "presentation/providers/ProviderFilesModel.hpp"

using namespace Qt::StringLiterals;

namespace kodosi {
void ProviderFilesModel::inspect(const QString& provider, const QString& directory)
{
    m_installation.clear();
    emit installationChanged();
    request("provider.inspect"_L1, provider, directory, {}, [this](const QJsonObject& result) {
        m_installation = result.toVariantMap();
        emit installationChanged();
    });
}

void ProviderFilesModel::reset()
{
    clearQueries();
    m_installation.clear();
    emit installationChanged();
    emit statusChanged();
}
}
