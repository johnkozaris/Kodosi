#include "presentation/TerminalTypeAhead.hpp"

#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QQmlComponent>
#include <QQuickItem>
#include <QQuickView>
#include <QTest>
#include <QWindow>

#include <memory>

using namespace Qt::StringLiterals;

namespace {
class KeyWindow final : public QWindow {
public:
    QString typed;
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
};

void type(QWindow* window, const QByteArray& text)
{
    for (const char key : text)
        QTest::keyClick(window, key);
}

void settle(kodosi::TerminalTypeAhead& typeAhead)
{
    QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
}
}

class TerminalTypeAheadTests final : public QObject {
    Q_OBJECT

private slots:
    void whatIsTypedBeforeASessionIsThereGoesToItInOrder()
    {
        KeyWindow window;
        KeyWindow notes;
        notes.show();
        notes.requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(&notes));
        kodosi::TerminalTypeAhead typeAhead;
        const auto dropped = typeAhead.hold(&window);
        type(&window, "rm");
        const auto keys = typeAhead.hold(&window);
        type(&notes, "l");
        type(&window, "s");
        typeAhead.expect(dropped, u"old"_s);
        typeAhead.expect(keys, u"new"_s);
        typeAhead.deliver(u"old"_s, &window);
        settle(typeAhead);
        QVERIFY(typeAhead.holding() && window.typed.isEmpty() && notes.typed.isEmpty());
        typeAhead.deliver(u"new"_s, &window);
        QInputMethodEvent commit;
        commit.setCommitString(u"文"_s);
        QCoreApplication::sendEvent(&window, &commit);
        QVERIFY(window.typed.isEmpty());
        settle(typeAhead);
        QCOMPARE(window.typed, u"ls文"_s);
        QVERIFY(notes.typed.isEmpty() && !typeAhead.holding());
    }

    void whatIsTypedForASessionReachesNothingElse()
    {
        KeyWindow window;
        KeyWindow other;
        bool asking = false;
        const auto held = [&](const std::function<void(kodosi::TerminalTypeAhead&)>& meanwhile) {
            asking = false;
            window.focus = &window;
            kodosi::TerminalTypeAhead typeAhead;
            const auto keys = typeAhead.hold(&window);
            type(&window, "private");
            typeAhead.expect(keys, u"new"_s);
            typeAhead.deliver(u"new"_s, &window, [&] { return !asking; });
            meanwhile(typeAhead);
            settle(typeAhead);
            return window.typed + other.typed;
        };
        QVERIFY(held([](kodosi::TerminalTypeAhead& typeAhead) { typeAhead.drop(); }).isEmpty());
        QVERIFY(held([&](kodosi::TerminalTypeAhead&) { window.focus = &other; }).isEmpty());
        QVERIFY(held([&](kodosi::TerminalTypeAhead&) { asking = true; }).isEmpty());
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
        root->findChild<QQuickItem*>(u"key"_s)->forceActiveFocus();
        after("open");
        QCOMPARE(view.activeFocusItem()->objectName(), u"box"_s);
        after("close");
        QCOMPARE(view.activeFocusItem()->objectName(), u"session"_s);
    }
};

QTEST_MAIN(TerminalTypeAheadTests)
#include "tst_terminal_type_ahead.moc"
