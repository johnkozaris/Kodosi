#include "RuntimeApiFixture.hpp"
#include "SessionFixture.hpp"

#include <QSignalSpy>
#include <QtTest/QTest>

#include <memory>
#include <optional>
#include <thread>

using namespace Qt::StringLiterals;

namespace {
bool started(kodosi::RuntimeBridge& bridge)
{
    bool running = false;
    bridge.startAsync([&](auto result) { running = result.has_value(); });
    return QTest::qWaitFor([&] { return running; });
}

void say(const QString& type, const QString& user, int epoch, const QJsonObject& more = {})
{
    runtime_fixture::sendEvent(QJsonDocument(test::with({ { u"type"_s, type }, { u"accountUserId"_s, user }, { u"accountEpoch"_s, epoch } }, more))
                                   .toJson(QJsonDocument::Compact));
}

QJsonObject lastCommand()
{
    return QJsonDocument::fromJson(runtime_fixture::lastCommand).object();
}

class Decoder final : public kodosi::VideoSink {
public:
    bool take(const Frame& frame) noexcept override
    {
        const auto part = frame.region.value_or(QRectF {});
        heard.append(u"%1 %2 %3 %4x%5"_s.arg(frame.codec == KODOSI_VIDEO_HEVC ? u"hevc"_s : u"h264"_s, frame.key ? u"key"_s : u"delta"_s,
            QString::fromLatin1(frame.data.toByteArray())).arg(part.width()).arg(part.height()));
        return takes;
    }
    void hand(QByteArrayView message) noexcept override { heard.append(QString::fromUtf8(message.toByteArray())); }
    void detail(const Patch& patch) noexcept override
    {
        const auto places = [](const QList<QRect>& all) {
            QStringList words;
            for (const auto& place : all)
                words.append(u"%1,%2 %3x%4"_s.arg(place.x()).arg(place.y()).arg(place.width()).arg(place.height()));
            return words.join(u" + "_s);
        };
        const auto kind = patch.kind == Patch::Kind::Exact ? u"exact"_s : patch.kind == Patch::Kind::Clear ? u"clear"_s : u"reset"_s;
        heard.append(u"%1 in %2x%3: %4 / %5 %6"_s.arg(kind).arg(patch.size.width()).arg(patch.size.height())
                .arg(places({ patch.area }), places(patch.places), QString::fromLatin1(patch.png.toByteArray())));
    }
    void stale(bool stale) noexcept override { heard.append(stale ? u"stale"_s : u"newest"_s); }
    void sound(std::uint32_t stream, std::span<const std::int16_t> samples) noexcept override
    {
        heard.append(u"sound %1 %2 %3"_s.arg(stream).arg(samples.front()).arg(samples.back()));
    }

    QStringList heard;
    bool takes = true;
};

class CheckpointSink final : public kodosi::TerminalEventSink {
public:
    void receiveData(kodosi::TerminalData) noexcept override { }
    void receiveControl(kodosi::TerminalControl) noexcept override { }
    void receiveConnectResult(kodosi::TerminalConnectResult) noexcept override { }
    bool installCheckpoint(kodosi::TerminalCheckpoint checkpoint) noexcept override
    {
        installed = checkpoint.snapshot.size();
        return true;
    }
    qsizetype installed = 0;
};
}

class RuntimeBridgeTest final : public QObject {
    Q_OBJECT
private slots:
    void init()
    {
        runtime_fixture::reset();
        runtime_fixture::allowStart = true;
    }

