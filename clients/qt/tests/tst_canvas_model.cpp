#include "SessionFixture.hpp"
#include "canvas/BrowserSurface.hpp"
#include "canvas/ScreenVideo.hpp"
#include "presentation/Link.hpp"
#include "presentation/canvas/CanvasDocuments.hpp"
#include "presentation/canvas/CanvasFiles.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/settings/BrowserSettingsModel.hpp"

#include <kodosi_runtime.h>

#include <QSignalSpy>
#include <QtTest/QTest>

#include <algorithm>
#include <memory>
#include <utility>

#ifdef Q_OS_LINUX
#include <QScopeGuard>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>
#endif

using namespace Qt::StringLiterals;

namespace {
const auto plan = u"/work/plan.html"_s;

class Commands final : public test::Commands {
public:
    /// Answers the newest open pipe, and gives its connection.
    QString answerOpen()
    {
        const auto open = last(u"document.open"_s);
        const auto connection = open["pipe"_L1].toString();
        answer(open);
        say(u"document.opened"_s, { { u"pipe"_s, connection } });
        return connection;
    }
    void frame(const QString& connection, int sequence, bool more, const QByteArray& data)
    {
        say(u"document.frame"_s, { { u"pipe"_s, connection }, { u"sequence"_s, sequence }, { u"more"_s, more },
                                     { u"data"_s, QString::fromLatin1(data.toBase64()) } });
    }
    /// The last message of a type that the app wrote into a pipe.
    QJsonObject told(const QString& type) const
    {
        QJsonObject newest;
        QString letters;
        for (const auto& value : of(u"document.send"_s)) {
            letters += value["data"_L1].toString();
            if (value["more"_L1].toBool())
                continue;
            const auto message = QJsonDocument::fromJson(QByteArray::fromBase64(std::exchange(letters, {}).toLatin1()).mid(1)).object();
            if (message["type"_L1] == type)
                newest = message;
        }
        return newest;
    }
};

struct Fixture {
    Commands commands;
    kodosi::SessionCatalogModel sessions { commands };
    kodosi::Links links;
    kodosi::CanvasModel canvas { commands, sessions, links };
    kodosi::CanvasFiles files { commands, sessions };
    kodosi::CanvasDocuments documents { commands, commands, sessions };

    void show(int revision)
    {
        commands.list({ test::session(1, false,
            { { u"canvas"_s, QJsonObject { { u"items"_s, QJsonArray { QJsonObject { { u"key"_s, plan }, { u"name"_s, u"plan.html"_s },
                                               { u"kind"_s, u"page"_s }, { u"revision"_s, revision }, { u"changed"_s, 3 } } } } } } }) });
    }
    void answerPart(const QString& key, int revision, qsizetype offset, qsizetype total, const QByteArray& data)
    {
        commands.answer(commands.last(u"canvas.request"_s),
            { { u"answer"_s, QJsonObject { { u"answer"_s, u"part"_s }, { u"key"_s, key }, { u"name"_s, u"plan.html"_s },
                                 { u"kind"_s, u"page"_s }, { u"revision"_s, revision }, { u"offset"_s, offset }, { u"total"_s, total },
                                 { u"data"_s, QString::fromLatin1(data.toBase64()) } } } });
    }
};

class Decoder final : public kodosi::VideoSink {
public:
    bool take(const Frame&) noexcept override { return true; }
    void detail(QByteArrayView) noexcept override { }
    void hand(QByteArrayView) noexcept override { }
    void stale(bool) noexcept override { }
    void sound(std::uint32_t, std::span<const std::int16_t>) noexcept override { }
};
}

