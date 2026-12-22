#pragma once

#include <QCoreApplication>
#include <QDateTime>
#include <QString>

namespace kodosi {

class DosiWords final {
    Q_DECLARE_TR_FUNCTIONS(DosiWords)
public:
    [[nodiscard]] static QString icon(const QString& action);
    [[nodiscard]] static QString day(const QDateTime& date, const QDateTime& now);
    [[nodiscard]] static QString mood(const QString& name);
};

}
