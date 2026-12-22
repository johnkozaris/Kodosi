#include "presentation/TerminalTypeAhead.hpp"

#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QQmlComponent>
#include <QQuickItem>
#include <QQuickView>
#include <QTest>
#include <QWindow>

#include <memory>

namespace {

class KeyWindow final : public QWindow {
public:
    QString typed;
    int released = 0;
    QObject* focus = this;
    QObject* focusObject() const override { return focus; }

protected:
    bool event(QEvent* event) override
    {
        if (event->type() != QEvent::InputMethod)
            return QWindow::event(event);
        typed += static_cast<QInputMethodEvent*>(event)->commitString();
        return true;
    }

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
        QInputMethodEvent commit;
        commit.setCommitString(QStringLiteral("文"));
        QCoreApplication::sendEvent(&window, &commit);
        QKeyEvent key(QEvent::KeyPress, Qt::Key_A, Qt::NoModifier, QStringLiteral("a"));
        QCoreApplication::sendEvent(&window, &key);
        QVERIFY(window.typed.isEmpty());
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QCOMPARE(window.typed, QStringLiteral("ls文a"));
        QCOMPARE(window.released, 2);
    }
    void droppedKeysReachNothing()
    {
        KeyWindow window;
        kodosi::TerminalTypeAhead typeAhead;
        typeAhead.hold(&window, QStringLiteral("request"));
        type(&window, "rm");
        typeAhead.expect(QStringLiteral("request"), QStringLiteral("old"));
        typeAhead.deliver(QStringLiteral("old"), &window);
        typeAhead.drop();
        typeAhead.hold(&window, QStringLiteral("next"));
        typeAhead.expect(QStringLiteral("next"), QStringLiteral("new"));
        type(&window, "ls");
        typeAhead.deliver(QStringLiteral("new"), &window);
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QCOMPARE(window.typed, QStringLiteral("ls"));
    }
    void aQuestionCannotInheritKeysQueuedForAMessage()
    {
        KeyWindow window;
        kodosi::TerminalTypeAhead typeAhead;
        typeAhead.hold(&window, QStringLiteral("request"));
        type(&window, "private");
        typeAhead.expect(QStringLiteral("request"), QStringLiteral("new"));
        bool asking = false;
        typeAhead.deliver(QStringLiteral("new"), &window, [&asking] { return !asking; });
        asking = true;
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QVERIFY(window.typed.isEmpty());
    }
    void keysTypedWhileAnotherWindowIsLeftReachOnlyTheNewSession()
    {
        KeyWindow main;
        KeyWindow notes;
        notes.show();
        notes.requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(&notes));
        kodosi::TerminalTypeAhead typeAhead;
        typeAhead.hold(&main, QStringLiteral("request"));
        type(&notes, "l");
        QEvent left(QEvent::WindowDeactivate);
        QCoreApplication::sendEvent(&notes, &left);
        type(&main, "s");
        typeAhead.expect(QStringLiteral("request"), QStringLiteral("new"));
        QVERIFY(main.typed.isEmpty() && notes.typed.isEmpty());
        typeAhead.deliver(QStringLiteral("new"), &main);
        QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
        QCOMPARE(main.typed, QStringLiteral("ls"));
        QVERIFY(notes.typed.isEmpty());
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
    void aBoxThatOpensGetsTheKeyboardAndNotTheSessionBesideIt()
    {
        QQuickView view;
        QQmlComponent scene(view.engine());
        scene.setData(R"(
            import QtQuick
            Item {
                function open() { key.visible = false; box.visible = true }
                function close() { box.visible = false; key.visible = true }
                Item { id: key; objectName: "key" }
                TextInput { id: session; objectName: "session" }
                TextInput {
                    id: box
                    objectName: "box"
                    visible: false
                    onVisibleChanged: if (visible) Qt.callLater(box.forceActiveFocus)
                }
                KeyboardRest { onRested: Qt.callLater(session.forceActiveFocus) }
            })", QUrl::fromLocalFile(QStringLiteral(KODOSI_SHELL_QML "/Scene.qml")));
        const std::unique_ptr<QObject> made(scene.create());
        auto* root = qobject_cast<QQuickItem*>(made.get());
        QVERIFY2(root, qPrintable(scene.errorString()));
        root->setParentItem(view.contentItem());
        const auto after = [root](const char* step) {
            QMetaObject::invokeMethod(root, step);
            for (int turn = 0; turn < 5; ++turn)
                QCoreApplication::sendPostedEvents();
        };
        root->findChild<QQuickItem*>(QStringLiteral("key"))->forceActiveFocus();
        after("open");
        QCOMPARE(view.activeFocusItem()->objectName(), QStringLiteral("box"));
        after("close");
        QCOMPARE(view.activeFocusItem()->objectName(), QStringLiteral("session"));
    }
};

QTEST_MAIN(TerminalTypeAheadTests)
#include "tst_terminal_type_ahead.moc"
