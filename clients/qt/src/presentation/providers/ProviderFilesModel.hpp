#pragma once

#include "presentation/providers/ProviderQueries.hpp"

#include <QVariantMap>

namespace kodosi {
class ProviderFilesModel final : public ProviderQueries {
    Q_OBJECT
    Q_PROPERTY(QVariantMap installation MEMBER m_installation NOTIFY installationChanged FINAL)

public:
    using ProviderQueries::ProviderQueries;

    Q_INVOKABLE void inspect(const QString& provider, const QString& directory);
    Q_INVOKABLE void reset();

signals:
    void installationChanged();

private:
    QVariantMap m_installation;
};
}