class CanvasModelTest final : public QObject {
    Q_OBJECT
private slots:
#ifdef Q_OS_LINUX
    void aBrowserSurfaceOpensOnlyAtItsRevisionAndEveryMissedPaintReadsItWhole()
    {
        const int fd = memfd_create("browser-test", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        QVERIFY(fd >= 0);
        const auto cleanup = qScopeGuard([fd] { close(fd); });
        quint32 data[] = { 0x3347424b, 0x00040001, 19, 2, 0x40000, 0x30002,
            0xff111111, 0xff222222, 0xff333333, 0xff444444, 0xff111111, 0xff222222, 0xff555555, 0xff444444 };
        const auto paint = [&] { return pwrite(fd, data, sizeof(data), 0) == static_cast<ssize_t>(sizeof(data)); };
        QVERIFY(paint());
        QCOMPARE(fcntl(fd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL), 0);
        QVERIFY(!kodosi::BrowserSurface::open(getpid(), fd, 18));
        auto surface = kodosi::BrowserSurface::open(getpid(), fd, 19);
        QVERIFY(surface);
        QImage image;
        QCOMPARE(surface->read(image), QRect(0, 0, 1, 4));
        QVERIFY(surface->read(image).isEmpty());
        data[3] = 3;
        QVERIFY(paint());
        QCOMPARE(surface->read(image), QRect(0, 2, 1, 1));
        QCOMPARE(image.pixel(0, 2), QRgb(0xff555555));
        data[3] = 5;
        data[10] = 0xff667788;
        QVERIFY(paint());
        QCOMPARE(surface->read(image), QRect(0, 0, 1, 4));
        QCOMPARE(image.pixel(0, 0), QRgb(0xff667788));
    }
#endif

    void aPageGetsTheFilesOfItsOwnQuestionInTheirOrderOrNone()
    {
        Fixture f;
        QSignalSpy given(&f.canvas, &kodosi::CanvasModel::filesGiven);
        const auto a = QUrl::fromLocalFile(u"/tmp/a.txt"_s);
        const auto b = QUrl::fromLocalFile(u"/tmp/b.txt"_s);
        const auto finish = [&](qsizetype i, const QString& key) {
            f.commands.answer(f.commands.values.at(i), { { u"answer"_s, QJsonObject { { u"key"_s, key } } } });
        };
        f.canvas.giveFiles(test::id(1), u"first"_s, { a, b });
        f.canvas.giveFiles(test::id(1), u"next"_s, { b });
        finish(1, u"two"_s);
        finish(2, u"other"_s);
        finish(0, u"one"_s);
        f.canvas.giveFiles(test::id(1), u"last"_s, { a, b });
        finish(3, u"ok"_s);
        f.commands.refuse(f.commands.values.at(4), u"Too large"_s);
        QCOMPARE(given.size(), 3);
        QCOMPARE(given.at(0).at(1).toString(), u"next"_s);
        QCOMPARE(given.at(0).at(2).toStringList(), QStringList { u"other"_s });
        QCOMPARE(given.at(1).at(1).toString(), u"first"_s);
        QCOMPARE(given.at(1).at(2).toStringList(), (QStringList { u"one"_s, u"two"_s }));
        QVERIFY(given.at(2).at(2).toStringList().isEmpty());
    }

    void signInsAreCopiedForASiteOrAfterAnExplicitChoiceOfAllSites()
    {
        Commands commands;
        kodosi::BrowserSettingsModel model(commands);
        const auto copy = u"browser.copy"_s;
        model.copySignIns(u"Firefox"_s, u"  "_s, false);
        QCOMPARE(commands.count(copy), 0);
        model.copySignIns(u"Firefox"_s, u"example.com"_s, false);
        QCOMPARE(commands.last(copy)["scope"_L1]["site"_L1].toString(), u"example.com"_s);
        commands.answer(commands.last(copy));
        model.copySignIns(u"Firefox"_s, {}, true);
        QCOMPARE(commands.last(copy)["scope"_L1].toString(), u"all"_s);
    }

    void aFileIsReadInPartsOfOneRevision()
    {
        Fixture f;
        QSignalSpy loaded(&f.files, &kodosi::CanvasFiles::loaded);
        f.show(1);
        QVERIFY(!f.files.load(test::id(1), plan));
        f.commands.answer(f.commands.values.last(),
            { { u"answer"_s, QJsonObject { { u"answer"_s, u"stale"_s }, { u"key"_s, plan }, { u"revision"_s, 2 } } } });
        QCOMPARE(f.commands.values.last()["request"_L1]["revision"_L1].toInt(), 2);
        f.answerPart(plan, 2, 0, 9, "<p>Pl");
        QCOMPARE(f.commands.values.last()["request"_L1]["offset"_L1].toInt(), 5);
        f.answerPart(plan, 2, 5, 9, "an</");
        QCOMPARE(loaded.size(), 1);
        const auto page = f.files.published(QUrl(f.files.pageAddress(test::id(1), plan)));
        QCOMPARE(page.value_or(std::pair<QByteArray, QByteArray> {}).second, "<p>Plan</"_ba);

        for (const auto& [key, revision, total] : { std::tuple { u"/work/other.html"_s, 3, 4 }, { plan, 4, 4 }, { plan, 3, 5 } }) {
            Fixture other;
            QSignalSpy failed(&other.files, &kodosi::CanvasFiles::failed);
            other.show(3);
            QVERIFY(!other.files.load(test::id(1), plan));
            other.answerPart(plan, 3, 0, 4, "ab");
            other.answerPart(key, revision, 2, total, "cd");
            QCOMPARE(failed.size(), 1);
            QVERIFY(other.files.pageAddress(test::id(1), plan).isEmpty());
        }
    }

    void aLinkOnTheCanvasOfAnotherComputerOpensNoAddressOfThatComputerHere()
    {
        Fixture f;
        f.commands.list({ test::session(1, true, { { u"hostLabel"_s, u"studio"_s } }) });
        QSignalSpy refused(&f.links, &kodosi::Links::refused);
        QSignalSpy asked(&f.links, &kodosi::Links::asked);
        for (const auto& address : { u"http://localhost:3000/"_s, u"file:///home/ana/plan.md"_s }) {
            f.canvas.follow(test::id(1), QUrl(address));
            QVERIFY(refused.takeFirst().at(1).toString().contains(u"studio"_s));
        }
        f.canvas.follow(test::id(1), QUrl(u"vscode://file/home/ana/main.rs"_s));
        QCOMPARE(asked.size(), 1);
        QVERIFY(f.commands.values.isEmpty());
    }

    void aDocumentGetsWholeFramesOfItsNewestConnectionOnly()
    {
        Fixture f;
        QSignalSpy received(&f.documents, &kodosi::CanvasDocuments::received);
        QSignalSpy closed(&f.documents, &kodosi::CanvasDocuments::closed);
        const auto pipe = f.documents.open(test::id(1), u"/work/plan.docx"_s);
        const auto opening = f.commands.last(u"document.open"_s);
        const auto first = f.commands.answerOpen();
        f.commands.frame(first, 0, true, "Hel");
        QVERIFY(received.isEmpty());
        f.commands.frame(first, 1, false, "lo");
        QCOMPARE(received.takeFirst().at(1).toString(), QString::fromLatin1("Hello"_ba.toBase64()));

        f.commands.frame(first, 3, false, "after a gap");
        QCOMPARE(f.commands.values.at(f.commands.values.size() - 2)["type"_L1].toString(), u"document.close"_s);
        const auto second = f.commands.answerOpen();
        f.commands.frame(first, 0, false, "late");
        f.commands.say(u"document.closed"_s, { { u"pipe"_s, first } });
        f.documents.renewPipes();
        f.commands.refuse(opening, u"Gone"_s);
        f.commands.lose(u"Unknown"_s);
        const auto third = f.commands.answerOpen();
        f.commands.frame(second, 0, false, "late");
        QVERIFY(received.isEmpty() && closed.isEmpty());
        f.commands.frame(third, 0, false, "again");
        QCOMPARE(received.takeFirst().at(1).toString(), QString::fromLatin1("again"_ba.toBase64()));

        f.documents.send(pipe, QString(600 * 1024, u'A'));
        const auto parts = f.commands.of(u"document.send"_s);
        QCOMPARE(parts.size(), 2);
        QVERIFY(parts[0]["more"_L1].toBool() && !parts[1]["more"_L1].toBool());
        QCOMPARE(parts[0]["data"_L1].toString().size() % 4, 0);
    }

    void aDecoderIsWatchedOnTheConnectionThatTheRuntimeOpened()
    {
        Fixture f;
        const auto decoder = std::make_shared<Decoder>();
        const auto pipe = f.documents.openVideo(test::id(1), u"screen"_s, decoder);
        const auto opening = f.commands.last(u"document.open"_s);
        f.documents.renew(pipe);
        f.commands.answer(opening);
        QVERIFY(f.commands.watched.isEmpty());
        const auto connection = f.commands.answerOpen();
        QVERIFY(f.commands.watched.value(connection) == decoder);
        f.commands.code = KODOSI_FFI_BUSY;
        f.documents.sendVideo(pipe, "move", true);
        f.commands.code = KODOSI_FFI_OK;
        f.documents.sendVideo(pipe, "release", false);
        QCOMPARE(f.commands.last(u"document.send"_s)["pipe"_L1].toString(), connection);
        f.documents.close(pipe);
        QVERIFY(f.commands.watched.isEmpty());
    }

    void aScreenIsWatchedWhileItIsSharedAndControlledOnlyWithControl()
    {
        Fixture f;
        kodosi::ScreenVideo video;
        video.setSize(QSizeF(800, 500));
        video.setDocuments(&f.documents);
        video.setSessionId(test::id(1));
        video.setActive(true);
        const auto pipe = f.commands.answerOpen();
        f.commands.watched.value(pipe)->hand(
            QJsonDocument(QJsonObject { { u"source"_s, QJsonObject { { u"kind"_s, u"display"_s }, { u"id"_s, 1 } } }, { u"width"_s, 1600 },
                              { u"height"_s, 1000 }, { u"control"_s, false },
                              { u"access"_s, QJsonObject { { u"screen"_s, true }, { u"input"_s, true } } } })
                .toJson());
        QTRY_VERIFY(!video.property("source").toMap().isEmpty());
        video.pointer(u"press"_s, 600, 120, Qt::LeftButton, 0);
        video.key(Qt::Key_A, u"a"_s, 0, true);
        QVERIFY(f.commands.told(u"input"_s).isEmpty());

        video.setShared(false);
        QVERIFY(f.commands.watched.isEmpty());
        QCOMPARE(f.commands.values.last()["type"_L1].toString(), u"document.close"_s);
        const auto opens = f.commands.count(u"document.open"_s);
        video.setActive(false);
        video.setActive(true);
        video.retry();
        QCOMPARE(f.commands.count(u"document.open"_s), opens);
        video.setShared(true);
        QCOMPARE(f.commands.count(u"document.open"_s), opens + 1);
    }

    void aPointerOfAnotherComputerNeverMakesAPictureWithoutBounds()
    {
        for (const qreal said : { qQNaN(), qInf(), -qInf(), -1.0, 0.0, 0.25, 1e300 }) {
            const auto cursor = kodosi::cursorPicture(QSizeF(said, said), QPointF(said, said), said);
            QVERIFY2(cursor.scale >= 1 && cursor.scale <= 4, qPrintable(QString::number(said)));
            const auto shown = cursor.pixels / cursor.scale;
            QVERIFY(shown.width() >= 1 && shown.width() <= 256 && shown.height() >= 1 && shown.height() <= 256);
            QVERIFY(QRect(QPoint(), shown).contains(cursor.hotspot));
        }
    }
};

QTEST_MAIN(CanvasModelTest)
#include "tst_canvas_model.moc"
