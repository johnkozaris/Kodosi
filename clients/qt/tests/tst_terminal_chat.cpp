#include "SessionFixture.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/chat/SessionChats.hpp"

#include <kodosi_runtime.h>

#include <QDir>
#include <QFile>
#include <QImage>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <utility>

using namespace Qt::StringLiterals;

namespace {
QJsonObject json(const QByteArray& text)
{
    return QJsonDocument::fromJson(text).object();
}

QJsonObject plan(const QString& id, const QString& text)
{
    return { { u"id"_s, id }, { u"body"_s, QJsonObject { { u"kind"_s, u"plan"_s }, { u"text"_s, text }, { u"choices"_s, QJsonArray { u"go"_s } } } } };
}

const QVariantMap approve { { u"kind"_s, u"plan"_s }, { u"choice"_s, u"go"_s } };

QUrl fileWith(const QTemporaryDir& folder, const QString& name, const QByteArray& bytes)
{
    QFile file(folder.filePath(name));
    return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size() ? QUrl::fromLocalFile(file.fileName()) : QUrl {};
}

QByteArray shot()
{
    QImage picture(300, 200, QImage::Format_RGB32);
    picture.fill(Qt::darkCyan);
    return kodosi::pngBytes(picture);
}

QString answerIn(const kodosi::SessionChat& chat)
{
    for (const auto& line : chat.lines()) {
        if (line.toMap().value(u"kind"_s) == "answer"_L1)
            return line.toMap().value(u"text"_s).toString();
    }
    return {};
}

struct OpenChat {
    test::Commands commands;
    kodosi::SessionCatalogModel sessions { commands };
    kodosi::CanvasDocuments documents { commands, commands, sessions };
    kodosi::SessionChats chats { commands, documents, sessions };
    kodosi::SessionChat* chat = chats.chat(test::id(1));
    QString pipe;
    int sequence = 0;

    OpenChat() { watch(); }
    void watch()
    {
        chat->watch();
        opened();
    }
    void opened()
    {
        const auto open = commands.last(u"document.open"_s);
        pipe = open["pipe"_L1].toString();
        commands.answer(open);
        commands.say(u"document.opened"_s, { { u"pipe"_s, pipe } });
        sequence = 0;
    }
    void frame(const QJsonObject& value)
    {
        commands.say(u"document.frame"_s, { { u"pipe"_s, pipe }, { u"sequence"_s, sequence++ }, { u"more"_s, false },
                                              { u"data"_s, QString::fromLatin1(QJsonDocument(value).toJson(QJsonDocument::Compact).toBase64()) } });
    }
    /// The conversation as the host knows it.
    void show(int destination = 7, const QJsonArray& asks = {}, const QJsonObject& more = {})
    {
        frame({ { u"snapshot"_s, test::with({ { u"destination"_s, test::id(destination) }, { u"revision"_s, 1 }, { u"state"_s, u"idle"_s },
                                                { u"facts"_s, QJsonObject {} }, { u"items"_s, QJsonArray {} }, { u"rows"_s, QJsonArray {} },
                                                { u"asks"_s, asks } }, more) } });
    }
    /// The same, with the unsent message that this computer kept for it.
    void showKept(QChar key, int destination, const QString& draft = {}, bool literal = false, const QJsonArray& asks = {})
    {
        const auto name = key.isNull() ? QJsonValue() : QJsonValue(QString(64, key));
        if (!draft.isEmpty())
            frame({ { u"draft"_s, QJsonObject { { u"key"_s, name }, { u"draft"_s, QJsonObject { { u"text"_s, draft }, { u"literal"_s, literal } } } } } });
        show(destination, asks, { { u"facts"_s, QJsonObject { { u"draftKey"_s, name }, { u"agent"_s, u"codex"_s } } } });
    }
    void change(int revision, const QJsonObject& change)
    {
        frame({ { u"update"_s, QJsonObject { { u"revision"_s, revision }, { u"changes"_s, QJsonArray { change } } } } });
    }
    void closeQuestions(int revision = 2) { change(revision, { { u"change"_s, u"asks"_s }, { u"asks"_s, QJsonArray {} } }); }
    void reply(const QString& words)
    {
        chat->setDraft(words);
        QVERIFY(chat->submit());
    }
    [[nodiscard]] quint32 question() const { return chat->ask().value(u"version"_s).toUInt(); }
    [[nodiscard]] QJsonObject sent() const
    {
        return json(QByteArray::fromBase64(commands.last(u"document.send"_s)["data"_L1].toString().toLatin1()));
    }
    [[nodiscard]] QJsonObject message() const { return commands.last(u"chat.send"_s); }
    [[nodiscard]] bool prepared() const
    {
        return QTest::qWaitFor([this] { return chat->attachments()->preparing() == 0; });
    }
};
}

