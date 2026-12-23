#pragma once

#include <QCoreApplication>
#include <QString>
#include <QStringList>
#include <QVariantMap>

namespace kodosi {

class ChatWords final {
    Q_DECLARE_TR_FUNCTIONS(ChatWords)
public:
    [[nodiscard]] static QString icon(const QString& kind);
    [[nodiscard]] static QString mode(const QString& mode);
    [[nodiscard]] static QString modeIcon(const QString& mode);
    /// What an agent does now.
    [[nodiscard]] static QString doing(const QString& kind);
    /// How a person can approve a plan.
    [[nodiscard]] static QString approval(const QString& choice);
    [[nodiscard]] static QString trail(int steps, int decisions);
    [[nodiscard]] static QString duration(qint64 ms);
    [[nodiscard]] static QString worked(qint64 ms) { return tr("worked for %1").arg(duration(ms)); }
    [[nodiscard]] static QString tokens(qint64 used, qint64 window);
    [[nodiscard]] static QString cost(double dollars);
    [[nodiscard]] static QString credits(double count);
    [[nodiscard]] static QString modelName(const QString& model, const QVariantMap& models);
};

}
