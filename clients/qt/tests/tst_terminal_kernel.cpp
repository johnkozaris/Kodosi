#include "SessionFixture.hpp"
#include "presentation/Link.hpp"
#include "terminal/GhosttyTerminalKernel.hpp"
#include "terminal/TerminalSurfaceController.hpp"
#include "terminal/TerminalView.hpp"

#include <QClipboard>
#include <QDir>
#include <QFile>
#include <QGuiApplication>
#include <QImage>
#include <QInputMethodEvent>
#include <QMimeData>
#include <QQuickWindow>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QThreadPool>
#include <QtTest/QTest>

#include <ghostty/vt.h>
#include <kodosi_runtime.h>

#include <memory>
#include <utility>

using namespace Qt::StringLiterals;
using kodosi::GhosttyTerminalKernel;

namespace {
/// A runtime that keeps what a terminal sends. `terminal` hears what the runtime says.
class Channel final : public kodosi::TerminalChannel {
public:
    QList<QJsonObject> commands;
    QList<QByteArray> input;
    std::shared_ptr<kodosi::TerminalSink> terminal;
    std::int32_t answer = KODOSI_FFI_OK;

    Sent sendFrame(const QString&, const QByteArray&) override { return {}; }
    Sent connectTerminal(const QString&, std::shared_ptr<kodosi::TerminalSink> sink) override
    {
        terminal = std::move(sink);
        return {};
    }
    void disconnectTerminal(std::uint64_t view) override
    {
        if (terminal && terminal->view == view)
            terminal.reset();
    }
    Sent sendTerminalInput(std::uint64_t view, QByteArrayView bytes) override
    {
        if (!terminal || terminal->view != view)
            return taken(KODOSI_FFI_STALE);
        input.append(bytes.toByteArray());
        return taken(answer);
    }
    [[nodiscard]] QStringList types() const
    {
        QStringList types;
        for (const auto& command : commands)
            types.append(command["type"_L1].toString());
        return types;
    }

protected:
    std::int32_t post(const QByteArray& command) override
    {
        commands.append(QJsonDocument::fromJson(command).object());
        return KODOSI_FFI_OK;
    }
};

QByteArray checkpoint(const QByteArray& output, std::uint16_t columns = 80, std::uint16_t rows = 24)
{
    GhosttyTerminal terminal = nullptr;
    QByteArray snapshot;
    if (ghostty_terminal_new(nullptr, &terminal, columns, rows) != GHOSTTY_SUCCESS)
        return snapshot;
    ghostty_terminal_vt_write(terminal, reinterpret_cast<const std::uint8_t*>(output.constData()), static_cast<std::size_t>(output.size()));
    std::size_t size = 0;
    ghostty_snapshot_encode_buf(terminal, nullptr, 0, &size);
    snapshot.resize(static_cast<qsizetype>(size));
    ghostty_snapshot_encode_buf(terminal, reinterpret_cast<std::uint8_t*>(snapshot.data()), size, &size);
    ghostty_terminal_free(terminal);
    return snapshot;
}

QString textOf(const GhosttyTerminalKernel::Result& frame)
{
    QString text;
    for (std::uint16_t row = 0; frame && row < (*frame)->rows; ++row) {
        for (std::uint16_t column = 0; column < (*frame)->columns; ++column) {
            if (const auto* cell = (*frame)->cell(column, row))
                text += cell->grapheme;
        }
    }
    return text;
}

struct Terminal {
    Channel channel;
    QQuickWindow window;
    QQuickItem place { window.contentItem() };
    kodosi::TerminalView view { &place };