class TerminalChatTest final : public QObject {
    Q_OBJECT

private slots:
    void wordsOfAnyoneNeverBecomeMarkup()
    {
        kodosi::ChatProse prose;
        QString said;
        for (const auto& part : prose.said(u"<b>hi</b> `a<b>` [docs](https://kodosi.com/a?b=1&c=2) ~/notes.md"_s, {}))
            said += part.toMap().value(u"html"_s).toString();
        kodosi::ProseReading reading;
        reading.read(u"**<b>** [docs](https://kodosi.com/a?b=1&c=2)\n`src/main.rs`"_s, u"/home/ana/kodosi"_s);
        QString answered;
        for (const auto& block : reading.values())
            answered += block.toMap().value(u"html"_s).toString();
        for (const auto& html : { said, answered }) {
            QVERIFY(html.contains(u"&lt;b&gt;"_s));
            QVERIFY(html.contains(u"href=\"https://kodosi.com/a?b=1&amp;c=2\""_s));
        }
        QVERIFY(!said.contains(u"href=\"~/notes.md\""_s));
        QVERIFY(answered.contains(u"href=\"file:///home/ana/kodosi/src/main.rs\""_s));
    }

    void aConversationReadsAsTheRuntimeRecordedIt()
    {
        OpenChat open;
        QFile replay(QStringLiteral(KODOSI_CHAT_FIXTURES "/replies.jsonl"));
        QVERIFY(replay.open(QIODevice::ReadOnly));
        QList<qsizetype> answers;
        while (!replay.atEnd()) {
            open.frame(json(replay.readLine()));
            answers.append(std::ranges::count_if(
                open.chat->lines(), [](const QVariant& line) { return line.toMap().value(u"kind"_s) == "answer"_L1; }));
        }
        QCOMPARE(answers, (QList<qsizetype> { answers.first(), 2, 3, 3, 1 }));

        const auto tool = [](const QString& id, const QString& kind, const QJsonObject& detail) {
            return QJsonObject { { u"id"_s, id }, { u"at"_s, 1 }, { u"body"_s, QJsonObject { { u"kind"_s, u"tool"_s },
                { u"tool"_s, QJsonObject { { u"name"_s, kind }, { u"kind"_s, kind }, { u"state"_s, u"running"_s },
                                 { u"detail"_s, test::with(detail, { { u"kind"_s, kind } }) } } } } } };
        };
        open.show(7, {}, { { u"state"_s, u"working"_s }, { u"items"_s, QJsonArray { tool(u"p"_s, u"plan"_s, { { u"text"_s, u"🙂a middle"_s } }) } },
                             { u"rows"_s, QJsonArray { QJsonObject { { u"item"_s, 0 }, { u"live"_s, true } } } } });
        open.change(2, { { u"change"_s, u"toolText"_s }, { u"id"_s, u"p"_s }, { u"text"_s, u"🧑β"_s },
                           { u"clip"_s, QJsonObject { { u"head"_s, 3 }, { u"tail"_s, 3 }, { u"separator"_s, u"\n…\n"_s } } } });
        QCOMPARE(open.chat->lines().last().toMap().value(u"text"_s).toString(), u"🙂a\n…\n🧑β"_s);
    }

