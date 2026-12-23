#pragma once
#include <QList>
#include <QString>

class QCoreApplication;

namespace kodosi::AppLanguage {

struct Choice {
    QString tag;
    QString name;
};

const QList<Choice>& choices();
/// The language that the app has when the person chose this one, or none.
QString resolved(const QString& chosen);
QString name(const QString& tag);
/// The app and the runtime speak it from now on.
void install(QCoreApplication& app, const QString& chosen);
QString current();

}
