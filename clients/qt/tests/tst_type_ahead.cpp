#include "presentation/sessions/TypeAhead.hpp"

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
    bool ready = true;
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
    void keyPressEvent(QKeyEvent* event) override
    {
        if (ready)
            typed += event->text();
    }
};

void type(QWindow* window, const QByteArray& text)
{
    for (const char key : text)
        QTest::keyClick(window, key);
}

void settle(kodosi::TypeAhead& typeAhead)
{
    QCoreApplication::sendPostedEvents(&typeAhead, QEvent::MetaCall);
}
}

class TypeAheadTests final : public QObject {
    Q_OBJECT

private slots:
    void whatIsTypedBeforeASessionIsThereGoesToItInOrder()
    {
        KeyWindow window;
        KeyWindow notes;
        notes.show();
        notes.requestActivate();
        QVERIFY(QTest::qWaitForWindowActive(&notes));
        kodosi::TypeAhead typeAhead;
        typeAhead.hold(&window, u"other"_s);
        type(&window, "rm");
        typeAhead.hold(&window, u"started"_s);
        type(&notes, "l");
        type(&window, "s");
        typeAhead.follow(u"other"_s, u"old"_s);
        typeAhead.follow(u"started"_s, u"new"_s);
        typeAhead.deliver(u"old"_s, &window);
        settle(typeAhead);
        QVERIFY(typeAhead.holdsFor(u"new"_s) && window.typed.isEmpty() && notes.typed.isEmpty());
        typeAhead.deliver(u"new"_s, &window);
        QInputMethodEvent commit;
        commit.setCommitString(u"文"_s);
        QCoreApplication::sendEvent(&window, &commit);
        QVERIFY(window.typed.isEmpty());
        settle(typeAhead);
        QCOMPARE(window.typed, u"ls文"_s);
        QVERIFY(notes.typed.isEmpty() && !typeAhead.holdsFor(u"new"_s));
    }

    void aLineWhoseBeginningWentNowhereDoesNotGoInWithItsEnd()
    {
        KeyWindow window;
        bool welcome = true;
        kodosi::TypeAhead typeAhead;
        const auto line = [&](const QByteArray& before, const QByteArray& after) {
            window.typed.clear();
            window.ready = false;
            typeAhead.hold(&window, u"slow"_s);
            type(&window, before);
            window.ready = true;
            typeAhead.deliver(u"slow"_s, &window, [&] { return welcome; });
            settle(typeAhead);
            type(&window, after);
            return window.typed;
        };
        // The session took too long, or it asks something by then that the person has not seen.
        QCOMPARE(line(QByteArray(600, 'x'), "rm -r build\rls"), u"ls"_s);
        welcome = false;
        QCOMPARE(line("echo do", " not\rls"), u"ls"_s);
        welcome = true;
        QCOMPARE(line("echo ", "a\r"), u"echo a\r"_s);
    }

    void aLineThatBeganWhileTheConnectionWasGoneDoesNotGoInWithItsEnd()
    {
        KeyWindow window;
        kodosi::TypeAhead typeAhead;
        window.ready = false;
        typeAhead.lose(&window, u"away"_s);
        type(&window, "rm -r ol");
        window.ready = true;
        typeAhead.deliver(u"away"_s, &window);
        settle(typeAhead);
        type(&window, "d\rls");
        QCOMPARE(window.typed, u"ls"_s);
    }

    void whatIsTypedForASessionReachesNothingElse()
    {
        KeyWindow window;
        KeyWindow other;
        bool asking = false;
        const auto held = [&](const std::function<void(kodosi::TypeAhead&)>& meanwhile) {
            asking = false;
            window.focus = &window;
            kodosi::TypeAhead typeAhead;
            typeAhead.hold(&window, u"new"_s);
            type(&window, "private");
            typeAhead.deliver(u"new"_s, &window, [&] { return !asking; });
            meanwhile(typeAhead);
            settle(typeAhead);
            typeAhead.drop();
            return window.typed + other.typed;
        };
        QVERIFY(held([](kodosi::TypeAhead& typeAhead) { typeAhead.drop(); }).isEmpty());
        QVERIFY(held([&](kodosi::TypeAhead&) { window.focus = &other; }).isEmpty());
        QVERIFY(held([&](kodosi::TypeAhead&) { asking = true; }).isEmpty());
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

QTEST_MAIN(TypeAheadTests)
#include "tst_type_ahead.moc"
