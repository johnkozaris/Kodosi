#include "presentation/TerminalTypeAhead.hpp"

#include <QKeyEvent>
#include <QTest>
#include <QWindow>

namespace {

class KeyWindow final : public QWindow {
public:
    QString typed;
    int released = 0;
    QObject* focus = this;
    QObject* focusObject() const override { return focus; }

protected:
    void keyPressEvent(QKeyEvent* event) override { typed += event->text(); }
    void keyReleaseEvent(QKeyEvent*) override { ++released; }
};

void type(QWindow* window, const QByteArray& text)
{
    for (const char key : text)
        QTest::keyClick(window, key);
}

}

class TerminalTypeAheadTests final : public QObject {
    Q_OBJECT

private slots:
    void theKeysWaitForTheNewTerminalAndKeepTheirOrder()
    {
        KeyWindow window;
        kodosi::TerminalTypeAhead typeAhead;
        typeAhead.hold(&window, QStringLiteral("request"));
        type(&window, "ls");
        QVERIFY(window.typed.isEmpty());
        typeAhead.expect(QStringLiteral("other"), QStringLiteral("old"));
        typeAhead.deliver(QStringLiteral("old"), &window);
        QVERIFY(typeAhead.holding());
        typeAhead.expect(QStringLiteral("request"), QStringLiteral("new"));
        typeAhead.deliver(QStringLiteral("old"), &window);
        QVERIFY(typeAhead.holding());
        QVERIFY(window.typed.isEmpty());
        typeAhead.deliver(QStringLiteral("new"), &window);
        QVERIFY(!typeAhead.holding());
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QCOMPARE(window.typed, QStringLiteral("ls"));
        QCOMPARE(window.released, 2);
    }
    void droppedKeysReachNothing()
    {
        KeyWindow window;
        kodosi::TerminalTypeAhead typeAhead;
        typeAhead.hold(&window, QStringLiteral("request"));
        type(&window, "rm");
        typeAhead.drop();
        typeAhead.hold(&window, QStringLiteral("next"));
        typeAhead.expect(QStringLiteral("next"), QStringLiteral("new"));
        type(&window, "ls");
        typeAhead.deliver(QStringLiteral("new"), &window);
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QCOMPARE(window.typed, QStringLiteral("ls"));
    }
    void changingFocusCannotRedirectHeldInput()
    {
        KeyWindow window;
        KeyWindow other;
        kodosi::TerminalTypeAhead typeAhead;
        typeAhead.hold(&window, QStringLiteral("request"));
        type(&window, "private");
        type(&other, "other");
        typeAhead.expect(QStringLiteral("request"), QStringLiteral("new"));
        typeAhead.deliver(QStringLiteral("new"), &window);
        window.focus = &other;
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QVERIFY(window.typed.isEmpty());
        QCOMPARE(other.typed, QStringLiteral("other"));
    }
};

QTEST_MAIN(TerminalTypeAheadTests)
#include "tst_terminal_type_ahead.moc"
