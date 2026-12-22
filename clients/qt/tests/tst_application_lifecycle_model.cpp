#include "app/ApplicationLifecycleModel.hpp"
#include "platform/Presence.hpp"

#include <QTest>

#include <functional>
#include <optional>
#include <utility>
#include <vector>

class ApplicationLifecycleModelTest final : public QObject {
    Q_OBJECT

private slots:
    void quietRestartChecksTheDesktopWhenThePackageArrives();
    void activeInputBeatsAnOldIdleReport();
    void rollbackCancelsBothManualAndAutomaticRestarts();
    void anOutdatedHostRestartsOnlyWhenItRunsInTheBackground();
    void anOutdatedHostThatComesBackIsRestartedOnlyOnce();
    void aBusyOutdatedHostIsAskedOnceAndForcedOnlyOnRequest();
};

void ApplicationLifecycleModelTest::quietRestartChecksTheDesktopWhenThePackageArrives()
{
    kodosi::RuntimeBridge runtime;
    bool quiet = false;
    std::function<void(kodosi::HostStop)> answer;
    kodosi::ApplicationLifecycleModel model(
        runtime, [](auto complete) { complete(kodosi::RuntimeBridge::Result {}); },
        [](bool) { QFAIL("a committed quiet update must not force another host to stop"); },
        [&](kodosi::StopPolicy policy, auto completion) {
            QCOMPARE(policy, kodosi::StopPolicy::QuietUpdate);
            QVERIFY(!answer);
            answer = std::move(completion);
        });
    model.setQuietRestartCheck([&] { return quiet; });
    model.beginInitialStart();
    QTRY_COMPARE(model.state(), kodosi::ApplicationLifecycleModel::State::Ready);
    model.applyRestart(true, 0);
    model.setUpdateInstalled(true);
    QVERIFY(!model.restartRequested());
    model.setUpdatesAutomatically(false);
    quiet = true;
    model.applyRestart(true, 0);
    QVERIFY(!model.restartRequested());
    model.applyRestart(false, 1);
    model.setUpdatesAutomatically(true);
    QVERIFY(!model.restartRequested());
    model.applyRestart(true, 0);
    QVERIFY(answer);
    QVERIFY(!model.restartRequested());
    model.applyRestart(false, 1);
    std::exchange(answer, {})(kodosi::HostStop::Refused);
    QVERIFY(!model.restartRequested());
    model.applyRestart(true, 0);
    QVERIFY(answer);
    std::exchange(answer, {})(kodosi::HostStop::Stopped);
    QVERIFY(model.restartsQuietly());
    model.stop();
}

void ApplicationLifecycleModelTest::rollbackCancelsBothManualAndAutomaticRestarts()
{
    for (const bool automatic : { false, true }) {
        kodosi::RuntimeBridge runtime;
        kodosi::ApplicationLifecycleModel model(
            runtime, [](auto complete) { complete(kodosi::RuntimeBridge::Result {}); }, [](bool) {});
        bool installed = true;
        model.setQuietRestartCheck([] { return true; });
        model.setUpdateCheck([&] { return installed; });
        model.beginInitialStart();
        QTRY_COMPARE(model.state(), kodosi::ApplicationLifecycleModel::State::Ready);
        model.setUpdateInstalled(true);
        installed = false;
        if (automatic)
            model.applyRestart(true, 0);
        else
            model.restart();
        QVERIFY(!model.updateInstalled());
        QVERIFY(!model.restartRequested());
        model.restart();
        QVERIFY(!model.restartRequested());
        model.offerRestart(QStringLiteral("2"), QStringLiteral("1"));
        QVERIFY(!model.updateInstalled());
    }
}

void ApplicationLifecycleModelTest::activeInputBeatsAnOldIdleReport()
{
    using namespace std::chrono_literals;
    kodosi::PresenceFacts facts { .active = true,
        .system = kodosi::PresenceSource::Input { .quiet = true, .readAgainIn = std::nullopt },
        .kodosiInputAge = 1s };
    auto now = kodosi::decidePresence(facts, 60s);
    QCOMPARE(now.state, kodosi::Presence::Kodosi);
    QCOMPARE(now.next, 59s);
    facts.kodosiInputAge = 60s;
    QCOMPARE(kodosi::decidePresence(facts, 60s).state, kodosi::Presence::Idle);
    facts.kodosiInputAge = 0ms;
    facts.away = true;
    QCOMPARE(kodosi::decidePresence(facts, 60s).state, kodosi::Presence::Away);
}