    void anAccountHearsAsksAndGetsAnswersOnlyForItself()
    {
        const auto ana = test::id(1);
        const auto ben = test::id(2);
        kodosi::RuntimeBridge bridge;
        QStringList heard;
        bridge.hear("sessions.snapshot"_L1, this, [&](const QJsonObject& event) { heard.append(event["name"_L1].toString()); });
        QStringList answers;
        const auto ask = [&](const QString& name) {
            bridge.ask("session.list"_L1, {}, this, [&answers, name](const kodosi::CommandSink::Answer& answer) {
                answers.append(name + (answer ? u" done"_s : u" "_s + answer.error().cause));
            });
            return lastCommand();
        };
        const auto answer = [](const QJsonObject& command, const QString& user, int epoch) {
            say(u"command.done"_s, user, epoch, { { u"requestId"_s, command["requestId"_L1] } });
        };
        QVERIFY(started(bridge));
        say(u"account.state"_s, ana, 1);
        QTRY_COMPARE(bridge.account().userId, ana);
        say(u"sessions.snapshot"_s, ana, 1, { { u"name"_s, u"mine"_s } });
        say(u"sessions.snapshot"_s, ana, 0, { { u"name"_s, u"earlier"_s } });
        say(u"sessions.snapshot"_s, ben, 1, { { u"name"_s, u"another"_s } });
        say(u"sessions.snapshot"_s, ben, 2, { { u"name"_s, u"next"_s } });
        const auto first = ask(u"first"_s);
        QCOMPARE(first["accountUserId"_L1].toString(), ana);
        QCOMPARE(first["accountEpoch"_L1].toInt(), 1);
        answer(first, ana, 1);
        answer(first, ana, 1);
        const auto second = ask(u"second"_s);
        say(u"account.state"_s, ben, 2);
        answer(second, ben, 2);
        QTRY_COMPARE(bridge.account().userId, ben);
        QCoreApplication::processEvents();
        const auto third = ask(u"third"_s);
        QCOMPARE(third["accountUserId"_L1].toString(), ben);
        say(u"command.done"_s, ben, 2, { { u"requestId"_s, third["requestId"_L1] } });
        bridge.stop();
        QCoreApplication::processEvents();
        QVERIFY(!bridge.send("session.list"_L1));
        QCOMPARE(heard, QStringList { u"mine"_s });
        QCOMPARE(answers, (QStringList { u"first done"_s, u"second ended"_s, u"third ended"_s }));
    }

    void aFullQueueEndsTheOpenQuestionsAndAsksForTheStateAgain()
    {
        kodosi::RuntimeBridge bridge;
        QStringList heard;
        bridge.hear("sessions.snapshot"_L1, this,
            [&](const QJsonObject& event) { heard.append(QString::number(event["number"_L1].toInt())); });
        QVERIFY(started(bridge));
        bridge.ask("session.list"_L1, {}, this, [&](const kodosi::CommandSink::Answer& answer) { heard.append(answer.error().cause); });
        QTest::ignoreMessage(QtWarningMsg, QRegularExpression(u"dropped 4097 of them"_s));
        for (int number = 0; number < 4099; ++number)
            say(u"sessions.snapshot"_s, {}, 0, { { u"number"_s, number } });
        QTRY_COMPARE(heard.size(), 3);
        QCOMPARE(heard, (QStringList { u"lost"_s, u"4097"_s, u"4098"_s }));
        QCOMPARE(lastCommand()["type"_L1].toString(), u"app.resync"_s);
    }