    void aGapOrANewHostOpensTheConversationAgainAndRepeatsNothing()
    {
        OpenChat open;
        const auto words = QJsonObject { { u"id"_s, u"t"_s }, { u"at"_s, 1 },
            { u"body"_s, QJsonObject { { u"kind"_s, u"text"_s }, { u"text"_s, u"Hel"_s }, { u"live"_s, true } } } };
        open.show(7, {}, { { u"items"_s, QJsonArray { words } }, { u"rows"_s, QJsonArray { QJsonObject { { u"item"_s, 0 }, { u"live"_s, true } } } } });
        open.change(2, { { u"change"_s, u"text"_s }, { u"id"_s, u"t"_s }, { u"text"_s, u"lo"_s } });
        QCOMPARE(answerIn(*open.chat), u"Hello"_s);
        open.chat->setDraft(u"Still editing"_s);
        open.change(4, { { u"change"_s, u"text"_s }, { u"id"_s, u"t"_s }, { u"text"_s, u"?"_s } });
        QCOMPARE(open.commands.count(u"document.open"_s), 2);
        QVERIFY(!open.chat->canWrite());
        QCOMPARE(answerIn(*open.chat), u"Hello"_s);
        open.commands.refuse(open.commands.last(u"document.open"_s), u"Gone"_s);
        open.chats.reopenWatched();
        open.chats.reopenWatched();
        QCOMPARE(open.commands.count(u"document.open"_s), 3);
        QCOMPARE(open.chat->draft(), u"Still editing"_s);
        QVERIFY(open.commands.of(u"chat.send"_s).isEmpty());
    }

    void anUnsentMessageStaysWithItsConversation()
    {
        OpenChat open;
        const auto saved = [&open] {
            const auto last = open.commands.last(u"chat.saveDraft"_s);
            return std::pair(last["key"_L1].toString().left(1), last["draft"_L1]["text"_L1].toString());
        };
        open.chat->write(u"from Notes"_s);
        QVERIFY(open.commands.of(u"chat.saveDraft"_s).isEmpty());
        open.showKept(u'a', 1, u"/plan\n  later"_s, true);
        QCOMPARE(open.chat->draft(), u"/plan\n  later from Notes"_s);
        QVERIFY(open.chat->literalDraft());
        QCOMPARE(saved(), std::pair(u"a"_s, u"/plan\n  later from Notes"_s));

        // An answer that nobody waits for any more joins the message, also when the provider rebuilds the chat.
        open.showKept(u'a', 1, {}, false, { plan(u"a"_s, u"Review"_s) });
        open.chat->setDraft(u"Unfinished answer"_s);
        open.showKept(u'a', 2);
        QCOMPARE(open.chat->draft(), u"/plan\n  later from Notes Unfinished answer"_s);

        // A new conversation without a key starts empty and keeps what is written until its key comes.
        open.showKept({}, 3);
        QVERIFY(open.chat->draft().isEmpty());
        open.chat->setDraft(u"/compact"_s);
        open.showKept(u'b', 3);
        QCOMPARE(open.chat->draft(), u"/compact"_s);
        QVERIFY(!open.chat->literalDraft());
        QCOMPARE(saved(), std::pair(u"b"_s, u"/compact"_s));
        open.showKept(u'a', 1, u"Stored"_s);
        QCOMPARE(open.chat->draft(), u"Stored"_s);

        open.chat->unwatch();
        open.chat->releaseIdleHistory();
        QVERIFY(!open.chat->loaded());
        QCOMPARE(open.chat->draft(), u"Stored"_s);
        QVERIFY(open.commands.of(u"chat.send"_s).isEmpty());
    }

