#include "SessionFixture.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/ChatImages.hpp"
#include "presentation/ChatProse.hpp"
#include "presentation/SessionChat.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QBuffer>
#include <QClipboard>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QImageReader>
#include <QJSEngine>
#include <QJsonArray>
#include <QJsonDocument>
#include <QLocale>
#include <QMimeData>
#include <QQuickImageResponse>
#include <QQuickTextureFactory>
#include <QRandomGenerator>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <kodosi_runtime.h>

#include <memory>
#include <utility>

namespace {
class Commands final : public kodosi::CommandDispatcher, public kodosi::VideoWatcher {
public:
    QList<QJsonObject> values;
    bool reject = false;
    Result send(QByteArrayView bytes) override
    {
        if (reject)
            return std::unexpected(kodosi::RuntimeFailure {});
        values.append(QJsonDocument::fromJson(bytes.toByteArray()).object());
        return {};
    }
    void watch(const QString&, std::shared_ptr<kodosi::VideoSink>) override { }
    void unwatch(const QString&) override { }
    [[nodiscard]] QList<QJsonObject> of(const QString& type) const
    {
        QList<QJsonObject> found;
        for (const auto& value : values) {
            if (value.value(QStringLiteral("type")).toString() == type)
                found.append(value);
        }
        return found;
    }
};

QJsonObject item(const QString& id, QJsonObject body, qint64 at = 1795226745000)
{
    return { { QStringLiteral("id"), id }, { QStringLiteral("at"), at }, { QStringLiteral("body"), body } };
}

QJsonObject person(const QString& id, const QString& text)
{
    return item(id, { { QStringLiteral("kind"), QStringLiteral("person") }, { QStringLiteral("text"), text } });
}

QJsonObject words(const QString& id, const QString& text, bool live = false)
{
    return item(id, { { QStringLiteral("kind"), QStringLiteral("text") }, { QStringLiteral("text"), text }, { QStringLiteral("live"), live } });
}

QByteArray snapshot(int revision, const QString& state, QJsonArray items, QJsonArray asks = {}, QJsonArray rows = {})
{
    return QJsonDocument(QJsonObject { { QStringLiteral("snapshot"),
                                QJsonObject { { QStringLiteral("destination"), test::id(7) }, { QStringLiteral("revision"), revision }, { QStringLiteral("state"), state },
                                    { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), items }, { QStringLiteral("rows"), rows },
                                    { QStringLiteral("asks"), asks } } } })
        .toJson(QJsonDocument::Compact);
}

QByteArray update(int revision, QJsonArray changes)
{
    return QJsonDocument(QJsonObject { { QStringLiteral("update"),
                                QJsonObject { { QStringLiteral("revision"), revision }, { QStringLiteral("changes"), changes } } } })
        .toJson(QJsonDocument::Compact);
}

QVariantMap line(const QVariantList& lines, const QString& kind)
{
    for (const auto& line : lines) {
        if (line.toMap().value(QStringLiteral("kind")).toString() == kind)
            return line.toMap();
    }
    return {};
}

QImage shot()
{
    QImage picture(300, 200, QImage::Format_RGB32);
    picture.fill(Qt::darkCyan);
    return picture;
}

QUrl shotFile(const QTemporaryDir& folder, const QString& name, const char* format)
{
    const auto path = folder.filePath(name);
    shot().save(path, format);
    return QUrl::fromLocalFile(path);
}

struct OpenChat {
    Commands commands;
    kodosi::SessionCatalogModel sessions;
    kodosi::CanvasDocuments documents { commands, commands, sessions };
    kodosi::SessionChats chats { documents, sessions };
    kodosi::SessionChat* chat = chats.chat(test::id(1));
    QString pipe;
    int sequence = 0;

    OpenChat()
    {
        watch();
    }
    void watch()
    {
        chat->watch();
        pipe = commands.of(QStringLiteral("document.open")).last().value(QStringLiteral("pipe")).toString();
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } });
        sequence = 0;
    }
    void frame(const QJsonObject& value)
    {
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
            { QStringLiteral("sequence"), sequence++ }, { QStringLiteral("more"), false },
            { QStringLiteral("data"), QString::fromLatin1(QJsonDocument(value).toJson(QJsonDocument::Compact).toBase64()) } });
    }
    void conversation(QChar key, int destination)
    {
        auto body = QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object().value(QStringLiteral("snapshot")).toObject();
        body.insert(QStringLiteral("destination"), test::id(destination));
        body.insert(QStringLiteral("facts"), QJsonObject { { QStringLiteral("draftKey"), QString(64, key) } });
        frame({ { QStringLiteral("snapshot"), body } });
    }
    void plan(const QString& words)
    {
        const QJsonObject body { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("text"), words },
            { QStringLiteral("choices"), QJsonArray { QStringLiteral("go") } } };
        const QJsonObject ask { { QStringLiteral("id"), QStringLiteral("a") }, { QStringLiteral("body"), body } };
        frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("asking"), {}, { ask })).object());
    }
    [[nodiscard]] QJsonObject sent() const
    {
        return QJsonDocument::fromJson(QByteArray::fromBase64(
            commands.of(QStringLiteral("document.send")).last().value(QStringLiteral("data")).toString().toLatin1())).object();
    }
    [[nodiscard]] bool prepared() const
    {
        QSignalSpy changed(chat, &kodosi::SessionChat::attachedChanged);
        while (chat->preparing()) {
            if (!changed.wait())
                return false;
        }
        return true;
    }
};
}

class TerminalChatTest final : public QObject {
    Q_OBJECT

private slots:
    void aPersonsHandleAndDisplayNameKeepOneTargetInProjectChat()
    {
        QJSEngine engine;
        kodosi::ChatProse prose(&engine);
        engine.globalObject().setProperty(QStringLiteral("prose"), engine.newQObject(&prose));
        const auto named = engine.evaluate(QStringLiteral("prose.said('@lee', [['Lee','lee']])[0].mention"));
        const auto tied = engine.evaluate(QStringLiteral("prose.said('@lee', [['Lee'],['lee']])[0].mention"));
        QVERIFY(named.isNumber());
        QCOMPARE(named.toInt(), 0);
        QCOMPARE(tied.toInt(), -1);
    }

    void personMessagesEscapeHtmlAndLinkTargets()
    {
        kodosi::ChatProse prose;
        const auto shown = [&prose](const char* words) {
            QString html;
            for (const auto& part : prose.said(QString::fromUtf8(words), {}))
                html += part.toMap().value(QStringLiteral("html")).toString();
            return html;
        };
        QCOMPARE(shown("<b>hi</b> & \"you\""), QStringLiteral("&lt;b&gt;hi&lt;/b&gt; &amp; &quot;you&quot;"));
        QVERIFY(shown("`a<b>`").contains(QStringLiteral("a&lt;b&gt;")));
        const auto links = shown("[docs](https://kodosi.com/a?b=1&c=2) and ~/notes.md");
        QVERIFY(links.contains(QStringLiteral("href=\"https://kodosi.com/a?b=1&amp;c=2\"")));
        QVERIFY(!links.contains(QStringLiteral("href=\"~/notes.md\"")));
    }

