#pragma once

#include "presentation/ProviderQueries.hpp"

#include <QVariantMap>

namespace kodosi {
class ProviderFilesModel final : public ProviderQueries {
    Q_OBJECT
    Q_PROPERTY(QVariantMap installation READ installation NOTIFY installationChanged FINAL)

public:
    using ProviderQueries::ProviderQueries;

    QVariantMap installation() const { return m_installation; }

    Q_INVOKABLE void inspect(const QString& provider, const QString& directory);
    Q_INVOKABLE void reset();

signals:
    void installationChanged();

private:
    QVariantMap m_installation;
};
}
