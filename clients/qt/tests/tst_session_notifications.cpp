#include "SessionFixture.hpp"
#include "platform/SessionNotifications.hpp"

#include <QtTest/QTest>

using namespace Qt::StringLiterals;

namespace {
class Driver final : public kodosi::DesktopNotificationDriver {
public:
    QStringList posted;
    QStringList withdrawn;

    void post(const kodosi::DesktopNotification& notification) override { posted.append(notification.sessionId); }
    void withdraw(const QString& sessionId) override { withdrawn.append(sessionId); }
};
}

class SessionNotificationsTest final : public QObject {
    Q_OBJECT

private slots:
    void aProgramSpeaksOnlyForItsOwnRunOnThisComputer()
    {
        test::Commands commands;
        kodosi::SessionCatalogModel sessions(commands);
        Driver driver;
        kodosi::SessionNotifications notifications(commands, sessions, driver);
        const auto list = [&](bool remote, int incarnation) {
            commands.list({ test::session(1, remote, { { u"attention"_s, true }, { u"incarnationId"_s, test::id(incarnation) } }) });
        };
        const auto notify = [&](int incarnation) {
            commands.say(u"term.notification"_s,
                { { u"sessionId"_s, test::id(1) }, { u"runtimeIncarnationId"_s, test::id(incarnation) }, { u"title"_s, u"Build"_s },
                    { u"body"_s, u"Done"_s }, { u"cue"_s, u"list"_s } });
        };
        list(true, 101);
        notify(101);
        list(false, 101);
        notify(100);
        QVERIFY(driver.posted.isEmpty());
        notify(101);
        QCOMPARE(driver.posted.size(), 1);
        list(false, 102);
        QCOMPARE(driver.withdrawn, driver.posted);
    }
};

QTEST_GUILESS_MAIN(SessionNotificationsTest)
#include "tst_session_notifications.moc"
