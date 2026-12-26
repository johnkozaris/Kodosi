#pragma once

#include <QObject>
#include <QString>
#include <QUrl>

namespace kodosi {

struct LinkDecision {
    enum class Action {
        Open,
        Ask,
        /// A file that does not open here, because it could run or lies on another computer. A canvas can show it.
        Show,
        Refuse,
    };

    Action action;
    QUrl url;
    QString shown;
    QString reason;
};

[[nodiscard]] LinkDecision decideLink(const QString& value, const QString& otherComputer = {});

/// Follows the links that people click. The window asks before a link opens another app, and says why Kodosi opens none.
class Links final : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    /// The other computer is the one that the link comes from, when that is not this one.
    Q_INVOKABLE void follow(const QString& link, const QString& otherComputer = {}) { follow(decideLink(link, otherComputer), false); }
    void follow(const LinkDecision& decision, bool onCanvas);

signals:
    void asked(const QUrl& link, const QString& shown, bool onCanvas);
    void refused(const QString& shown, const QString& reason);
    void failed(const QString& message);
};

}