void ApplicationLifecycleModelTest::anOutdatedHostRestartsOnlyWhenItRunsInTheBackground()
{
    using State = kodosi::ApplicationLifecycleModel::State;
    kodosi::RuntimeBridge runtime;
    auto starts = 0;
    std::optional<kodosi::OutdatedHost> outdated = kodosi::OutdatedHost { .foreground = true, .pid = 7, .terminals = 2 };
    std::function<void(kodosi::HostStop)> stopping;
    kodosi::ApplicationLifecycleModel model(
        runtime,
        [&](kodosi::ApplicationLifecycleModel::Completion completion) {
            ++starts;
            if (outdated) {
                completion(std::unexpected(
                    kodosi::RuntimeFailure { .ffiResult = -1, .message = QStringLiteral("old"), .outdatedHost = outdated }));
            } else {
                completion(kodosi::RuntimeBridge::Result {});
            }
        },
        [](bool) {},
        [&](kodosi::StopPolicy policy, std::function<void(kodosi::HostStop)> completion) {
            QCOMPARE(policy, kodosi::StopPolicy::Force);
            stopping = std::move(completion);
        });

    model.beginInitialStart();
    QTRY_COMPARE(model.state(), State::Failed);
    QVERIFY(model.hostOutdated());
    QVERIFY(model.hostForeground());
    QVERIFY(model.errorText().contains(QStringLiteral("process 7")));
    model.restartHost();
    QVERIFY(!stopping);

    outdated->foreground = false;
    model.retry();
    QTRY_COMPARE(starts, 2);
    QCOMPARE(model.state(), State::Failed);
    QCOMPARE(model.hostSessions(), 2);
    model.restartHost();
    QCOMPARE(model.state(), State::Starting);
    QVERIFY(stopping);
    std::exchange(stopping, {})(kodosi::HostStop::Refused);
    QCOMPARE(model.state(), State::Failed);
    QVERIFY(!model.errorText().isEmpty());

    outdated.reset();
    model.restartHost();
    QVERIFY(stopping);
    stopping(kodosi::HostStop::Stopped);
    QCOMPARE(model.state(), State::Ready);
    QVERIFY(!model.hostOutdated());
    QCOMPARE(starts, 3);
}

void ApplicationLifecycleModelTest::anOutdatedHostThatComesBackIsRestartedOnlyOnce()
{
    using State = kodosi::ApplicationLifecycleModel::State;
    kodosi::RuntimeBridge runtime;
    const kodosi::OutdatedHost outdated { .foreground = false, .pid = 7, .terminals = 0 };
    auto starts = 0;
    auto stops = 0;
    kodosi::ApplicationLifecycleModel model(
        runtime,
        [&](kodosi::ApplicationLifecycleModel::Completion completion) {
            ++starts;
            completion(std::unexpected(
                kodosi::RuntimeFailure { .ffiResult = -1, .message = QStringLiteral("old"), .outdatedHost = outdated }));
        },
        [](bool) {},
        [&](kodosi::StopPolicy policy, std::function<void(kodosi::HostStop)> completion) {
            QCOMPARE(policy, kodosi::StopPolicy::IfEmpty);
            ++stops;
            completion(kodosi::HostStop::Stopped);
        });

    model.beginInitialStart();
    QTRY_COMPARE(starts, 2);
    QCOMPARE(model.state(), State::Failed);
    QVERIFY(model.hostOutdated());
    QCOMPARE(stops, 1);
}

void ApplicationLifecycleModelTest::aBusyOutdatedHostIsAskedOnceAndForcedOnlyOnRequest()
{
    using State = kodosi::ApplicationLifecycleModel::State;
    kodosi::RuntimeBridge runtime;
    std::vector<kodosi::StopPolicy> asked;
    kodosi::ApplicationLifecycleModel model(
        runtime,
        [&](kodosi::ApplicationLifecycleModel::Completion completion) {
            completion(std::unexpected(kodosi::RuntimeFailure { .ffiResult = -1, .message = QStringLiteral("old"),
                .outdatedHost = kodosi::OutdatedHost { .foreground = false, .pid = 7, .terminals = 0 } }));
        },
        [](bool) {},
        [&](kodosi::StopPolicy policy, std::function<void(kodosi::HostStop)> completion) {
            asked.push_back(policy);
            completion(kodosi::HostStop::Refused);
        });

    model.beginInitialStart();
    QTRY_COMPARE(model.state(), State::Failed);
    QVERIFY(asked == std::vector { kodosi::StopPolicy::IfEmpty });
    model.restartHost();
    QVERIFY(asked == (std::vector { kodosi::StopPolicy::IfEmpty, kodosi::StopPolicy::Force }));
}


QTEST_GUILESS_MAIN(ApplicationLifecycleModelTest)

#include "tst_application_lifecycle_model.moc"