    void anApprovalNamesItsScopeAndAnswersOnlyTheQuestionOnTheScreen()
    {
        OpenChat open;
        const QJsonObject permission { { u"id"_s, u"p"_s }, { u"body"_s, QJsonObject { { u"kind"_s, u"permission"_s },
            { u"tool"_s, QJsonObject { { u"kind"_s, u"command"_s }, { u"name"_s, u"shell"_s }, { u"state"_s, u"asking"_s } } },
            { u"always"_s, QJsonObject { { u"kind"_s, u"rule"_s }, { u"text"_s, u"python3"_s }, { u"session"_s, true } } } } } };
        open.show(7, { permission });
        QCOMPARE(open.chat->ask().value(u"always"_s).toString(), u"python3"_s);
        QVERIFY(open.chat->ask().value(u"sessionOnly"_s).toBool());

        open.show(7, { plan(u"a"_s, u"Read the report"_s), plan(u"b"_s, u"Write"_s) });
        const auto first = open.question();
        open.show(7, { plan(u"a"_s, u"Publish the report"_s), plan(u"b"_s, u"Write"_s) });
        open.chat->answer(first, approve);
        QVERIFY(open.commands.of(u"document.send"_s).isEmpty());
        const auto current = open.question();
        open.chat->answer(current, approve);
        open.chat->answer(current, approve);
        QCOMPARE(open.commands.count(u"document.send"_s), 1);
        QCOMPARE(open.sent()["ask"_L1].toString(), u"a"_s);
        open.reply(u"Only read"_s);
        QCOMPARE(open.sent()["ask"_L1].toString(), u"b"_s);
        QVERIFY(open.chat->waitingForAgent());

        const auto form = [](const QString& title) {
            return QJsonObject { { u"id"_s, u"form"_s }, { u"body"_s, QJsonObject { { u"kind"_s, u"question"_s },
                { u"questions"_s, QJsonArray { QJsonObject { { u"question"_s, title }, { u"options"_s, QJsonArray {} } } } } } } };
        };
        open.show(7, { form(u"Where?"_s) });
        const auto where = open.question();
        open.chat->pick(where, 0, { u"Zürich"_s });
        open.show(7, { form(u"Where?"_s) });
        QCOMPARE(open.chat->picks().value(u"0"_s).toStringList(), QStringList { u"Zürich"_s });
        open.show(7, { form(u"When?"_s) });
        open.chat->pick(where, 0, { u"stale"_s });
        QVERIFY(open.chat->picks().isEmpty());
        open.chat->pick(open.question(), 0, { u"Tomorrow"_s });
        open.show(8, { form(u"When?"_s) });
        QVERIFY(open.chat->picks().isEmpty());
    }

    void aReplyThatTheAgentDidNotTakeComesBackAtItsQuestion()
    {
        OpenChat open;
        const auto show = [&](const QString& first = u"Read"_s, int destination = 7) {
            open.show(destination, { plan(u"first"_s, first), plan(u"second"_s, u"Write"_s) });
        };
        show();
        open.reply(u"Wait"_s);
        open.reply(u"Do not write"_s);
        show();
        QCOMPARE(open.chat->draft(), u"Wait"_s);
        QVERIFY(open.chat->unconfirmed());
        QCOMPARE(open.commands.count(u"document.send"_s), 2);
        QVERIFY(open.chat->submit());
        QCOMPARE(open.chat->draft(), u"Do not write"_s);
        QVERIFY(open.chat->submit());
        open.chat->setDraft(u"My newer draft"_s);
        show();
        QCOMPARE(open.chat->draft(), u"Wait"_s);
        open.closeQuestions();
        QCOMPARE(open.chat->draft(), u"My newer draft"_s);
        open.chat->setDraft({});

        show();
        open.reply(u"For the old plan"_s);
        show(u"Publish"_s);
        QVERIFY(open.chat->draft().isEmpty());
        open.reply(u"For this conversation"_s);
        show(u"Publish"_s, 8);
        QVERIFY(open.chat->draft().isEmpty());

        show();
        open.reply(u"Check"_s);
        open.frame({ { u"answerRejected"_s, u"first"_s } });
        QCOMPARE(open.chat->draft(), u"Check"_s);
        QCOMPARE(open.chat->ask().value(u"id"_s).toString(), u"first"_s);
        open.chat->setDraft(u"Edit"_s);
        open.frame({ { u"answerRejected"_s, u"first"_s } });
        QCOMPARE(open.chat->draft(), u"Edit"_s);
        open.chat->unwatch();
        open.chat->releaseIdleHistory();
        open.watch();
        open.show();
        QCOMPARE(open.chat->draft(), u"Edit"_s);
    }