    explicit Terminal(bool canType = true)
    {
        window.resize(800, 500);
        place.setSize(QSizeF(800, 500));
        view.setSize(place.size());
        view.setCanType(canType);
        window.show();
        attach(u"session"_s);
    }
    void attach(const QString& session)
    {
        QVERIFY(view.attach(channel, session, session + u"-run"_s));
        const auto screen = checkpoint("ready");
        QVERIFY(channel.terminal->restore({ .rows = 24, .columns = 80, .snapshot = screen }));
        channel.terminal->connected(KODOSI_FFI_OK);
        QCoreApplication::processEvents();
        QVERIFY(view.terminalReady());
    }
    void print(const QByteArray& output)
    {
        channel.terminal->data(output);
        QCoreApplication::processEvents();
    }
    void type(int key, const QString& text, Qt::KeyboardModifiers modifiers = {})
    {
        QKeyEvent press(QEvent::KeyPress, key, modifiers, text);
        QCoreApplication::sendEvent(&view, &press);
    }
    void write(const QString& text)
    {
        QInputMethodEvent commit;
        commit.setCommitString(text);
        QCoreApplication::sendEvent(&view, &commit);
    }
    void paste(const QString& text)
    {
        QGuiApplication::clipboard()->setText(text);
        view.pasteFromClipboard();
    }
    void focus()
    {
        window.show();
        window.requestActivate();
        view.forceActiveFocus();
        QTRY_VERIFY(window.isActive() && view.hasActiveFocus());
    }
};

}

class TerminalKernelTest final : public QObject {
    Q_OBJECT

private slots:
    void initTestCase() { qRegisterMetaType<kodosi::TerminalView*>(); }

    void aDamagedCheckpointLeavesTheTerminalAsItWas()
    {
        GhosttyTerminalKernel kernel;
        QCOMPARE(kernel.writeData("early").error().code, GhosttyTerminalKernel::Failure::Code::MissingCheckpoint);
        const auto install = [&](const QByteArray& snapshot) {
            return kernel.installCheckpoint({ .rows = 3, .columns = 20, .snapshot = snapshot });
        };
        QVERIFY(textOf(install(checkpoint("checkpoint", 20, 3))).contains(u"checkpoint"_s));
        QVERIFY(!install("damaged"));
        QVERIFY(kernel.writeData("+raw"));
        QVERIFY(textOf(kernel.latestFrame()).contains(u"checkpoint+raw"_s));
    }

    void aViewTakesWhatTheRuntimeSaysOfItsTerminal()
    {
        int woken = 0;
        kodosi::TerminalFeed feed({}, [&] { ++woken; });
        const auto screen = checkpoint("control", 12, 2);
        QVERIFY(feed.restore({ .rows = 2, .columns = 12, .snapshot = screen }));
        feed.control(R"({"type":"term.resize","rows":4,"cols":24,"cellWidthPixels":9,"cellHeightPixels":18,"atSequence":1})");
        feed.control(R"({"type":"term.resizeApplied","requestId":"first"})");
        feed.control(R"({"type":"term.resizeRejected","requestId":"second","reason":"no"})");
        feed.control(R"({"type":"term.closed","reason":"ended"})");
        const auto news = feed.take(true);
        QVERIFY(news.frame && news.frame->rows == 4 && news.frame->columns == 24);
        QCOMPARE(news.refusedSize, u"second"_s);
        QVERIFY(news.closed == u"ended"_s);
        QCOMPARE(woken, 1);
    }

    void aPersonWithoutControlChangesNothing()
    {
        Terminal t(false);
        t.focus();
        t.type(Qt::Key_A, u"a"_s);
        t.write(u"denied"_s);
        t.paste(u"denied"_s);
        t.view.setWidth(700);
        QCoreApplication::processEvents();
        QVERIFY(t.channel.input.isEmpty() && t.channel.commands.isEmpty() && !t.view.canType());
        t.view.setCanType(true);
        QCoreApplication::processEvents();
        QVERIFY(t.channel.types().contains(u"session.focus"_s) && t.channel.types().contains(u"session.resize"_s));
        t.type(Qt::Key_B, u"b"_s);
        t.view.setCanType(false);
        QCOMPARE(t.channel.types().last(), u"session.blur"_s);
        t.view.setCanType(true);
        t.type(Qt::Key_C, u"c"_s);
        QCOMPARE(t.channel.input, (QList<QByteArray> { "b", "c" }));
        const auto about = t.channel.commands.last();
        QCOMPARE(about["sessionId"_L1].toString(), u"session"_s);
        QCOMPARE(about["expectedRuntimeIncarnationId"_L1].toString(), u"session-run"_s);
        QCOMPARE(about["view"_L1].toInteger(), static_cast<qint64>(t.channel.terminal->view));
    }

