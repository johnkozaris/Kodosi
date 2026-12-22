#include "app/ApplicationLifecycleModel.hpp"

#include <QTest>

#include <optional>
#include <utility>
#include <vector>

using namespace Qt::StringLiterals;
using kodosi::HostStop;
using kodosi::StopPolicy;
using State = kodosi::ApplicationLifecycleModel::State;

namespace {
struct Fixture {
    kodosi::RuntimeBridge runtime;
    /// What the start meets.
    std::optional<kodosi::OutdatedHost> outdated;
    std::vector<StopPolicy> asked;
    std::function<void(HostStop)> stopped;
    kodosi::ApplicationLifecycleModel model { runtime,
        [this](kodosi::ApplicationLifecycleModel::Completion completion) {
            if (outdated)
                completion(std::unexpected(kodosi::StartFailure { .message = u"old"_s, .outdatedHost = outdated }));
            else
                completion({});
        },
        [](bool) { QFAIL("no host was to stop"); },
        [this](StopPolicy policy, std::function<void(HostStop)> completion) {
            asked.push_back(policy);
            stopped = std::move(completion);
        } };

    void answer(HostStop result) { std::exchange(stopped, {})(result); }
};
}

class ApplicationLifecycleModelTest final : public QObject {
    Q_OBJECT

private slots:
    void anEarlierHostWithWorkStopsOnlyWhenThePersonAsksForIt()
    {
        Fixture f;
        f.outdated = kodosi::OutdatedHost { .foreground = true, .pid = 7, .terminals = 2 };
        f.model.beginInitialStart();
        QTRY_COMPARE(f.model.state(), State::Failed);
        f.model.restartHost();
        QVERIFY(f.asked.empty());

        f.outdated->foreground = false;
        f.model.retry();
        QTRY_VERIFY(f.model.state() == State::Failed && !f.model.hostForeground());
        QVERIFY(f.asked.empty());
        f.model.restartHost();
        QVERIFY(f.asked == std::vector { StopPolicy::Force });
        f.answer(HostStop::Refused);
        QCOMPARE(f.model.state(), State::Failed);

        // One without sessions stops by itself, once. When it refuses, it still does something for the person.
        Fixture idle;
        idle.outdated = kodosi::OutdatedHost { .foreground = false, .pid = 7, .terminals = 0 };
        idle.model.beginInitialStart();
        QTRY_VERIFY(idle.stopped);
        idle.answer(HostStop::Refused);
        QCOMPARE(idle.model.state(), State::Failed);
        QVERIFY(idle.asked == std::vector { StopPolicy::IfEmpty });
        idle.model.restartHost();
        QVERIFY(idle.asked == (std::vector { StopPolicy::IfEmpty, StopPolicy::Force }));
    }

    void anUpdateRestartsTheAppOnlyWhenNothingStopsAndNobodyIsHere()
    {
        Fixture f;
        bool quiet = false;
        f.model.setQuietRestartCheck([&] { return quiet; });
        f.model.beginInitialStart();
        QTRY_COMPARE(f.model.state(), State::Ready);
        const auto hear = [&](bool restful, int stops) {
            f.runtime.receive({ { u"type"_s, u"system.restart"_s }, { u"accountEpoch"_s, 0 }, { u"quiet"_s, restful }, { u"stops"_s, stops } });
        };
        f.model.setUpdateInstalled(true);
        hear(true, 0);
        quiet = true;
        hear(true, 1);
        hear(false, 0);
        f.model.setUpdatesAutomatically(false);
        hear(true, 0);
        QVERIFY(f.asked.empty() && !f.model.restartRequested());
        f.model.setUpdatesAutomatically(true);
        QVERIFY(f.asked == std::vector { StopPolicy::QuietUpdate });
        f.answer(HostStop::Refused);
        QVERIFY(!f.model.restartRequested());
        hear(true, 0);
        f.answer(HostStop::Stopped);
        QVERIFY(f.model.restartsQuietly());
        f.model.stop();
    }
};

QTEST_GUILESS_MAIN(ApplicationLifecycleModelTest)
#include "tst_application_lifecycle_model.moc"