    void wordsUnderAQuestionBecomeTheMessageWhenTheyWereNotSent()
    {
        OpenChat open;
        const auto ask = [&] { open.show(7, { plan(u"a"_s, u"Publish the report"_s) }); };
        ask();
        open.chat->setDraft(u"Use the staging database"_s);
        open.chat->answer(open.question(), approve);
        open.show();
        QCOMPARE(open.chat->draft(), u"Use the staging database"_s);
        ask();
        open.chat->setDraft(u"Run the linter first"_s);
        open.show();
        QCOMPARE(open.chat->draft(), u"Use the staging database Run the linter first"_s);

        open.chat->setDraft({});
        ask();
        open.chat->setDraft(u"Never sent"_s);
        open.commands.code = KODOSI_FFI_BUSY;
        QVERIFY(!open.chat->submit());
        QVERIFY(open.chat->asking() && !open.chat->canWrite());
        open.commands.code = KODOSI_FFI_OK;
        open.show();
        QCOMPARE(open.chat->draft(), u"Never sent"_s);

        open.show(7, { QJsonObject { { u"id"_s, u"native"_s }, { u"body"_s, QJsonObject { { u"kind"_s, u"terminal"_s } } } } });
        open.chat->setDraft(u"Private"_s);
        const auto answers = open.commands.count(u"document.send"_s);
        QVERIFY(!open.chat->submit());
        QCOMPARE(open.commands.count(u"document.send"_s), answers);
        open.closeQuestions();
        QCOMPARE(open.chat->draft(), u"Private"_s);
    }

    void whatAPersonDoesGoesToTheConversationThatTheySee()
    {
        OpenChat open;
        open.show(3, {}, { { u"revision"_s, 7 }, { u"state"_s, u"working"_s },
                             { u"peers"_s, QJsonArray { QJsonObject { { u"terminal"_s, u"other"_s }, { u"name"_s, u"Review"_s }, { u"agent"_s, u"codex"_s } } } } });
        open.chat->stop();
        QCOMPARE(open.sent()["destination"_L1].toString(), test::id(3));
        QCOMPARE(open.sent()["revision"_L1].toInt(), 7);
        QVERIFY(!open.chat->handOff(u"removed"_s));
        QVERIFY(open.chat->handOff(u"other"_s));
        QCOMPARE(open.sent()["destination"_L1].toString(), test::id(3));

        const auto words = u"/review"_s;
        open.chat->setDraft(words);
        open.chat->write(words, true);
        open.chat->setDraft(words);
        QVERIFY(open.chat->submit());
        QCOMPARE(open.message()["destination"_L1].toString(), test::id(3));
        QCOMPARE(open.message()["text"_L1].toString(), words);
        QVERIFY(open.message()["literal"_L1].toBool());
        const auto message = open.message();
        open.show(4);
        open.commands.refuse(message, u"The message did not go out."_s);
        QVERIFY(open.chat->submit());
        QCOMPARE(open.message()["destination"_L1].toString(), test::id(4));
    }

    void aMessageThatFailsKeepsItsWordsPicturesAndId()
    {
        OpenChat open;
        QTemporaryDir folder;
        open.showKept(u'a', 7);
        open.chat->attachments()->addFiles({ fileWith(folder, u"shot.png"_s, shot()) });
        QVERIFY(open.prepared());
        const auto fail = [&open](const QString& cause = {}) {
            open.commands.refuse(open.message(), u"The message did not go out."_s, cause);
            return open.message()["messageId"_L1].toString();
        };
        open.reply(u"What is on it?"_s);
        QVERIFY(open.chat->sending() && !open.chat->submit());
        const auto first = fail();
        QCOMPARE(open.chat->draft(), u"What is on it?"_s);
        QCOMPARE(open.chat->attachments()->pictures().size(), 1);
        QCOMPARE(open.chat->refusal(), u"The message did not go out."_s);
        // Nobody knows if the first one went out, so the same message keeps its id. One that surely did not go out is a new one.
        QVERIFY(open.chat->submit());
        QCOMPARE(fail(u"notSent"_s), first);
        QVERIFY(open.chat->submit());
        const auto second = fail();
        QVERIFY(second != first);
        open.reply(u"What is on it now?"_s);
        QVERIFY(fail() != second);
    }