    void aDecoderGetsWhatTheRuntimeSaysOfItsPipeUntilItIsUnwatched()
    {
        kodosi::RuntimeBridge bridge;
        QVERIFY(started(bridge));
        const auto pipe = test::id(9);
        const auto id = pipe.toUtf8();
        const auto other = test::id(8).toUtf8();
        const auto decoder = std::make_shared<Decoder>();
        bridge.watch(pipe, decoder);
        QCOMPARE(runtime_fixture::videoCalls, QStringList { u"watch "_s + pipe });
        const QByteArray picture("picture");
        const QByteArray state(R"({"width":800})");
        const QByteArray png("pixels");
        const kodosi_video_place_t parts[] { { .x = 0, .y = 8, .width = 40, .height = 12 }, { .x = 28, .y = 0, .width = 12, .height = 8 } };
        const kodosi_video_detail_t detail { .kind = KODOSI_DETAIL_EXACT, .width = 800, .height = 600,
            .area = { .x = 4, .y = 8, .width = 40, .height = 20 }, .places = parts, .place_count = 2,
            .png = reinterpret_cast<const std::uint8_t*>(png.constData()), .length = static_cast<std::uintptr_t>(png.size()) };
        const std::int16_t stereo[] { -12, 91 };
        const kodosi_video_region_t part { .x = 1, .y = 2, .width = 3, .height = 4 };
        const auto frame = [&picture](std::uint8_t kind, const kodosi_video_region_t* region) {
            return kodosi_video_frame_t { .codec = KODOSI_VIDEO_HEVC, .kind = kind, .width = 800, .height = 600,
                .region = region, .data = reinterpret_cast<const std::uint8_t*>(picture.constData()),
                .length = static_cast<std::uintptr_t>(picture.size()) };
        };
        const auto key = frame(KODOSI_VIDEO_KEY, &part);
        const auto delta = frame(KODOSI_VIDEO_DELTA, nullptr);
        const auto& callbacks = runtime_fixture::callbacks;
        auto* userdata = runtime_fixture::userdata;
        QList<std::int32_t> answers;
        // The runtime waits for the decoder, and the window can wait for the runtime.
        std::thread runtime([&] {
            callbacks.on_video_detail(id.constData(), &detail, userdata);
            answers.append(callbacks.on_video_frame(id.constData(), &key, userdata));
            callbacks.on_video_message(id.constData(), reinterpret_cast<const std::uint8_t*>(state.constData()),
                static_cast<std::uintptr_t>(state.size()), userdata);
            decoder->takes = false;
            answers.append(callbacks.on_video_frame(id.constData(), &delta, userdata));
            answers.append(callbacks.on_video_frame(other.constData(), &delta, userdata));
            callbacks.on_video_sound(id.constData(), 7, stereo, 2, userdata);
            callbacks.on_video_stale(id.constData(), true, userdata);
        });
        runtime.join();
        QCOMPARE(answers, (QList<std::int32_t> { KODOSI_VIDEO_TAKEN, KODOSI_VIDEO_FAILED, KODOSI_VIDEO_TAKEN }));
        QCOMPARE(decoder->heard,
            (QStringList { u"exact in 800x600: 4,8 40x20 / 0,8 40x12 + 28,0 12x8 pixels"_s, u"hevc key picture 3x4"_s, QString::fromLatin1(state), u"hevc delta picture 0x0"_s, u"sound 7 -12 91"_s,
                u"stale"_s }));
        bridge.unwatch(pipe);
        QCOMPARE(runtime_fixture::videoCalls.last(), u"unwatch "_s + pipe);
        QCOMPARE(callbacks.on_video_frame(id.constData(), &key, userdata), KODOSI_VIDEO_TAKEN);
        QCOMPARE(decoder->heard.size(), 6);
    }

    void aStartThatAnOutdatedHostRefusesSaysWhatStillRuns()
    {
        runtime_fixture::allowStart = false;
        runtime_fixture::startFailure = kodosi_start_failure_t { .code = KODOSI_START_HOST_OUTDATED,
            .host_kind = KODOSI_HOST_KIND_BACKGROUND, .host_pid = 42, .host_terminals = 3, .message = "Kodosi was updated." };
        kodosi::RuntimeBridge bridge;
        std::optional<kodosi::RuntimeBridge::Started> result;
        bridge.startAsync([&](auto value) { result = std::move(value); });
        QTRY_VERIFY(result);
        QVERIFY(!*result && result->error().outdatedHost);
        QCOMPARE(result->error().message, u"Kodosi was updated."_s);
        QVERIFY(!result->error().outdatedHost->foreground);
        QCOMPARE(result->error().outdatedHost->terminals, 3u);
    }

    void quittingLeavesAHostThatSomeoneRunsInATerminal()
    {
        for (const auto& [host, stops] : { std::pair { u"background"_s, 1 }, std::pair { u"foreground"_s, 0 } }) {
            runtime_fixture::hostStops = 0;
            kodosi::RuntimeBridge bridge;
            QVERIFY(started(bridge));
            say(u"system.ready"_s, {}, 0, { { u"host"_s, host } });
            QTRY_COMPARE(bridge.hostForeground(), stops == 0);
            bridge.quit(false);
            QCOMPARE(runtime_fixture::hostStops, stops);
        }
    }

    void aCheckpointIsTakenUpToTheLimitOfASnapshot()
    {
        CheckpointSink sink;
        kodosi::RuntimeBridge bridge(sink);
        QVERIFY(started(bridge));
        const QByteArray snapshot(9 * 1024 * 1024, 'x');
        const auto send = [&](std::uintptr_t length) {
            return runtime_fixture::callbacks.on_terminal_checkpoint("session", "view", 1, 0, 24, 80, false,
                reinterpret_cast<const uint8_t*>(snapshot.constData()), length, runtime_fixture::userdata);
        };
        QCOMPARE(send(static_cast<std::uintptr_t>(snapshot.size())), KODOSI_FFI_OK);
        QCOMPARE(send(std::uintptr_t { KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES } + 1), KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED);
        QCOMPARE(sink.installed, snapshot.size());
    }
};
QTEST_GUILESS_MAIN(RuntimeBridgeTest)
#include "tst_runtime_bridge.moc"