    void nothingIsTypedIntoATerminalThatIsNotOnTheScreen()
    {
        Terminal t;
        t.focus();
        t.type(Qt::Key_B, u"b"_s);
        const auto tried = t.channel.input.size();
        const auto refuses = [&](const auto& hide) {
            hide(true);
            t.type(Qt::Key_C, u"c"_s);
            t.write(u"hidden"_s);
            const bool refused = t.channel.input.size() == tried;
            hide(false);
            return refused;
        };
        QVERIFY(refuses([&](bool hidden) { t.place.setVisible(!hidden); }));
        QVERIFY(refuses([&](bool hidden) { t.place.setEnabled(!hidden); }));
        QVERIFY(refuses([&](bool hidden) { t.window.setVisible(!hidden); }));
        t.focus();
        t.type(Qt::Key_D, u"d"_s);
        QCOMPARE(t.channel.input.size(), tried + 1);
        QCOMPARE(t.channel.input.last(), "d"_ba);
    }

    void aPasteCannotPressKeysByItself()
    {
        Terminal t;
        t.paste(u"echo "_s + QChar(0x03));
        t.print("\x1b[?2004h");
        t.paste(u"first\nsecond"_s);
        t.paste(u"end\x1b[201~rm"_s);
        QCOMPARE(t.channel.input.size(), 3);
        QCOMPARE(t.channel.input.at(0), "echo  "_ba);
        QCOMPARE(t.channel.input.at(1), "\x1b[200~first\nsecond\x1b[201~"_ba);
        QCOMPARE(t.channel.input.at(2).count("\x1b[201~"), 1);
        QSignalSpy errors(&t.view, &kodosi::TerminalView::operationError);
        t.channel.answer = KODOSI_FFI_PAYLOAD_TOO_LARGE;
        t.paste(u"too much"_s);
        QCOMPARE(errors.size(), 1);
    }

    void aPastedPictureStaysWithItsTerminalAndSaysNoPlace()
    {
        Terminal t;
        QSignalSpy pasted(&t.view, &kodosi::TerminalView::picturePasted);
        QFile photo(QStringLiteral(KODOSI_PICTURE_FIXTURES "/photo.jpg"));
        QVERIFY(photo.open(QIODevice::ReadOnly));
        auto* copied = new QMimeData;
        copied->setData(u"image/jpeg"_s, photo.readAll());
        QGuiApplication::clipboard()->setMimeData(copied);
        const auto paste = [&](const auto& meanwhile) {
            t.view.pasteFromClipboard();
            // The picture is ready, and what says so waits for this thread.
            QVERIFY(QThreadPool::globalInstance()->waitForDone());
            meanwhile();
            QCoreApplication::sendPostedEvents(QCoreApplication::instance(), QEvent::MetaCall);
        };
        paste([&] { t.attach(u"another"_s); });
        paste([&] {
            t.view.setCanType(false);
            t.view.setCanType(true);
        });
        QVERIFY(pasted.isEmpty());
        paste([] { });
        QCOMPARE(pasted.size(), 1);
        QFile sent(pasted.first().first().toString());
        QVERIFY(sent.open(QIODevice::ReadOnly) && !sent.readAll().contains("Exif"));
    }