    void aReceiptTakesOnlyTheWordsThatWereSent()
    {
        OpenChat open;
        open.show();
        const auto send = [&open](const QString& next, bool elsewhere = false) {
            open.reply(u"Look"_s);
            const auto message = open.message();
            if (elsewhere)
                open.change(2, { { u"change"_s, u"reset"_s }, { u"destination"_s, u"other"_s } });
            open.chat->setDraft(next);
            open.commands.answer(message);
            return open.chat->draft();
        };
        QCOMPARE(send(u"Look and"_s), u"and"_s);
        QCOMPARE(send(u"Look /review"_s), u"/review"_s);
        QVERIFY(open.chat->literalDraft());
        QCOMPARE(send(u"Look\n\tcode"_s), u"\n\tcode"_s);
        QCOMPARE(send(u"A new draft"_s), u"A new draft"_s);
        QCOMPARE(send(u"Look again"_s, true), u"Look again"_s);
    }

    void theFilesOfADraftGoWithItOnceAndWithNothingElse()
    {
        OpenChat open;
        auto* attachments = open.chat->attachments();
        QTemporaryDir folder;
        open.showKept(u'a', 7);
        const auto notes = fileWith(folder, u"notes.txt"_s, "No picture here");
        attachments->addFiles({ fileWith(folder, u"shot.png"_s, shot()), notes, QUrl(u"https://kodosi.com/shot.png"_s) });
        QCOMPARE(open.chat->refusal(), u"Kodosi cannot read this file."_s);
        open.chat->setDraft(u"Look"_s);
        QVERIFY(!open.chat->submit());
        QVERIFY(open.prepared());
        open.chat->sendAlone(u"Just words"_s, u"codex"_s, test::id(2), [](bool) { });
        QCOMPARE(open.commands.count(u"chat.send"_s), 1);
        QVERIFY(!open.message().contains("pictures"_L1) && !open.message().contains("files"_L1));

        open.showKept(u'a', 7, {}, false, { plan(u"a"_s, u"Publish"_s) });
        open.reply(u"Not this way"_s);
        QCOMPARE(open.sent()["do"_L1].toString(), u"answer"_s);
        open.closeQuestions();
        QCOMPARE(attachments->pictures().size(), 1);

        open.reply(u"Look"_s);
        const auto message = open.message();
        QCOMPARE(message["files"_L1].toArray(), QJsonArray { QDir::toNativeSeparators(notes.toLocalFile()) });
        QFile sent(message["pictures"_L1][0].toString());
        QVERIFY(sent.open(QIODevice::ReadOnly));
        QCOMPARE(sent.readAll(), shot());
        open.commands.answer(message);
        QVERIFY(attachments->empty() && QFile::exists(notes.toLocalFile()));

        attachments->addFiles({ notes });
        open.showKept(u'b', 9);
        QVERIFY(attachments->empty() && !open.chat->submit());
        attachments->addFiles(QList<QUrl>(KODOSI_MESSAGE_MAX_FILES + 1, fileWith(folder, u"shot.png"_s, shot())));
        QVERIFY(open.prepared());
        QCOMPARE(attachments->pictures().size(), KODOSI_MESSAGE_MAX_FILES);
    }

    void aPhotoGoesUprightAndWithoutWhereItWasTaken()
    {
        OpenChat open;
        open.show();
        open.chat->attachments()->addFiles({ QUrl::fromLocalFile(QStringLiteral(KODOSI_PICTURE_FIXTURES "/photo.jpg")) });
        QVERIFY(open.prepared());
        QVERIFY(open.chat->submit());
        QFile sent(open.message()["pictures"_L1][0].toString());
        QVERIFY(sent.open(QIODevice::ReadOnly));
        const auto bytes = sent.readAll();
        QVERIFY(!bytes.contains("Exif"));
        QCOMPARE(QImage::fromData(bytes).size(), QSize(16, 32));
    }
};

QTEST_MAIN(TerminalChatTest)
#include "tst_terminal_chat.moc"