    void agentLinksUseEscapedUrlsAndTheSessionFolder()
    {
        kodosi::ProseReading reading;
        reading.read(QStringLiteral("**<b>** & [docs](https://kodosi.com/a?b=1&c=2)\n`src/main.rs` and ~/notes/plan.md"),
            QStringLiteral("/home/ana/kodosi"));
        QString html;
        for (const auto& block : reading.blocks())
            html += block.toMap().value(QStringLiteral("html")).toString();
        QVERIFY(html.contains(QStringLiteral("&lt;b&gt;")));
        QVERIFY(html.contains(QStringLiteral("href=\"https://kodosi.com/a?b=1&amp;c=2\"")));
        QVERIFY(html.contains(QStringLiteral("href=\"file:///home/ana/kodosi/src/main.rs\"")));
        QVERIFY(html.contains(QStringLiteral("href=\"~/notes/plan.md\"")));
    }

    void theChatOpensItsPipeWhileAViewWatchesAndCountsChangesFromTheSnapshot()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        kodosi::SessionChats chats(documents, sessions);
        auto* chat = chats.chat(test::id(1));
        QCOMPARE(chats.chat(test::id(1)), chat);
        chat->watch();
        chat->watch();
        QCOMPARE(commands.of(QStringLiteral("document.open")).size(), 1);
        const auto pipe = commands.of(QStringLiteral("document.open")).first().value(QStringLiteral("pipe")).toString();
        const auto frame = [&](const QByteArray& bytes) {
            static int sequence = 0;
            documents.apply({ { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
                { QStringLiteral("sequence"), sequence++ }, { QStringLiteral("more"), false },
                { QStringLiteral("data"), QString::fromLatin1(bytes.toBase64()) } });
        };
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } });
        frame(update(1, { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") } } }));
        QVERIFY(!chat->loaded());

        frame(snapshot(4, QStringLiteral("working"), { person(QStringLiteral("p1"), QStringLiteral("Hi")), words(QStringLiteral("t1"), QStringLiteral("Hel"), true) },
            {}, QJsonDocument::fromJson(R"([{"item":0},{"item":1,"live":true}])").array()));
        QVERIFY(chat->loaded());
        QVERIFY(chat->canWrite());
        frame(update(5, { QJsonObject { { QStringLiteral("change"), QStringLiteral("text") }, { QStringLiteral("id"), QStringLiteral("t1") }, { QStringLiteral("text"), QStringLiteral("lo") } } }));
        QCOMPARE(line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("text")).toString(), QStringLiteral("Hello"));
        QVERIFY(line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("live")).toBool());

        const auto opened = commands.of(QStringLiteral("document.open")).size();
        frame(update(7, { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") } } }));
        QCOMPARE(commands.of(QStringLiteral("document.close")).size(), 1);
        QCOMPARE(commands.of(QStringLiteral("document.open")).size(), opened + 1);
        QVERIFY(!chat->canWrite());
        QCOMPARE(line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("text")).toString(), QStringLiteral("Hello"));

        chat->unwatch();
        QCOMPARE(commands.of(QStringLiteral("document.close")).size(), 1);
        chat->unwatch();
        QCOMPARE(commands.of(QStringLiteral("document.close")).size(), 2);
    }

    void reconnectingRestoresAnInterruptedChatOpenButDoesNotReplayInput()
    {
        OpenChat open;
        open.chat->setDraft(QStringLiteral("Still editing"));
        const auto first = open.commands.of(QStringLiteral("document.open")).last();
        open.documents.apply({ { QStringLiteral("type"), QStringLiteral("document.error") },
            { QStringLiteral("requestId"), first.value(QStringLiteral("requestId")) } });
        open.chats.reopenWatched();
        open.chats.reopenWatched();
        const auto opens = open.commands.of(QStringLiteral("document.open"));
        QCOMPARE(opens.size(), 2);
        QVERIFY(opens.last().value(QStringLiteral("pipe")) != first.value(QStringLiteral("pipe")));
        QCOMPARE(open.chat->draft(), QStringLiteral("Still editing"));
        QVERIFY(open.commands.of(QStringLiteral("chat.send")).isEmpty());
    }

    void aWaitAndARetryUseOnlyTheCurrentActivityLine()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(snapshot(1, QStringLiteral("working"), {}));
        const auto status = [&open] { return line(open.chat->lines(), QStringLiteral("now")).value(QStringLiteral("words")).toString(); };
        frame(R"({"update":{"revision":2,"changes":[{"change":"state","state":"working","now":{"kind":"waiting"}}]}})");
        QCOMPARE(status(), QStringLiteral("waiting"));
        frame(R"({"update":{"revision":3,"changes":[{"change":"state","state":"working","now":{"kind":"retrying"}}]}})");
        QCOMPARE(status(), QStringLiteral("retrying"));
        frame(R"({"update":{"revision":4,"changes":[{"change":"state","state":"idle"}]}})");
        QVERIFY(open.chat->lines().isEmpty());
    }

    void helpersCanOutliveTheTurnAndLeaveWhenTheConversationChanges()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[],
            "helpers":[{"id":"child:a","name":"check","task":"small","steps":0,"said":""}]}})");
        QCOMPARE(open.chat->helpers().size(), 1);
        QCOMPARE(open.chat->helpers().first().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("check"));
        frame(R"({"update":{"revision":2,"changes":[{"change":"helpers","helpers":[
            {"id":"child:b","name":"review","task":"large","steps":1,"said":"Ready"}
        ]}]}})");
        QCOMPARE(open.chat->helpers().size(), 1);
        QCOMPARE(open.chat->helpers().first().toMap().value(QStringLiteral("saidWords")).toString(), QStringLiteral("Ready"));
        frame(R"({"update":{"revision":3,"changes":[{"change":"reset","destination":"01927cb7-97ae-727d-a720-751ee686bbc4"}]}})");
        QVERIFY(open.chat->helpers().isEmpty());
    }

    void hidingOneOrAllViewsKeepsTheOrderedReplyAndTheUnsentDraft()
    {
        OpenChat open;
        auto* chat = open.chat;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        chat->setDraft(QStringLiteral("Unsent"));
        frame(snapshot(1, QStringLiteral("working"), { words(QStringLiteral("a"), QStringLiteral("One"), true) },
            {}, QJsonDocument::fromJson(R"([{"item":0,"live":true}])").array()));
        chat->watch(false);
        frame(R"({"update":{"revision":2,"changes":[{"change":"text","id":"a","text":" two"}]}})");
        const auto reply = [chat] { return line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("text")).toString(); };
        QCOMPARE(reply(), QStringLiteral("One two"));
        chat->unwatch();
        chat->releaseIdleHistory();
        frame(R"({"update":{"revision":3,"changes":[{"change":"text","id":"a","text":" three"}]}})");
        chat->watch();
        chat->unwatch(false);
        QCOMPARE(reply(), QStringLiteral("One two three"));
        QCOMPARE(open.commands.of(QStringLiteral("document.open")).size(), 1);
        QVERIFY(chat->submit());
        chat->unwatch();
        QVERIFY(open.commands.of(QStringLiteral("document.close")).isEmpty());
        const auto send = open.commands.of(QStringLiteral("chat.send")).last();
        QCOMPARE(send.value(QStringLiteral("destination")).toString(), test::id(7));
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") },
            { QStringLiteral("requestId"), send.value(QStringLiteral("requestId")) } });
        QCOMPARE(open.commands.of(QStringLiteral("document.close")).size(), 1);
        chat->releaseIdleHistory();
        QVERIFY(!chat->loaded());
        QCOMPARE(chat->draft(), QStringLiteral("Unsent"));
    }

    void aClosingQuestionCannotOverwriteASavedMessageThatIsStillLoading()
    {
        OpenChat open;
        const auto show = [&open](bool asking, QChar key = u'a') {
            const QJsonObject plan { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("text"), QStringLiteral("Review") },
                { QStringLiteral("choices"), QJsonArray { QStringLiteral("go") } } };
            const QJsonObject ask { { QStringLiteral("id"), QStringLiteral("a") }, { QStringLiteral("body"), plan } };
            auto frame = QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {}, asking ? QJsonArray { ask } : QJsonArray {}))
                             .object().value(QStringLiteral("snapshot")).toObject();
            frame.insert(QStringLiteral("facts"), QJsonObject { { QStringLiteral("draftKey"), QString(64, key) } });
            open.frame({ { QStringLiteral("snapshot"), frame } });
        };
        const auto restore = [&open](const QString& text) {
            const auto request = open.commands.of(QStringLiteral("chat.draft")).last();
            open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") },
                { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
                { QStringLiteral("draft"), text.isEmpty() ? QJsonObject {} : QJsonObject { { QStringLiteral("text"), text }, { QStringLiteral("literal"), true } } } });
        };
        show(true);
        open.chat->setDraft(QStringLiteral("Unfinished answer"));
        show(false);
        QVERIFY(open.commands.of(QStringLiteral("chat.saveDraft")).isEmpty());
        QCOMPARE(open.commands.of(QStringLiteral("chat.draft")).size(), 1);
        restore(QStringLiteral("/plan"));
        show(true);
        open.chat->write(QStringLiteral("from Notes"));
        QVERIFY(open.chat->draft().isEmpty());
        show(false);
        QCOMPARE(open.chat->draft(), QStringLiteral("/plan Unfinished answer from Notes"));
        QVERIFY(open.chat->literalDraft());
        show(true, u'b');
        open.chat->setDraft(QStringLiteral("Keep these words"));
        show(false, u'b');
        restore({});
        QCOMPARE(open.chat->draft(), QStringLiteral("Keep these words"));
        show(false, u'c');
        const auto writing = open.commands.of(QStringLiteral("chat.saveDraft")).size();
        open.chat->setDraft(QStringLiteral("Newer"));
        QCOMPARE(open.commands.of(QStringLiteral("chat.saveDraft")).size(), writing);
        restore(QStringLiteral("/review"));
        QCOMPARE(open.chat->draft(), QStringLiteral("Newer"));
        QCOMPARE(open.chat->returnedDraft(), QStringLiteral("/review"));
        QVERIFY(!open.chat->submit());
        const auto backup = open.commands.of(QStringLiteral("chat.saveDraft")).last().value(QStringLiteral("draft")).toObject();
        QCOMPARE(backup.value(QStringLiteral("text")).toString(), QStringLiteral("/review\nNewer"));
        QVERIFY(backup.value(QStringLiteral("literal")).toBool());
        open.chat->resolveDraft(true);
        QCOMPARE(open.chat->draft(), QStringLiteral("/review\nNewer"));
        QVERIFY(open.chat->literalDraft());
        show(true, u'd');
        open.chat->setDraft(QStringLiteral("/check first"));
        show(false, u'd');
        const auto saves = open.commands.of(QStringLiteral("chat.saveDraft")).size();
        const auto read = open.commands.of(QStringLiteral("chat.draft")).last();
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") },
            { QStringLiteral("requestId"), read.value(QStringLiteral("requestId")) } });
        QCOMPARE(open.chat->draft(), QStringLiteral("/check first"));
        QVERIFY(open.chat->literalDraft());
        QCOMPARE(open.commands.of(QStringLiteral("chat.saveDraft")).size(), saves);

        show(false, u'f');
        const auto missing = open.commands.of(QStringLiteral("chat.draft")).last();
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") },
            { QStringLiteral("requestId"), missing.value(QStringLiteral("requestId")) } });
        show(false, u'f');
        restore(QStringLiteral("Before reconnect"));
        QCOMPARE(open.chat->draft(), QStringLiteral("Before reconnect"));

        // Words that wait for the stored draft are kept when a message is typed before it comes.
        show(true, u'e');
        open.chat->setDraft(QStringLiteral("Unfinished answer"));
        show(false, u'e');
        open.chat->setDraft(QStringLiteral("Typed first"));
        QCOMPARE(open.chat->draft(), QStringLiteral("Typed first Unfinished answer"));
        restore(QStringLiteral("Older"));
        QCOMPARE(open.chat->draft(), QStringLiteral("Typed first Unfinished answer"));
        open.chat->resolveDraft(false);
        QCOMPARE(open.chat->draft(), QStringLiteral("Typed first Unfinished answer"));

        const auto reset = QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"reset","destination":"again"}]}})").object();
        show(true, u'f');
        open.chat->setDraft(QStringLiteral("Still editing"));
        open.frame(reset);
        restore(QStringLiteral("/plan"));
        QCOMPARE(open.chat->draft(), QStringLiteral("/plan Still editing"));
        show(true, u'a');
        open.chat->setDraft(QStringLiteral("Only in the previous conversation"));
        open.frame(reset);
        show(false, u'b');
        const auto appended = open.commands.of(QStringLiteral("chat.appendDraft"));
        QCOMPARE(appended.size(), 2);
        QCOMPARE(appended.first().value(QStringLiteral("key")).toString(), QString(64, u'd'));
        QCOMPARE(appended.first().value(QStringLiteral("text")).toString(), QStringLiteral("/check first"));
        QCOMPARE(appended.last().value(QStringLiteral("key")).toString(), QString(64, u'a'));
        QCOMPARE(appended.last().value(QStringLiteral("text")).toString(), QStringLiteral("Only in the previous conversation"));
        QVERIFY(open.chat->draft().isEmpty() && open.commands.of(QStringLiteral("document.send")).isEmpty());
    }

    void switchingConversationsDropsTheOldReadingPositionButKeepsTheDraft()
    {
        OpenChat open;
        auto* chat = open.chat;
        const auto start = QJsonDocument::fromJson(snapshot(1, QStringLiteral("working"),
            { words(QStringLiteral("a"), QStringLiteral("One"), true) })).object();
        open.frame(start);
        chat->setDraft(QStringLiteral("Unsent"));
        const QVariantMap position { { QStringLiteral("id"), QStringLiteral("a") }, { QStringLiteral("offset"), 20 } };
        chat->setProperty("reading", position);
        open.frame(start);
        QCOMPARE(chat->property("reading").toMap(), position);
        chat->ensureOpen(QStringLiteral("work.a"));
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"reset","destination":"other"}]}})").object());
        QVERIFY(chat->property("reading").toMap().isEmpty());
        QVERIFY(chat->opened().isEmpty());
        QCOMPARE(chat->draft(), QStringLiteral("Unsent"));
    }

    void typedAnswersAndButtonsUseTheSameQuestionBeforeConfirmation()
    {
        OpenChat open;
        open.chat->write(QStringLiteral("/review later"));
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,
            "state":"asking","facts":{},"items":[],"asks":[
                {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
                {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
            ]}})").object());
        QVERIFY(open.chat->draft().isEmpty());
        QVERIFY(!open.chat->submit());
        QVERIFY(open.commands.of(QStringLiteral("document.send")).isEmpty());
        const auto version = open.chat->ask().value(QStringLiteral("version")).toUInt();
        const QVariantMap decline { { QStringLiteral("kind"), QStringLiteral("deny") } };
        open.chat->answer(version, decline);
        QCOMPARE(open.sent().value(QStringLiteral("ask")).toString(), QStringLiteral("first"));
        QCOMPARE(open.chat->ask().value(QStringLiteral("id")).toString(), QStringLiteral("second"));
        open.chat->answer(version, decline);
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 1);
        open.chat->setDraft(QStringLiteral("Only read"));
        QVERIFY(open.chat->submit());
        QCOMPARE(open.sent().value(QStringLiteral("ask")).toString(), QStringLiteral("second"));
        QVERIFY(open.chat->ask().isEmpty() && open.chat->waitingForAgent());
        QCOMPARE(open.chat->draft(), QStringLiteral("/review later"));
        QVERIFY(open.chat->literalDraft());
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}})").object());
        QVERIFY(!open.chat->waitingForAgent());
    }

    void unfinishedAnswersStayWithTheirOriginalForm()
    {
        OpenChat open;
        const auto show = [&open](const char* destination = "one", const char* title = "Where?") {
            open.frame(QJsonDocument::fromJson(QByteArray(R"({"snapshot":{"destination":"DEST","revision":1,
                "state":"asking","facts":{},"items":[],"asks":[
                    {"id":"form","body":{"kind":"question","questions":[
                        {"question":"TITLE","options":[]},{"question":"Route","options":[{"label":"Rail"}]}
                    ]}}
                ]}})").replace("DEST", destination).replace("TITLE", title)).object());
            return open.chat->ask().value(QStringLiteral("version")).toUInt();
        };
        const auto first = show();
        open.chat->pick(first, 0, { QStringLiteral("Zürich 🚃") });
        open.chat->pick(first, 1, { QStringLiteral("Rail") });
        show();
        QCOMPARE(open.chat->picks().value(QStringLiteral("0")).toStringList(), QStringList { QStringLiteral("Zürich 🚃") });
        QCOMPARE(open.chat->picks().value(QStringLiteral("1")).toStringList(), QStringList { QStringLiteral("Rail") });
        const auto next = show("one", "When?");
        open.chat->pick(first, 0, { QStringLiteral("stale") });
        QVERIFY(open.chat->picks().isEmpty());
        open.chat->pick(next, 0, { QStringLiteral("Tomorrow") });
        show("two", "When?");
        QVERIFY(open.chat->picks().isEmpty());
    }

    void reconnectRestoresOnlyUnconfirmedRepliesInQuestionOrder()
    {
        OpenChat open;
        const auto show = [&open](const char* destination = "one", const char* first = "Read") {
            open.frame(QJsonDocument::fromJson(QByteArray(R"({"snapshot":{"destination":"DEST","revision":1,
                "state":"asking","facts":{},"items":[],"asks":[
                    {"id":"first","body":{"kind":"plan","text":"PLAN","choices":["go"]}},
                    {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
                ]}})").replace("DEST", destination).replace("PLAN", first)).object());
        };
        const auto reply = [&open](const QString& text) {
            open.chat->setDraft(text);
            QVERIFY(open.chat->submit());
        };
        show();
        reply(QStringLiteral("Wait"));
        reply(QStringLiteral("Do not write"));
        show();
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait"));
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 2);
        QVERIFY(open.chat->submit());
        QCOMPARE(open.chat->draft(), QStringLiteral("Do not write"));
        QVERIFY(open.chat->submit());
        open.chat->setDraft(QStringLiteral("My newer draft"));
        show();
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait"));
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}})").object());
        QCOMPARE(open.chat->draft(), QStringLiteral("My newer draft"));
        open.chat->setDraft({});
        show();
        reply(QStringLiteral("For the old plan"));
        show("one", "Publish");
        QVERIFY(open.chat->draft().isEmpty());
        reply(QStringLiteral("For this conversation"));
        show("two", "Publish");
        QVERIFY(open.chat->draft().isEmpty());
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 6);

        for (const auto& edit : { QString {}, QStringLiteral("For review"), QStringLiteral("My changes") }) {
            show();
            reply(QStringLiteral("For review"));
            show();
            QVERIFY(open.chat->unconfirmed());
            QCOMPARE(open.chat->draft(), QStringLiteral("For review"));
            if (!edit.isEmpty()) {
                open.chat->setDraft(QStringLiteral("Revision"));
                open.chat->setDraft(edit);
            }
            open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}})").object());
            QVERIFY(!open.chat->unconfirmed());
            QCOMPARE(open.chat->draft(), edit == QStringLiteral("For review") ? QString {} : edit);
        }
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 9);

        show();
        reply(QStringLiteral("Check"));
        reply(QStringLiteral("Keep"));
        const QJsonObject rejected { { QStringLiteral("answerRejected"), QStringLiteral("first") } };
        open.frame(rejected);
        QVERIFY(open.chat->unconfirmed());
        QCOMPARE(open.chat->draft(), QStringLiteral("Check"));
        QCOMPARE(open.chat->ask().value(QStringLiteral("id")).toString(), QStringLiteral("first"));
        open.chat->setDraft(QStringLiteral("Edit"));
        open.frame(rejected);
        QCOMPARE(open.chat->draft(), QStringLiteral("Edit"));
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 11);
        QVERIFY(open.chat->submit());
        QVERIFY(!open.chat->asking());
    }

    void droppingIdleHistoryKeepsTheQuestionNeededToCheckAReply()
    {
        OpenChat open;
        const auto reopen = [&open] {
            open.chat->unwatch();
            open.chat->releaseIdleHistory();
            QVERIFY(!open.chat->loaded());
            open.watch();
        };
        const auto plan = QStringLiteral("Publish");
        open.plan(plan);
        open.chat->setDraft(QStringLiteral("Wait"));
        QVERIFY(open.chat->submit());
        reopen();
        open.plan(plan);
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait"));
        QVERIFY(open.chat->unconfirmed());
        open.chat->setDraft(QStringLiteral("Revised"));
        reopen();
        open.frame(QJsonDocument::fromJson(snapshot(2, QStringLiteral("idle"), {})).object());
        QCOMPARE(open.chat->draft(), QStringLiteral("Revised"));
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 1);
    }

    void aTerminalOnlyQuestionCannotConsumeTheDraft()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,
            "state":"asking","facts":{},"items":[],"asks":[{"id":"native","body":{"kind":"terminal"}}]}})").object());
        QCOMPARE(open.chat->ask().value(QStringLiteral("kind")).toString(), QStringLiteral("terminal"));
        open.chat->setDraft(QStringLiteral("Private"));
        QVERIFY(!open.chat->submit());
        QVERIFY(open.commands.of(QStringLiteral("document.send")).isEmpty());
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}})").object());
        QVERIFY(!open.chat->asking());
        QCOMPARE(open.chat->draft(), QStringLiteral("Private"));
    }

    void aSessionApprovalNamesItsScope()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,
            "state":"asking","facts":{},"items":[],"asks":[{"id":"a","body":{"kind":"permission",
            "tool":{"kind":"command","name":"shell","state":"asking"},"always":{"kind":"rule","text":"python3","session":true}}}]}})").object());
        const auto ask = open.chat->ask();
        QCOMPARE(ask.value(QStringLiteral("always")).toString(), QStringLiteral("python3"));
        QVERIFY(ask.value(QStringLiteral("sessionOnly")).toBool());
    }

    void anApprovalCannotAnswerAReplacementWithTheSameId()
    {
        OpenChat open;
        const QVariantMap approve { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("choice"), QStringLiteral("go") } };
        open.plan(QStringLiteral("Read the report"));
        const auto first = open.chat->ask().value(QStringLiteral("version")).toUInt();
        open.chat->pipeOpened();
        open.chat->answer(first, approve);
        open.plan(QStringLiteral("Publish the report"));
        open.chat->answer(first, approve);
        QVERIFY(open.commands.of(QStringLiteral("document.send")).isEmpty());
        open.chat->answer(open.chat->ask().value(QStringLiteral("version")).toUInt(), approve);
        QCOMPARE(open.sent().value(QStringLiteral("ask")).toString(), QStringLiteral("a"));
    }

    void controlsUseTheVisibleConversationAndARefusedSettingKeepsItsValue()
    {
        OpenChat open;
        const auto destination = QStringLiteral("01927cb7-97ae-727d-a720-751ee686bbc3");
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3",
            "revision":7,"state":"working","facts":{},"items":[{"id":"a","at":1,"body":{"kind":"text","live":true,"text":"Hi"}}],
            "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
            "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}})").object());
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}})").object());
        open.chat->stop();
        QCOMPARE(open.sent().value(QStringLiteral("destination")).toString(), destination);
        QCOMPARE(open.sent().value(QStringLiteral("revision")).toInt(), 8);
        QVERIFY(!open.chat->handOff(QStringLiteral("removed")));
        QVERIFY(open.chat->handOff(QStringLiteral("other")));
        QCOMPARE(open.sent().value(QStringLiteral("destination")).toString(), destination);
        open.chat->askSettings();
        QCOMPARE(open.sent().value(QStringLiteral("destination")).toString(), destination);
        open.commands.reject = true;
        open.chat->set(QStringLiteral("mode"), QStringLiteral("auto"));
        QVERIFY(!open.chat->canWrite());
        QCOMPARE(open.chat->settings().first().toMap().value(QStringLiteral("value")).toString(), QStringLiteral("ask"));
        QVERIFY(!open.chat->handOff(QStringLiteral("other")));
    }

    void replacingATypedCommandWithIdenticalQuotedWordsSendsOnlyText()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        const auto words = QStringLiteral("/review");
        open.chat->setDraft(words);
        open.chat->write(words, true);
        open.chat->setDraft(words);
        QVERIFY(open.chat->submit());
        const auto sent = open.commands.of(QStringLiteral("chat.send")).last();
        QCOMPARE(sent.value(QStringLiteral("text")).toString(), words);
        QVERIFY(sent.value(QStringLiteral("literal")).toBool());
    }

    void aRefusedAnswerKeepsTheWordsAndQuestion()
    {
        OpenChat open;
        open.plan(QStringLiteral("Publish the report"));
        open.chat->setDraft(QStringLiteral("Wait for review"));
        open.commands.reject = true;
        QVERIFY(!open.chat->submit());
        QVERIFY(open.chat->asking());
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait for review"));
        QVERIFY(!open.chat->canWrite());
    }

    void wordsUnderAQuestionBecomeTheMessageWhenTheyWereNotSent()
    {
        OpenChat open;
        const auto closed = QJsonDocument::fromJson(snapshot(1, QStringLiteral("asking"), {}, {})).object();
        open.plan(QStringLiteral("Publish the report"));
        open.chat->setDraft(QStringLiteral("Use the staging database"));
        open.chat->answer(open.chat->ask().value(QStringLiteral("version")).toUInt(),
            { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("choice"), QStringLiteral("go") } });
        QCOMPARE(open.sent().value(QStringLiteral("answer")).toObject().value(QStringLiteral("kind")).toString(), QStringLiteral("plan"));
        open.frame(closed);
        QCOMPARE(open.chat->draft(), QStringLiteral("Use the staging database"));

        open.plan(QStringLiteral("Publish the report"));
        open.chat->setDraft(QStringLiteral("Run the linter first"));
        open.frame(closed);
        QCOMPARE(open.chat->draft(), QStringLiteral("Use the staging database Run the linter first"));

        open.chat->setDraft({});
        open.plan(QStringLiteral("Publish the report"));
        open.chat->setDraft(QStringLiteral("Never sent"));
        open.commands.reject = true;
        QVERIFY(!open.chat->submit());
        open.commands.reject = false;
        open.frame(closed);
        QCOMPARE(open.chat->draft(), QStringLiteral("Never sent"));
    }

    void publicRepliesRemainVisibleBetweenCommands()
    {
        OpenChat open;
        QFile replay(QStringLiteral(KODOSI_CHAT_FIXTURES "/replies.jsonl"));
        QVERIFY(replay.open(QIODevice::ReadOnly));
        const auto next = [&] { open.frame(QJsonDocument::fromJson(replay.readLine()).object()); };
        next();
        QVERIFY(line(open.chat->lines(), QStringLiteral("now")).isEmpty());
        next();
        QCOMPARE(line(open.chat->lines(), QStringLiteral("now")).value(QStringLiteral("words")).toString(), QStringLiteral("retrying"));
        const auto replies = [&open] {
            QStringList words;
            for (const auto& value : open.chat->lines()) {
                const auto row = value.toMap();
                if (row.value(QStringLiteral("kind")).toString() == QStringLiteral("answer"))
                    words.append(row.value(QStringLiteral("text")).toString());
            }
            return words;
        };
        const auto live = replies();
        QCOMPARE(live.size(), 2);
        next();
        const auto settled = replies();
        QCOMPARE(settled.size(), 3);
        QCOMPARE(settled.mid(0, live.size()), live);
        next();
        QCOMPARE(replies(), settled);
        next();
        QCOMPARE(replies(), live.mid(0, 1));
        QCOMPARE(line(open.chat->lines(), QStringLiteral("end")).value(QStringLiteral("end")).toString(), QStringLiteral("stopped"));
        const auto work = line(open.chat->lines(), QStringLiteral("work"));
        QCOMPARE(work.value(QStringLiteral("firstFailed")).toString(), QStringLiteral("first"));
        QCOMPARE(work.value(QStringLiteral("indicator")).toString(), QStringLiteral("failed"));
        QCOMPARE(work.value(QStringLiteral("railEntries")).toList().first().toMap().value(QStringLiteral("state")).toString(), QStringLiteral("done"));
    }

    void reasoningDeltasStaySeparateFromAnswersAndFiles()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
            {"id":"r","at":1,"body":{"kind":"reasoning","text":"One","live":true}},
            {"id":"f","at":2,"body":{"kind":"canvasFile","key":"/shown/report.md","name":"report.md"}},
            {"id":"a","at":3,"body":{"kind":"text","text":"An","live":true}},
            {"id":"s","at":4,"body":{"kind":"sources","sources":[{"label":"Docs","url":"https:\/\/example.org/"}]}}
        ],"rows":[{"item":0,"live":true},{"item":1},{"item":2,"live":true},{"item":3}]}})");
        frame(R"({"update":{"revision":2,"changes":[
            {"change":"text","id":"r","text":" thought"},
            {"change":"text","id":"a","text":" answer"}
        ]}})");
        const auto live = open.chat->lines();
        QCOMPARE(line(live, QStringLiteral("reasoning")).value(QStringLiteral("text")).toString(), QStringLiteral("One thought"));
        QCOMPARE(line(live, QStringLiteral("answer")).value(QStringLiteral("text")).toString(), QStringLiteral("An answer"));
        frame(R"({"update":{"revision":3,"changes":[
            {"change":"item","item":{"id":"r","at":1,"body":{"kind":"reasoning","text":"One thought"}}},
            {"change":"state","state":"idle"}
        ],"outline":{"from":0,"rows":[{"item":0,"work":{"steps":0,"decisions":0,"helpers":0,"failed":0,"asking":false,"ms":0,"batches":[]}},
            {"item":2},{"item":1},{"item":3},{"item":2,"end":{"how":"done","ms":0,"separate":true}}]}}})");
        const auto settled = open.chat->lines();
        QCOMPARE(line(settled, QStringLiteral("answer")).value(QStringLiteral("text")).toString(), QStringLiteral("An answer"));
        QCOMPARE(line(settled, QStringLiteral("canvasFile")).value(QStringLiteral("key")).toString(), QStringLiteral("/shown/report.md"));
        QCOMPARE(line(settled, QStringLiteral("sources")).value(QStringLiteral("sources")).toList().size(), 1);
    }

    void commandPreviewAndPlanGrowIndependentlyWithoutSplittingEmoji()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
            {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
             "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
            {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":"α"}}}}
        ],"rows":[{"item":0,"work":{"steps":1,"decisions":0,"helpers":0,"failed":0,"asking":false,"ms":0,"batches":[]}},{"item":1,"live":true}]}})");
        frame(R"({"update":{"revision":2,"changes":[
            {"change":"toolText","id":"c","text":"🧑β","clip":{"head":3,"tail":3,"separator":"\n…\n"}},
            {"change":"toolText","id":"p","text":"β"}
        ]}})");
        const auto rows = open.chat->lines();
        const auto steps = line(rows, QStringLiteral("work")).value(QStringLiteral("railEntries")).toList();
        QCOMPARE(steps.size(), 1);
        const auto detail = steps.first().toMap().value(QStringLiteral("detail")).toMap();
        QCOMPARE(detail.value(QStringLiteral("output")).toString(), QStringLiteral("🙂a\n…\n🧑β"));
        QCOMPARE(detail.value(QStringLiteral("command")).toString(), QStringLiteral("list"));
        QVERIFY(detail.value(QStringLiteral("background")).toBool());
        QCOMPARE(line(rows, QStringLiteral("plan")).value(QStringLiteral("text")).toString(), QStringLiteral("αβ"));
    }

    void hiddenStreamsReopenLikeAFreshSnapshotAndKeepTheChosenStepOpen()
    {
        OpenChat open;
        const auto show = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        const auto tools = [](const QString& first, const QString& second, const QString& plan) {
            const auto command = [](const QString& id, const QString& output) {
                const QJsonObject detail { { QStringLiteral("kind"), QStringLiteral("command") },
                    { QStringLiteral("command"), id }, { QStringLiteral("output"), output } };
                const QJsonObject tool { { QStringLiteral("name"), id }, { QStringLiteral("kind"), QStringLiteral("command") },
                    { QStringLiteral("state"), QStringLiteral("running") }, { QStringLiteral("detail"), detail } };
                return item(id, { { QStringLiteral("kind"), QStringLiteral("tool") }, { QStringLiteral("tool"), tool } });
            };
            const QJsonObject detail { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("text"), plan } };
            const QJsonObject tool { { QStringLiteral("name"), QStringLiteral("plan") }, { QStringLiteral("kind"), QStringLiteral("plan") },
                { QStringLiteral("state"), QStringLiteral("running") }, { QStringLiteral("detail"), detail } };
            return QJsonArray { command(QStringLiteral("a"), first), command(QStringLiteral("b"), second),
                item(QStringLiteral("p"), { { QStringLiteral("kind"), QStringLiteral("tool") }, { QStringLiteral("tool"), tool } }) };
        };
        const auto working = QStringLiteral("working");
        const auto rows = QJsonDocument::fromJson(R"([{"item":0,"rest":[{"start":1,"end":2}],
            "work":{"steps":2,"decisions":0,"helpers":0,"failed":0,"asking":false,"ms":0,"batches":[]}},{"item":2,"live":true}])").array();
        show(snapshot(2, working, tools({}, QStringLiteral("two"), QStringLiteral("Start")), {}, rows));
        auto* prose = open.chat->prose(QStringLiteral("p"));
        QVERIFY(prose);
        open.chat->ensureOpen(QStringLiteral("b"));
        open.chat->watch(false);
        open.chat->unwatch();
        const auto before = open.chat->lines();
        show(R"({"update":{"revision":3,"changes":[{"change":"toolText","id":"b","text":"!"},
            {"change":"toolText","id":"p","text":" here"},{"change":"toolText","id":"a","text":"one"}]}})");
        show(R"({"update":{"revision":4,"changes":[{"change":"toolText","id":"b","text":"!"}]}})");
        QCOMPARE(open.chat->lines(), before);
        open.chat->watch();
        open.chat->unwatch(false);
        QCOMPARE(open.chat->prose(QStringLiteral("p")), prose);
        QVERIFY(open.chat->opened().contains(QStringLiteral("b")));
        const auto streamed = open.chat->lines();
        QVERIFY(streamed != before);
        show(snapshot(4, working, tools(QStringLiteral("one"), QStringLiteral("two!!"), QStringLiteral("Start here")), {}, rows));
        QCOMPARE(open.chat->lines(), streamed);
    }

    void aCancelledPictureNeverReachesTheView()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        kodosi::ChatImages images(open.chats);
        const auto name = QStringLiteral("picture-0a1b2c3d4e5f6a7b.jpg");
        const auto ask = [&](const QString& copy) {
            return std::unique_ptr<QQuickImageResponse>(images.requestImageResponse(test::id(1) + u'/' + copy + u'/' + name, {}));
        };
        const auto requests = [&open] {
            QCoreApplication::sendPostedEvents(&open.chats, QEvent::MetaCall);
            return open.commands.of(QStringLiteral("chat.picture"));
        };
        const auto early = ask(QStringLiteral("small"));
        QSignalSpy skipped(early.get(), &QQuickImageResponse::finished);
        early->cancel();
        QVERIFY(requests().isEmpty());
        QCoreApplication::sendPostedEvents(early.get(), QEvent::MetaCall);
        QCOMPARE(skipped.count(), 1);

        const auto late = ask(QStringLiteral("full"));
        QSignalSpy finished(late.get(), &QQuickImageResponse::finished);
        const auto sent = requests();
        QCOMPARE(sent.size(), 1);
        const auto request = sent.first();
        QCOMPARE(request.value(QStringLiteral("pipe")).toString(), open.pipe);
        QCOMPARE(request.value(QStringLiteral("name")).toString(), name);
        QVERIFY(!request.value(QStringLiteral("small")).toBool());
        late->cancel();
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") }, { QStringLiteral("operation"), QStringLiteral("chat.picture") },
            { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
            { QStringLiteral("file"), QStringLiteral(KODOSI_PICTURE_FIXTURES "/photo.jpg") } });
        QCoreApplication::sendPostedEvents(late.get(), QEvent::MetaCall);
        QCOMPARE(finished.count(), 1);
        QVERIFY(late->textureFactory() == nullptr);
    }

    void aStandaloneMessageNeverTakesInkFromTheDraft()
    {
        OpenChat open;
        auto* chat = open.chat;
        auto initial = QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object().value(QStringLiteral("snapshot")).toObject();
        initial.insert(QStringLiteral("facts"), QJsonObject { { QStringLiteral("agent"), QStringLiteral("codex") } });
        open.frame({ { QStringLiteral("snapshot"), initial } });
        chat->write(QStringLiteral("Sketch"));
        const auto ink = QString::fromLatin1(kodosi::pngBytes(shot()).toBase64());
        QVERIFY(!chat->canAddInk(QStringLiteral("not ink")));
        QVERIFY(chat->canAddInk(ink));
        QCOMPARE(chat->preparing(), 0);
        QVERIFY(chat->addInk(ink));
        QVERIFY(!chat->canAddInk(ink));
        QVERIFY(open.prepared());
        QVERIFY(open.commands.of(QStringLiteral("chat.send")).isEmpty());
        chat->sendAlone(QStringLiteral("Just words"), QStringLiteral("codex"), test::id(2), [](bool) {});
        const auto sent = open.commands.of(QStringLiteral("chat.send"));
        QCOMPARE(sent.size(), 1);
        QVERIFY(!sent.first().contains(QStringLiteral("pictures")));
        QCOMPARE(chat->pictures().size(), 1);
        QCOMPARE(chat->draft(), QStringLiteral("Sketch"));
    }

    void aNewConversationCannotSendAnEarlierAttachment()
    {
        OpenChat open;
        QTemporaryDir folder;
        const auto notes = folder.filePath(QStringLiteral("private.txt"));
        QFile file(notes);
        QVERIFY(file.open(QIODevice::WriteOnly));
        file.write("Only for the first conversation");
        file.close();
        open.conversation(u'a', 7);
        open.chat->addFiles({ QUrl::fromLocalFile(notes) });
        open.conversation(u'a', 8);
        QCOMPARE(open.chat->files().size(), 1);
        open.chat->addFiles({ shotFile(folder, QStringLiteral("old.png"), "PNG") });
        open.conversation(u'b', 9);
        QVERIFY(open.chat->files().isEmpty());
        QVERIFY(open.chat->pictures().isEmpty());
        QVERIFY(!open.chat->submit());
        QVERIFY(open.commands.of(QStringLiteral("chat.send")).isEmpty());
        QVERIFY(file.exists());
    }

    void aMessageTakesTheFilesOfTheDraftOnceTheRuntimeHasItAndAnAnswerToTheAgentLeavesThemThere()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        QTemporaryDir folder;
        const auto png = shotFile(folder, QStringLiteral("shot.png"), "PNG");
        const auto bmp = shotFile(folder, QStringLiteral("shot.bmp"), "BMP");
        QImage photo(2400, 1600, QImage::Format_RGB32);
        photo.fill(Qt::darkCyan);
        QVERIFY(photo.save(folder.filePath(QStringLiteral("photo.jpg")), "JPEG"));
        const auto written = [&folder](const QString& name, const QByteArray& bytes) {
            QFile file(folder.filePath(name));
            return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size() ? file.fileName() : QString {};
        };
        const auto notes = written(QStringLiteral("notes.txt"), "No picture here");
        const auto broken = written(QStringLiteral("broken.png"), "No picture here either");
        QVERIFY(!notes.isEmpty() && !broken.isEmpty());

        chat->addFiles({ png, bmp, QUrl::fromLocalFile(folder.filePath(QStringLiteral("photo.jpg"))), QUrl::fromLocalFile(notes),
            QUrl::fromLocalFile(broken), QUrl(QStringLiteral("https://kodosi.com/shot.png")) });
        QCOMPARE(chat->preparing(), 4);
        QCOMPARE(chat->files().size(), 1);
        QCOMPARE(chat->refusal(), QStringLiteral("Kodosi cannot read this file."));
        chat->setDraft(QStringLiteral("Look"));
        QVERIFY(!chat->submit());
        QVERIFY(open.prepared());
        QCOMPARE(chat->pictures().size(), 3);
        QCOMPARE(chat->files().size(), 2);
        QCOMPARE(chat->files().first().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("notes.txt"));
        QVERIFY(chat->pictures().first().toMap().value(QStringLiteral("thumbnail")).toString().startsWith(QStringLiteral("data:image/png;base64,")));

        QVERIFY(chat->submit());
        const auto message = open.commands.of(QStringLiteral("chat.send")).last();
        QCOMPARE(message.value(QStringLiteral("pipe")).toString(), open.pipe);
        QCOMPARE(message.value(QStringLiteral("text")).toString(), QStringLiteral("Look"));
        QCOMPARE(message.value(QStringLiteral("files")).toArray(),
            (QJsonArray { QDir::toNativeSeparators(notes), QDir::toNativeSeparators(broken) }));
        const auto pictures = message.value(QStringLiteral("pictures")).toArray();
        QCOMPARE(pictures.size(), 3);
        QFile kept(png.toLocalFile());
        QVERIFY(kept.open(QIODevice::ReadOnly));
        QFile sent(pictures.at(0).toString());
        QVERIFY(sent.open(QIODevice::ReadOnly));
        QCOMPARE(sent.readAll(), kept.readAll());
        for (const auto& [index, size] : { std::pair { 1, shot().size() }, std::pair { 2, QSize(2048, 1365) } }) {
            QImageReader encoded(pictures.at(index).toString());
            QCOMPARE(encoded.format(), QByteArray("jpeg"));
            QCOMPARE(encoded.size(), size);
        }
        QCOMPARE(chat->draft(), QStringLiteral("Look"));
        QCOMPARE(chat->pictures().size(), 3);
        QCOMPARE(chat->files().size(), 2);
        chat->setDraft(QStringLiteral("Look and"));
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") },
            { QStringLiteral("requestId"), message.value(QStringLiteral("requestId")) }, { QStringLiteral("operation"), QStringLiteral("chat.send") } });
        QCOMPARE(chat->draft(), QStringLiteral("and"));
        QVERIFY(chat->pictures().isEmpty());
        QVERIFY(chat->files().isEmpty());
        QVERIFY(chat->refusal().isEmpty());
        QVERIFY(QFile::exists(notes));

        chat->addFiles(QList<QUrl>(9, png));
        QCOMPARE(chat->refusal(), QStringLiteral("A message takes up to 8 files, 32 MB in all."));
        QVERIFY(open.prepared());
        chat->addFiles({ QUrl::fromLocalFile(notes) });
        QVERIFY(chat->files().isEmpty());

        const QJsonObject ask { { QStringLiteral("id"), QStringLiteral("a1") },
            { QStringLiteral("body"), QJsonObject { { QStringLiteral("kind"), QStringLiteral("question") }, { QStringLiteral("questions"), QJsonArray {} } } } };
        open.frame({ { QStringLiteral("update"), QJsonObject { { QStringLiteral("revision"), 2 },
                                                     { QStringLiteral("changes"), QJsonArray { QJsonObject { { QStringLiteral("change"), QStringLiteral("asks") },
                                                                                      { QStringLiteral("asks"), QJsonArray { ask } } } } } } } });
        chat->setDraft({});
        QVERIFY(!chat->submit());
        chat->setDraft(QStringLiteral("Not this way"));
        QVERIFY(chat->submit());
        QCOMPARE(open.sent().value(QStringLiteral("do")).toString(), QStringLiteral("answer"));
        QCOMPARE(chat->pictures().size(), 8);
    }

    void aPhotoOnItsSideGoesUprightWithoutWhereItWasTaken()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        chat->addFiles({ QUrl::fromLocalFile(QStringLiteral(KODOSI_PICTURE_FIXTURES "/photo.jpg")) });
        QVERIFY(open.prepared());
        QCOMPARE(chat->pictures().size(), 1);

        QVERIFY(chat->submit());
        QFile sent(open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("pictures")).toArray().first().toString());
        QVERIFY(sent.open(QIODevice::ReadOnly));
        const auto bytes = sent.readAll();
        QVERIFY(!bytes.contains("Exif"));
        const auto photo = QImage::fromData(bytes);
        QCOMPARE(photo.size(), QSize(16, 32));
        const auto top = photo.pixelColor(8, 2);
        const auto bottom = photo.pixelColor(8, 29);
        QVERIFY(top.red() > top.blue() && bottom.blue() > bottom.red());
    }

    void aLargePictureGoesAsAJpegWhenNothingShowsThroughItAndSmallerWhenSomethingDoes()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        QTemporaryDir folder;
        QRandomGenerator random(7);
        for (const int cover : { 0xFF, 0x7F }) {
            QImage noise(1200, 1200, QImage::Format_ARGB32);
            for (int y = 0; y < noise.height(); ++y) {
                auto* row = reinterpret_cast<QRgb*>(noise.scanLine(y));
                for (int x = 0; x < noise.width(); ++x)
                    row[x] = qRgba(random.bounded(256), random.bounded(256), random.bounded(256), cover);
            }
            const auto path = folder.filePath(QStringLiteral("noise-%1.png").arg(cover));
            QVERIFY(noise.save(path, "PNG"));
            QVERIFY(QFileInfo(path).size() > KODOSI_PICTURE_MAX_BYTES);
            chat->addFiles({ QUrl::fromLocalFile(path) });
        }
        QVERIFY(open.prepared());

        QVERIFY(chat->submit());
        const auto files = open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("pictures")).toArray();
        QCOMPARE(files.size(), 2);
        for (const auto& [index, format] : { std::pair { 0, QByteArray("jpeg") }, std::pair { 1, QByteArray("png") } }) {
            const auto file = files.at(index).toString();
            QVERIFY(QFileInfo(file).size() <= KODOSI_PICTURE_MAX_BYTES);
            QImageReader sent(file);
            QCOMPARE(sent.format(), format);
            if (format == "png")
                QVERIFY(sent.size().width() < 1200);
        }
    }

    void aLateReceiptKeepsTheNextDraftAndItsIndentation()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        const auto send = [&open](const QString& next, const QString& expected, bool replace = false) {
            open.chat->setDraft(QStringLiteral("Look"));
            QVERIFY(open.chat->submit());
            const auto message = open.commands.of(QStringLiteral("chat.send")).last();
            if (replace)
                open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"reset","destination":"other"}]}})").object());
            open.chat->setDraft(next);
            open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") },
                { QStringLiteral("requestId"), message.value(QStringLiteral("requestId")) }, { QStringLiteral("operation"), QStringLiteral("chat.send") } });
            QCOMPARE(open.chat->draft(), expected);
        };
        send(QStringLiteral("Look and"), QStringLiteral("and"));
        send(QStringLiteral("Look  indented"), QStringLiteral("  indented"));
        send(QStringLiteral("Look\n\tcode"), QStringLiteral("\n\tcode"));
        send(QStringLiteral("A new draft"), QStringLiteral("A new draft"));
        send(QStringLiteral("Look again"), QStringLiteral("Look again"), true);
    }

    void aFailedSendToTheSameConversationKeepsItsWordsPicturesAndId()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.conversation(u'a', 7);
        QTemporaryDir folder;
        chat->addFiles({ shotFile(folder, QStringLiteral("shot.png"), "PNG") });
        QVERIFY(open.prepared());
        chat->setDraft(QStringLiteral("What is on it?"));
        const auto failed = [&open](bool refused = false) {
            const auto message = open.commands.of(QStringLiteral("chat.send")).last();
            open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") },
                { QStringLiteral("requestId"), message.value(QStringLiteral("requestId")) }, { QStringLiteral("operation"), QStringLiteral("chat.send") },
                { QStringLiteral("refused"), refused },
                { QStringLiteral("message"), QStringLiteral("The message did not go out. Send it again.") } });
            return message.value(QStringLiteral("messageId")).toString();
        };

        QVERIFY(chat->submit());
        QVERIFY(chat->sending());
        QVERIFY(!chat->submit());
        QCOMPARE(open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("destination")).toString(), test::id(7));
        open.frame(QJsonDocument::fromJson(update(2, { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") },
            { QStringLiteral("destination"), test::id(8) } } })).object());
        const auto lost = failed();

        QVERIFY(!chat->sending());
        QCOMPARE(chat->draft(), QStringLiteral("What is on it?"));
        QCOMPARE(chat->pictures().size(), 1);
        QCOMPARE(chat->refusal(), QStringLiteral("The message did not go out. Send it again."));
        QVERIFY(chat->submit());
        QCOMPARE(open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("destination")).toString(), test::id(8));
        QCOMPARE(failed(true), lost);
        QVERIFY(chat->submit());
        const auto retried = failed();
        QVERIFY(retried != lost);
        QCOMPARE(chat->pictures().size(), 1);
        chat->setDraft(QStringLiteral("What is on it now?"));
        QVERIFY(chat->submit());
        QVERIFY(failed() != retried);
    }

    void aPasteTakesCopiedFilesOrAPictureBeforeTheWordsThatCameWithThem()
    {
        OpenChat open;
        QByteArray png;
        QBuffer buffer(&png);
        buffer.open(QIODevice::WriteOnly);
        shot().save(&buffer, "PNG");
        auto* copied = new QMimeData;
        copied->setData(QStringLiteral("image/png"), png);
        copied->setText(QStringLiteral("https://kodosi.com/shot.png"));
        QGuiApplication::clipboard()->setMimeData(copied);
        QVERIFY(open.chat->pasteFiles());
        QVERIFY(open.prepared());

        QTemporaryDir folder;
        QFile notes(folder.filePath(QStringLiteral("notes.txt")));
        QVERIFY(notes.open(QIODevice::WriteOnly) && notes.write("Words in a file") > 0);
        notes.close();
        auto* files = new QMimeData;
        files->setUrls({ QUrl::fromLocalFile(notes.fileName()) });
        files->setText(notes.fileName());
        QGuiApplication::clipboard()->setMimeData(files);
        QVERIFY(open.chat->pasteFiles());
        QCOMPARE(open.chat->files().size(), 1);

        QGuiApplication::clipboard()->setText(QStringLiteral("Only words"));
        QVERIFY(!open.chat->pasteFiles());
        QCOMPARE(open.chat->preparing(), 0);
        QCOMPARE(open.chat->pictures().size(), 1);
        QCOMPARE(open.chat->files().size(), 1);
    }

};

QTEST_MAIN(TerminalChatTest)
#include "tst_terminal_chat.moc"