    void aProgramReadsTheClipboardOnlyWhenThePersonLetsIt()
    {
        Terminal t;
        const auto ask = "\x1b]52;c;?\x07"_ba;
        const auto reply = "\x1b]52;c;"_ba + "host text"_ba.toBase64() + "\x07"_ba;
        QSignalSpy requests(&t.view, &kodosi::TerminalView::clipboardReadRequested);
        QGuiApplication::clipboard()->setText(u"host text"_s);
        t.print(ask);
        QVERIFY(requests.isEmpty() && t.channel.input.isEmpty());
        t.focus();
        t.print(ask);
        QCOMPARE(requests.size(), 1);
        QVERIFY(t.channel.input.isEmpty());
        t.view.answerClipboardRead(true);
        QCOMPARE(t.channel.input, QList<QByteArray> { reply });
        t.print(ask);
        t.view.answerClipboardRead(false);
        t.view.answerClipboardRead(true);
        QCOMPARE(t.channel.input.size(), 2);
        QVERIFY(!t.channel.input.last().contains("host text"_ba.toBase64()));
        t.view.setProperty("asksBeforeClipboardRead", false);
        t.print(ask);
        QCOMPARE(requests.size(), 2);
        QCOMPARE(t.channel.input.last(), reply);
    }

    void aLinkOpensOnlyWhatIsShownAndRunsNothing()
    {
        using Action = kodosi::LinkDecision::Action;
        QTemporaryDir folder;
        const QDir dir(QFileInfo(folder.path()).canonicalFilePath());
        const auto made = [&](const QString& name, const QByteArray& content) {
            QFile file(dir.filePath(name));
            return file.open(QIODevice::WriteOnly) && file.write(content) == content.size() ? file.fileName() : QString {};
        };
        const auto decide = [](const QString& path) { return kodosi::decideLink(QUrl::fromLocalFile(path).toString()); };
        QCOMPARE(decide(made(u"notes.txt"_s, "notes")).action, Action::Open);
        QCOMPARE(decide(made(u"setup.desktop"_s, "[Desktop Entry]\nExec=true\n")).action, Action::Refuse);
#ifndef Q_OS_WIN
        const auto script = made(u"build"_s, "#!/bin/sh\necho hi\n");
        QVERIFY(QFile::setPermissions(script, QFileDevice::ReadOwner | QFileDevice::ExeOwner));
        QVERIFY(QFile::link(script, dir.filePath(u"readme.txt"_s)));
        const auto disguised = decide(dir.filePath(u"readme.txt"_s));
        QCOMPARE(disguised.action, Action::Refuse);
        QCOMPARE(disguised.shown, script);
#endif
        Terminal t;
        QSignalSpy followed(&t.view, &kodosi::TerminalView::linkActivated);
        t.channel.terminal->data("\r\x1b[2K\x1b]8;;https://example.com/not-visible\x1b\\link\x1b]8;;\x1b\\");
        const auto cell = t.view.terminalCellSize() * t.view.viewportScale();
        const QPointF point(cell.width() / 2, cell.height() / 2);
        for (const auto kind : { QEvent::MouseButtonPress, QEvent::MouseButtonRelease }) {
            QMouseEvent click(kind, point, point, Qt::LeftButton, Qt::LeftButton, Qt::ControlModifier);
            QCoreApplication::sendEvent(&t.view, &click);
        }
        QCoreApplication::processEvents();
        QVERIFY(followed.isEmpty());
    }

    void aViewLetsGoOfASessionThatWasReplaced()
    {
        kodosi::RuntimeBridge runtime;
        kodosi::SessionCatalogModel sessions(runtime);
        kodosi::TerminalSurfaceController controller(runtime, sessions);
        kodosi::TerminalView view;
        QSignalSpy lost(&controller, &kodosi::TerminalSurfaceController::attachmentLost);
        const auto list = [&](const QJsonArray& listed) {
            runtime.receive({ { u"type"_s, u"sessions.snapshot"_s }, { u"accountEpoch"_s, 0 }, { u"sessions"_s, listed } });
        };
        list({ test::session(1) });
        controller.bind(&view, test::id(1));
        QVERIFY(lost.isEmpty());
        list({ test::session(2) });
        QCOMPARE(lost.size(), 1);
        QCOMPARE(lost.first().at(1).toString(), test::id(1));
        QVERIFY(!view.terminalReady());
    }
};

QTEST_MAIN(TerminalKernelTest)
#include "tst_terminal_kernel.moc"
