#include "presentation/SessionChat.hpp"
#include "presentation/AgentLauncherModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/ChatProse.hpp"
#include "presentation/ChatWords.hpp"
#include "presentation/Link.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QClipboard>
#include <QCoreApplication>
#include <QDateTime>
#include <QDebug>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QImageReader>
#include <QJsonDocument>
#include <QLocale>
#include <QMimeData>
#include <QMimeDatabase>
#include <QSet>
#include <QThreadPool>
#include <QUuid>

#include <kodosi_runtime.h>

#include <algorithm>
#include <memory>
#include <numeric>
#include <utility>

namespace kodosi {
namespace {
constexpr qsizetype mostChangeLines = 40;
constexpr qsizetype mostAskLines = 14;
constexpr int thumbnailPixels = 144;

QString tooManyFiles()
{
    return SessionChat::tr("A message takes up to %1 files, %2 MB in all.")
        .arg(KODOSI_MESSAGE_MAX_FILES)
        .arg(KODOSI_MESSAGE_MAX_BYTES >> 20);
}

QImage smallPicture(QIODevice& file)
{
    QImageReader reader(&file);
    reader.setAutoTransform(true);
    const auto size = reader.size();
    if (size.width() > thumbnailPixels && size.height() > thumbnailPixels)
        reader.setScaledSize(size.scaled(thumbnailPixels, thumbnailPixels, Qt::KeepAspectRatioByExpanding));
    return reader.read();
}

QString thumbnail(const QImage& picture)
{
    const auto side = std::min(picture.width(), picture.height());
    auto square = picture.copy((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
    if (side > thumbnailPixels)
        square = square.scaled(thumbnailPixels, thumbnailPixels, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
    return QStringLiteral("data:image/png;base64,") + QString::fromLatin1(pngBytes(square).toBase64());
}

/// Two pieces of a draft as one, with a space between them where neither brings one.
QString joined(const QString& before, const QString& after)
{
    return before.isEmpty() ? after : after.isEmpty() || before.back().isSpace() ? before + after : before + u' ' + after;
}

QString text(const QJsonObject& object, const char* key)
{
    return object.value(QLatin1StringView(key)).toString();
}

QVariantList shownPictures(const QJsonValue& pictures, const QString& place, const QString& words = {})
{
    QVariantList shown;
    const auto list = pictures.toArray();
    for (qsizetype index = 0; index < list.size(); ++index) {
        const auto picture = list.at(index).toObject();
        shown.append(QVariantMap { { QStringLiteral("id"), place + u'/' + QString::number(index) },
            { QStringLiteral("name"), text(picture, "name") },
            { QStringLiteral("width"), picture.value(QStringLiteral("width")).toInt() },
            { QStringLiteral("height"), picture.value(QStringLiteral("height")).toInt() },
            { QStringLiteral("text"), words } });
    }
    return shown;
}

QJsonObject body(const QJsonObject& item)
{
    return item.value(QStringLiteral("body")).toObject();
}

QStringList fileNames(const QJsonObject& message)
{
    QStringList names;
    for (const auto& file : message.value(QStringLiteral("files")).toArray())
        names.append(text(file.toObject(), "name"));
    return names;
}

QString kindOf(const QJsonObject& item)
{
    return text(body(item), "kind");
}

QJsonObject toolOf(const QJsonObject& item)
{
    return body(item).value(QStringLiteral("tool")).toObject();
}

qint64 at(const QJsonObject& item)
{
    return static_cast<qint64>(item.value(QStringLiteral("at")).toDouble());
}

bool open(const QJsonObject& tool)
{
    const auto state = text(tool, "state");
    return state == QStringLiteral("preparing") || state == QStringLiteral("asking") || state == QStringLiteral("running");
}

QString detailKind(const QJsonObject& tool)
{
    return text(tool.value(QStringLiteral("detail")).toObject(), "kind");
}

enum class WorkMark { Done, Quiet, Failed, Asking };

WorkMark workMark(const QString& state)
{
    if (state == QStringLiteral("asking"))
        return WorkMark::Asking;
    if (state == QStringLiteral("failed"))
        return WorkMark::Failed;
    return state == QStringLiteral("done") ? WorkMark::Done : WorkMark::Quiet;
}

WorkMark workMark(const QJsonObject& tool)
{
    auto mark = workMark(text(tool, "state"));
    if (text(tool, "kind") == QStringLiteral("agent")) {
        const auto children = tool.value(QStringLiteral("detail")).toObject().value(QStringLiteral("children")).toArray();
        for (const auto& child : children)
            mark = std::max(mark, workMark(text(child.toObject(), "state")));
    }
    return mark;
}

QString indicator(WorkMark mark)
{
    switch (mark) {
    case WorkMark::Asking:
        return QStringLiteral("question");
    case WorkMark::Failed:
        return QStringLiteral("failed");
    case WorkMark::Done:
    case WorkMark::Quiet:
        return {};
    }
    return {};
}

struct Row {
    QString id;
    QString kind;
    qint64 at = 0;
    QJsonObject item;
    QList<QJsonObject> work;
    QJsonObject trail;
    QString text;
    bool live = false;
    QJsonObject close;

    [[nodiscard]] bool agents() const
    {
        if (kind == QStringLiteral("person"))
            return false;
        if (kind == QStringLiteral("note"))
            return text != QStringLiteral("compacted") && text != QStringLiteral("reverted");
        return true;
    }
};

QList<Row> rows(const QList<QJsonObject>& items, const QJsonArray& plan)
{
    QList<Row> rows;
    rows.reserve(plan.size());
    for (const auto& value : plan) {
        const auto line = value.toObject();
        const auto index = line.value(QStringLiteral("item")).toInt(-1);
        if (index < 0 || index >= items.size())
            continue;
        const auto& item = items.at(index);
        auto& row = rows.emplaceBack();
        row.id = text(item, "id");
        row.at = at(item);
        row.kind = kindOf(item);
        row.item = item;
        row.live = line.value(QStringLiteral("live")).toBool();
        row.close = line.value(QStringLiteral("end")).toObject();
        row.trail = line.value(QStringLiteral("work")).toObject();
        if (!row.trail.isEmpty() || row.kind == QStringLiteral("sources")) {
            QList<QJsonObject> members { item };
            for (const auto& span : line.value(QStringLiteral("rest")).toArray()) {
                const auto first = span.toObject().value(QStringLiteral("start")).toInt(-1);
                const auto end = span.toObject().value(QStringLiteral("end")).toInt(-1);
                if (first > index && first < end && end <= items.size())
                    members.append(items.sliced(first, end - first));
            }
            if (!row.trail.isEmpty()) {
                row.kind = QStringLiteral("work");
                row.id.prepend(QStringLiteral("work."));
                row.work = std::move(members);
            } else {
                QJsonArray sources;
                for (const auto& member : std::as_const(members)) {
                    for (const auto& source : body(member).value(QStringLiteral("sources")).toArray())
                        sources.append(source);
                }
                auto content = body(item);
                content.insert(QStringLiteral("sources"), sources);
                row.item.insert(QStringLiteral("body"), content);
            }
        } else if (row.kind == QStringLiteral("note")) {
            row.text = text(body(item).value(QStringLiteral("note")).toObject(), "kind");
        } else if (row.kind == QStringLiteral("text") || row.kind == QStringLiteral("tool")) {
            const auto plan = row.kind == QStringLiteral("tool");
            row.text = text(plan ? toolOf(item).value(QStringLiteral("detail")).toObject() : body(item), "text");
            row.kind = plan ? QStringLiteral("plan") : QStringLiteral("answer");
        }
        if (row.close.value(QStringLiteral("separate")).toBool()) {
            if (row.kind != QStringLiteral("turn"))
                row.id.prepend(QStringLiteral("foot."));
            row.kind = QStringLiteral("end");
        }
    }
    return rows;
}

bool mono(const QString& kind)
{
    static const QSet<QString> code { QStringLiteral("command"), QStringLiteral("read"), QStringLiteral("edit"),
        QStringLiteral("write"), QStringLiteral("search") };
    return code.contains(kind);
}

QVariantList changeLines(const QJsonArray& lines, qsizetype most)
{
    QVariantList shaped;
    for (qsizetype index = 0; index < std::min(lines.size(), most); ++index) {
        const auto line = lines.at(index).toObject();
        shaped.append(QVariantMap { { QStringLiteral("sign"), text(line, "sign") }, { QStringLiteral("text"), text(line, "text") } });
    }
    return shaped;
}

std::pair<QString, bool> offer(const QJsonObject& always)
{
    const auto kind = text(always, "kind");
    if (kind == QStringLiteral("rule"))
        return { text(always, "text"), true };
    if (kind == QStringLiteral("mode"))
        return { ChatWords::mode(text(always, "mode")), false };
    return {};
}

QString planLabel(const QString& choice)
{
    if (choice == QStringLiteral("go"))
        return SessionChat::tr("Approve");
    if (choice == QStringLiteral("ask"))
        return SessionChat::tr("Approve, and ask before each change");
    if (choice == QStringLiteral("edits"))
        return SessionChat::tr("Approve, and allow its edits");
    if (choice == QStringLiteral("auto"))
        return SessionChat::tr("Approve, and use the safety check");
    if (choice == QStringLiteral("alone"))
        return SessionChat::tr("Approve, and ask nothing");
    if (choice == QStringLiteral("helpers"))
        return SessionChat::tr("Approve, and let helpers work alone");
    if (choice == QStringLiteral("leave"))
        return SessionChat::tr("Leave plan mode");
    return {};
}

QVariantMap mention(const QJsonObject& value)
{
    return { { QStringLiteral("name"), text(value, "name") }, { QStringLiteral("agent"), text(value, "agent") } };
}

void insertClose(QVariantMap& line, const QJsonObject& close)
{
    const auto ms = close.value(QStringLiteral("ms")).toInteger();
    line.insert({ { QStringLiteral("end"), text(close, "how") },
        { QStringLiteral("worked"), ms > 0 ? SessionChat::tr("worked for %1").arg(ChatWords::duration(ms)) : QString {} } });
}

void insertMentions(QVariantMap& shown, const QJsonObject& said)
{
    QVariantList named;
    for (const auto& value : said.value(QStringLiteral("mentions")).toArray())
        named.append(mention(value.toObject()));
    shown.insert(QStringLiteral("mentions"), named);
    if (said.value(QStringLiteral("handoff")).isObject())
        shown.insert(QStringLiteral("handoff"), mention(said.value(QStringLiteral("handoff")).toObject()));
}

bool knownItem(const QJsonValue& value)
{
    static const QSet<QString> kinds { QStringLiteral("person"), QStringLiteral("text"), QStringLiteral("tool"),
        QStringLiteral("pictures"), QStringLiteral("turn"), QStringLiteral("note"), QStringLiteral("reasoning"),
        QStringLiteral("canvasFile"), QStringLiteral("sources") };
    const auto item = value.toObject();
    return item.value(QStringLiteral("id")).isString() && item.value(QStringLiteral("at")).isDouble()
        && kinds.contains(kindOf(item));
}

bool knownState(const QJsonValue& value)
{
    static const QSet<QString> states { QStringLiteral("away"), QStringLiteral("idle"), QStringLiteral("working"),
        QStringLiteral("asking") };
    return states.contains(value.toString());
}
}

SessionChat::SessionChat(CanvasDocuments& documents, QString sessionId, QObject* parent)
    : QObject(parent)
    , m_documents(&documents)
    , m_sessionId(std::move(sessionId))
{
    m_aloneWait.setSingleShot(true);
    m_aloneWait.setInterval(8000);
    connect(&m_aloneWait, &QTimer::timeout, this, [this] { finishAlone(false); });
    connect(this, &SessionChat::stateChanged, this, &SessionChat::deliverAlone);
    connect(this, &SessionChat::asksChanged, this, &SessionChat::picksChanged);
}

SessionChat::~SessionChat()
{
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
    clearAttachments();
    removePictureFiles(m_sent.pictures);
}

QString SessionChat::state() const
{
    return m_chat ? m_chat->state : QStringLiteral("away");
}

bool SessionChat::working() const
{
    const auto now = state();
    return now == QStringLiteral("working") || now == QStringLiteral("asking");
}

bool SessionChat::canWrite() const
{
    return m_linked && state() != QStringLiteral("away") && m_draftKey == text(m_chat->facts, "draftKey");
}

bool SessionChat::asking() const
{
    return m_chat && m_current < m_replies.size();
}

bool SessionChat::waitingForAgent() const
{
    return m_chat && !m_replies.isEmpty() && !asking();
}

bool SessionChat::acceptsWords() const
{
    return asking() && kindOf(m_replies.at(m_current).question) != QStringLiteral("terminal");
}

bool SessionChat::unconfirmed() const
{
    return asking() && m_replies.at(m_current).state == Reply::State::Unconfirmed;
}

QVariantMap SessionChat::picks() const
{
    return asking() ? m_replies.at(m_current).picks : QVariantMap {};
}

void SessionChat::pick(quint32 version, int index, const QStringList& values)
{
    if (version != m_askVersion || !m_visible || !asking() || index < 0 || index >= m_ask.value(QStringLiteral("questions")).toList().size())
        return;
    m_replies[m_current].picks.insert(QString::number(index), values);
    emit picksChanged();
}

QString SessionChat::draft() const
{
    return acceptsWords() ? m_replies.at(m_current).words : m_draft.text;
}

void SessionChat::setDraft(const QString& draft)
{
    // TextArea echoes programmatic writes. Only an actual edit makes a literal draft a command.
    if (this->draft() == draft)
        return;
    if (!acceptsWords()) {
        changeDraft({ draft });
        return;
    }
    m_replies[m_current].words = draft;
    emit draftChanged();
}

// Only direct typing can turn a leading slash into a command.
SessionChat::Draft SessionChat::Draft::inserted(const QString& words)
{
    return { words, words.trimmed().startsWith(u'/') };
}

SessionChat::Draft SessionChat::Draft::after(const Draft& sent) const
{
    if (sent.text.isEmpty() || !text.startsWith(sent.text))
        return *this;
    auto start = sent.text.size();
    if (start < text.size() && text.at(start) == u' ' && (start + 1 == text.size() || !text.at(start + 1).isSpace()))
        ++start;
    return inserted(text.sliced(start));
}

QJsonObject SessionChat::Draft::json() const
{
    return { { QStringLiteral("text"), text }, { QStringLiteral("literal"), literal } };
}

void SessionChat::changeDraft(Draft draft)
{
    if (m_draft == draft)
        return;
    if (!m_readingDraft.fallback.isEmpty())
        draft = Draft::inserted(joined(draft.text, std::exchange(m_readingDraft.fallback, {})));
    m_draft = std::move(draft);
    m_message.clear();
    saveDraft();
    emit draftChanged();
}

SessionChat::Draft SessionChat::combinedDraft() const
{
    if (m_returned.text.isEmpty())
        return m_draft;
    const bool separate = !m_draft.text.isEmpty() && !m_returned.text.endsWith(u'\n');
    return Draft::inserted(m_returned.text + (separate ? QStringLiteral("\n") : QString()) + m_draft.text);
}

void SessionChat::resolveDraft(bool restore)
{
    if (m_returned.text.isEmpty() || sendingCurrentDraft())
        return;
    if (restore) {
        m_draft = combinedDraft();
        m_message.clear();
    }
    m_returned = {};
    saveDraft();
    emit draftChanged();
}

void SessionChat::draftCommand(const QString& key, const QString& operation, QJsonObject fields)
{
    if (!m_documents || key.isEmpty())
        return;
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    if (operation == QStringLiteral("chat.draft")) {
        m_readingDraft.failed = false;
        m_readingDraft.request = request;
    }
    fields.insert(QStringLiteral("type"), operation);
    fields.insert(QStringLiteral("requestId"), request);
    fields.insert(QStringLiteral("sessionId"), m_sessionId);
    fields.insert(QStringLiteral("key"), key);
    if (!m_documents->commands().send(QJsonDocument(fields).toJson(QJsonDocument::Compact)) && m_readingDraft.request == request)
        finishDraft({});
}

// A conversation can reopen before the previous submission receives its receipt.
bool SessionChat::submissionOwns(const Draft& draft) const
{
    return sending() && !sendingCurrentDraft() && !m_sent.recoverIfRefused
        && !draft.text.isEmpty() && m_sent.draftKey == m_draftKey && m_sent.draft == draft;
}

void SessionChat::saveDraft()
{
    if (draftWaiting())
        return;
    if (submissionOwns(m_returned)) {
        m_sent.recoverIfRefused = true;
        m_returned = {};
    }
    // A restart can restore only one message. Keep both pieces, as literal text.
    draftCommand(m_draftKey, QStringLiteral("chat.saveDraft"), { { QStringLiteral("draft"), combinedDraft().json() } });
}

void SessionChat::retireDraft()
{
    // Only the runtime can append to a draft we haven't read. A pending send
    // returns its words separately on failure, never on a successful receipt.
    if (draftWaiting()) {
        if (sendingCurrentDraft()) {
            m_draft = m_draft.after(m_sent.draft);
            m_sent.recoverIfRefused = true;
        }
        const auto words = joined(m_draft.text, m_readingDraft.fallback);
        if (!words.isEmpty())
            draftCommand(m_draftKey, QStringLiteral("chat.appendDraft"), { { QStringLiteral("text"), words } });
    }
    m_draft = {};
    m_returned = {};
    m_readingDraft = {};
}

void SessionChat::followDraft(bool snapshot)
{
    const auto key = text(m_chat->facts, "draftKey");
    const bool reset = m_destination != m_chat->destination;
    if (reset) {
        // A reset closes the old questions, even if it reopens the same saved conversation.
        for (const auto& reply : std::exchange(m_replies, {})) {
            if (!m_draftKey.isEmpty() && reply.unsent())
                recoverReply(reply.words);
        }
    }
    const bool replaced = !m_draftKey.isEmpty() && key != m_draftKey;
    if (replaced)
        retireDraft();
    // A new connection can still belong to the same saved conversation.
    const bool clear = replaced || (m_draftKey.isEmpty() && reset && !m_destination.isEmpty());
    if (clear)
        clearAttachments();
    if (key != m_draftKey || (snapshot && m_readingDraft.failed)) {
        m_draftKey = key;
        draftCommand(key, QStringLiteral("chat.draft"));
    }
    if (clear)
        emit attachedChanged();
    if (replaced)
        emit draftChanged();
}

void SessionChat::finishDraft(const QJsonObject& event)
{
    const auto fallback = std::exchange(m_readingDraft, {}).fallback;
    m_readingDraft.failed = event.value(QStringLiteral("type")) != QStringLiteral("chat.result");
    if (!m_readingDraft.failed) {
        const auto value = event.value(QStringLiteral("draft")).toObject();
        const Draft stored { text(value, "text"), value.value(QStringLiteral("literal")).toBool() };
        const bool returning = submissionOwns(stored);
        if (!returning && m_draft.text.isEmpty() && !attached() && !sendingCurrentDraft())
            m_draft = stored;
        else if (returning || stored != m_draft) {
            m_returned = stored;
            if (!m_draft.text.isEmpty())
                saveDraft();
        }
    }
    if (fallback.isEmpty())
        emit draftChanged();
    else
        write(fallback);
}

void SessionChat::recoverReply(const QString& words)
{
    if (!m_readingDraft.request.isEmpty() && m_draft.text.isEmpty())
        m_readingDraft.fallback = joined(m_readingDraft.fallback, words);
    else
        write(words);
}

void SessionChat::write(const QString& words, bool replace)
{
    changeDraft(Draft::inserted(replace ? words : joined(m_draft.text, words)));
}

void SessionChat::watch(bool shown)
{
    ++m_watchers;
    if (shown && ++m_visible == 1) {
        if (m_needsShape)
            shape();
        else
            flushText();
    }
    openIfNeeded();
}

void SessionChat::openIfNeeded()
{
    if (!watched() || !m_pipe.isEmpty() || !m_documents)
        return;
    m_awaitsSnapshot = true;
    m_pipe = m_documents->openChat(m_sessionId);
}

void SessionChat::unwatch(bool shown)
{
    if (m_watchers == 0)
        return;
    if (shown)
        --m_visible;
    --m_watchers;
    closeIfIdle();
}

void SessionChat::closeIfIdle()
{
    if (watched() || sending())
        return;
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
    m_pipe.clear();
    setLinked(false);
    QMetaObject::invokeMethod(this, &SessionChat::releaseIdleHistory, Qt::QueuedConnection);
}

void SessionChat::releaseIdleHistory()
{
    if (watched() || sending() || !m_chat)
        return;
    m_chat.reset();
    m_needsShape = false;
    m_thread.setValues({});
    m_written.clear();
    retainProse({});
    m_ask.clear();
    m_tasks.clear();
    m_queued.clear();
    m_album.clear();
    m_helpers.clear();
    m_facts.clear();
    m_commands.clear();
    m_settings.clear();
    m_peers.clear();
    m_empty = false;
    emit threadChanged();
}

bool SessionChat::submit()
{
    const auto words = draft().trimmed();
    if (!canWrite() || sending())
        return false;
    if (asking())
        return !words.isEmpty() && sendAnswer({ { QStringLiteral("kind"), QStringLiteral("deny") }, { QStringLiteral("text"), words } });
    if (!m_returned.text.isEmpty() || (words.isEmpty() && !attached()) || preparing() || !m_documents || m_pipe.isEmpty())
        return false;
    QStringList pictures;
    for (const auto& picture : std::as_const(m_pictures))
        pictures.append(picture.file);
    QStringList files;
    for (const auto& file : std::as_const(m_files))
        files.append(file.path);
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    if (m_message.isEmpty())
        m_message = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject message { { QStringLiteral("type"), QStringLiteral("chat.send") }, { QStringLiteral("requestId"), request },
        { QStringLiteral("destination"), m_chat->destination },
        { QStringLiteral("literal"), m_draft.literal },
        { QStringLiteral("pipe"), m_documents->connection(m_pipe) }, { QStringLiteral("messageId"), m_message }, { QStringLiteral("text"), words },
        { QStringLiteral("pictures"), QJsonArray::fromStringList(pictures) }, { QStringLiteral("files"), QJsonArray::fromStringList(files) } };
    m_sent = { .draftVersion = m_draftVersion, .request = request, .draft = m_draft,
        .draftKey = m_draftKey, .pictures = pictures, .files = files };
    m_refusal.clear();
    if (const auto sent = m_documents->commands().send(QJsonDocument(message).toJson(QJsonDocument::Compact)); !sent) {
        if (m_sent.request == request)
            finishSend(false, sent.error().message, false);
        return false;
    }
    emit sendingChanged();
    emit attachedChanged();
    return true;
}

void SessionChat::sendAlone(const QString& words, const QString& agent, const QString& incarnation, std::function<void(bool)> done)
{
    if (m_alone || words.isEmpty()) {
        done(false);
        return;
    }
    m_alone = Alone { .words = words, .agent = agent, .incarnation = incarnation, .request = {}, .done = std::move(done) };
    m_aloneWait.start();
    watch(false);
    deliverAlone();
}

void SessionChat::deliverAlone()
{
    if (!m_alone || !m_alone->request.isEmpty() || !m_linked || !m_chat)
        return;
    // The words reach only the agent that the person chose: another agent in this session, or a question of this one, takes none.
    if (!canWrite() || asking() || text(m_chat->facts, "agent") != m_alone->agent || !m_documents || m_pipe.isEmpty()) {
        finishAlone(false);
        return;
    }
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject message { { QStringLiteral("type"), QStringLiteral("chat.send") }, { QStringLiteral("requestId"), request },
        { QStringLiteral("destination"), m_chat->destination },
        { QStringLiteral("pipe"), m_documents->connection(m_pipe) }, { QStringLiteral("messageId"), QUuid::createUuidV7().toString(QUuid::WithoutBraces) },
        { QStringLiteral("text"), m_alone->words },
        { QStringLiteral("promptFor"), QJsonObject { { QStringLiteral("agent"), m_alone->agent },
                                             { QStringLiteral("incarnationId"), m_alone->incarnation } } } };
    if (!m_documents->commands().send(QJsonDocument(message).toJson(QJsonDocument::Compact))) {
        finishAlone(false);
        return;
    }
    m_alone->request = request;
}

void SessionChat::finishAlone(const bool sent)
{
    if (!m_alone)
        return;
    m_aloneWait.stop();
    const auto done = std::exchange(m_alone, std::nullopt)->done;
    unwatch(false);
    done(sent);
}

bool SessionChat::answered(const QJsonObject& event)
{
    if (!m_readingDraft.request.isEmpty() && event.value(QStringLiteral("requestId")).toString() == m_readingDraft.request) {
        finishDraft(event);
        return true;
    }
    if (m_alone && !m_alone->request.isEmpty() && event.value(QStringLiteral("requestId")).toString() == m_alone->request) {
        finishAlone(event.value(QStringLiteral("type")).toString() == QStringLiteral("chat.result"));
        return true;
    }
    if (!sending() || event.value(QStringLiteral("requestId")).toString() != m_sent.request)
        return false;
    finishSend(event.value(QStringLiteral("type")).toString() == QStringLiteral("chat.result"),
        text(event, "message"), event.value(QStringLiteral("refused")).toBool());
    return true;
}

void SessionChat::abandonSend(const QString& reason)
{
    if (!m_readingDraft.request.isEmpty())
        finishDraft({});
    finishAlone(false);
    if (sending())
        finishSend(false, reason, false);
}

void SessionChat::finishRetired(const Sent& sent, bool accepted)
{
    removePictureFiles(sent.pictures);
    if (sent.draftKey.isEmpty() || sent.draft.text.isEmpty())
        return;
    if (!accepted && sent.recoverIfRefused) {
        if (sent.draftKey == m_draftKey && !m_readingDraft.pending()) {
            m_returned = Draft::inserted(joined(m_returned.text, sent.draft.text));
            saveDraft();
            emit draftChanged();
            return;
        }
        draftCommand(sent.draftKey, QStringLiteral("chat.appendDraft"), { { QStringLiteral("text"), sent.draft.text } });
    } else if (accepted && !sent.recoverIfRefused) {
        draftCommand(sent.draftKey, QStringLiteral("chat.saveDraft"),
            { { QStringLiteral("expected"), sent.draft.json() }, { QStringLiteral("draft"), Draft {}.json() } });
    } else {
        return;
    }
    if (sent.draftKey != m_draftKey)
        return;
    if (!m_readingDraft.request.isEmpty())
        draftCommand(m_draftKey, QStringLiteral("chat.draft"));
    else if (m_returned == sent.draft)
        resolveDraft(false);
}

void SessionChat::finishSend(bool accepted, const QString& reason, bool refused)
{
    const auto sent = std::exchange(m_sent, {});
    if (sent.draftVersion != m_draftVersion) {
        finishRetired(sent, accepted);
    } else if (accepted) {
        m_pictures.removeIf([&sent](const Picture& picture) { return sent.pictures.contains(picture.file); });
        m_files.removeIf([&sent](const File& file) { return sent.files.contains(file.path); });
        m_message.clear();
        removePictureFiles(sent.pictures);
        changeDraft(m_draft.after(sent.draft));
    } else {
        if (refused)
            m_message.clear();
        m_refusal = reason;
        if (!m_returned.text.isEmpty())
            saveDraft();
    }
    closeIfIdle();
    emit sendingChanged();
    emit attachedChanged();
}

QVariantList SessionChat::pictures() const
{
    QVariantList shown;
    for (const auto& picture : m_pictures)
        shown.append(QVariantMap { { QStringLiteral("thumbnail"), picture.thumbnail } });
    return shown;
}

QVariantList SessionChat::files() const
{
    QVariantList shown;
    for (const auto& file : m_files)
        shown.append(QVariantMap { { QStringLiteral("name"), file.name } });
    return shown;
}

bool SessionChat::pasteFiles()
{
    const auto* mime = QGuiApplication::clipboard()->mimeData();
    return mime != nullptr && addFilesOf(*mime);
}

QByteArray SessionChat::inkForDraft(const QString& encoded) const
{
    if (sending() || preparing() || attached() >= KODOSI_MESSAGE_MAX_FILES)
        return {};
    const auto png = inkPicture(encoded);
    return attachedBytes() + png.size() <= KODOSI_MESSAGE_MAX_BYTES ? png : QByteArray {};
}

bool SessionChat::canAddInk(const QString& encoded) const
{
    return !inkForDraft(encoded).isEmpty();
}

bool SessionChat::addInk(const QString& encoded)
{
    const auto png = inkForDraft(encoded);
    if (png.isEmpty())
        return false;
    QMimeData image;
    image.setData(QStringLiteral("image/png"), png);
    return addFilesOf(image);
}

bool SessionChat::addFilesOf(const QMimeData& mime)
{
    QList<QUrl> files;
    for (const auto& url : mime.urls()) {
        if (url.isLocalFile())
            files.append(url);
    }
    if (!files.isEmpty()) {
        addFiles(files);
        return true;
    }
    auto picture = pictureIn(mime);
    if (!picture)
        return false;
    m_refusal.clear();
    prepare({ .open = std::move(picture), .file = {} });
    emit attachedChanged();
    return true;
}

void SessionChat::addFiles(const QList<QUrl>& files)
{
    m_refusal.clear();
    const QMimeDatabase types;
    for (const auto& url : files) {
        const QFileInfo file(url.toLocalFile());
        if (!url.isLocalFile() || !file.isFile() || !file.isReadable()) {
            m_refusal = unreadableFile();
        } else if (types.mimeTypeForFile(file).name().startsWith(QStringLiteral("image/"))) {
            prepare({ .open = [path = file.filePath()]() -> std::unique_ptr<QIODevice> {
                         auto source = std::make_unique<QFile>(path);
                         if (!source->open(QIODevice::ReadOnly))
                             return nullptr;
                         return source;
                     },
                .file = file.filePath() });
        } else {
            attach(file);
        }
    }
    emit attachedChanged();
}

void SessionChat::attach(const QFileInfo& file)
{
    const auto path = QDir::toNativeSeparators(file.absoluteFilePath());
    if (std::ranges::any_of(m_files, [&path](const File& kept) { return kept.path == path; }))
        return;
    if (attached() >= KODOSI_MESSAGE_MAX_FILES || attachedBytes() + file.size() > KODOSI_MESSAGE_MAX_BYTES) {
        m_refusal = tooManyFiles();
        return;
    }
    m_files.append({ .path = path, .name = file.fileName(), .bytes = file.size() });
    m_message.clear();
}

qsizetype SessionChat::attached() const
{
    return m_pictures.size() + m_waiting.size() + m_files.size();
}

qint64 SessionChat::attachedBytes() const
{
    const auto pictures = std::accumulate(m_pictures.cbegin(), m_pictures.cend(), qint64(0),
        [](qint64 sum, const Picture& picture) { return sum + picture.bytes; });
    return std::accumulate(m_files.cbegin(), m_files.cend(), pictures, [](qint64 sum, const File& file) { return sum + file.bytes; });
}

void SessionChat::clearAttachments()
{
    ++m_draftVersion;
    m_message.clear();
    m_refusal.clear();
    m_files.clear();
    m_waiting.clear();
    QStringList discard;
    for (const auto& picture : std::as_const(m_pictures)) {
        if (!m_sent.pictures.contains(picture.file))
            discard.append(picture.file);
    }
    m_pictures.clear();
    removePictureFiles(discard);
}

void SessionChat::prepare(Waiting waiting)
{
    if (attached() >= KODOSI_MESSAGE_MAX_FILES) {
        m_refusal = tooManyFiles();
        return;
    }
    m_waiting.append(std::move(waiting));
    if (m_waiting.size() == 1)
        prepareNext();
}

void SessionChat::prepareNext()
{
    QThreadPool::globalInstance()->start([owner = QPointer(this), version = m_draftVersion, open = m_waiting.first().open, file = agentPictureFile()] {
        const auto source = open();
        auto picture = source ? ready(*source, file) : std::nullopt;
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, version, picture = std::move(picture), file] {
            if (owner && owner->m_draftVersion == version)
                owner->take(picture, file);
            else
                QFile::remove(file);
        });
    });
}

void SessionChat::take(const std::optional<Picture>& picture, const QString& file)
{
    const auto taken = m_waiting.takeFirst();
    if (!m_waiting.isEmpty())
        prepareNext();
    if (!picture) {
        QFile::remove(file);
        if (taken.file.isEmpty())
            m_refusal = unreadablePicture();
        else
            attach(QFileInfo(taken.file));
    } else if (attached() >= KODOSI_MESSAGE_MAX_FILES || attachedBytes() + picture->bytes > KODOSI_MESSAGE_MAX_BYTES) {
        m_refusal = tooManyFiles();
        QFile::remove(file);
    } else {
        m_pictures.append(*picture);
        m_message.clear();
    }
    emit attachedChanged();
}

std::optional<SessionChat::Picture> SessionChat::ready(QIODevice& source, const QString& file)
{
    const auto bytes = readyPicture(source, file);
    if (!bytes)
        return std::nullopt;
    QFile kept(file);
    const auto shown = kept.open(QIODevice::ReadOnly) ? smallPicture(kept) : QImage();
    return Picture { .file = file, .bytes = *bytes, .thumbnail = shown.isNull() ? QString() : thumbnail(shown) };
}

void SessionChat::removePicture(int index)
{
    if (index < 0 || index >= m_pictures.size() || m_sent.pictures.contains(m_pictures.at(index).file))
        return;
    removePictureFiles({ m_pictures.takeAt(index).file });
    m_message.clear();
    m_refusal.clear();
    emit attachedChanged();
}

void SessionChat::removeFile(int index)
{
    if (index < 0 || index >= m_files.size() || m_sent.files.contains(m_files.at(index).path))
        return;
    m_files.removeAt(index);
    m_message.clear();
    m_refusal.clear();
    emit attachedChanged();
}

void SessionChat::answer(quint32 version, const QVariantMap& answer)
{
    if (version == m_askVersion && m_visible)
        sendAnswer(answer);
}

bool SessionChat::sendAnswer(const QVariantMap& answer)
{
    if (!canWrite() || !acceptsWords())
        return false;
    auto& reply = m_replies[m_current];
    const auto ask = text(reply.question, "id");
    const auto kind = answer.value(QStringLiteral("kind")).toString();
    QJsonObject given { { QStringLiteral("kind"), kind } };
    if (kind == QStringLiteral("deny") && !answer.value(QStringLiteral("text")).toString().isEmpty())
        given.insert(QStringLiteral("text"), answer.value(QStringLiteral("text")).toString());
    else if (kind == QStringLiteral("answers"))
        given.insert(QStringLiteral("answers"), QJsonArray::fromVariantList(answer.value(QStringLiteral("answers")).toList()));
    else if (kind == QStringLiteral("plan"))
        given.insert(QStringLiteral("choice"), answer.value(QStringLiteral("choice")).toString());
    else if (kind != QStringLiteral("allow") && kind != QStringLiteral("always") && kind != QStringLiteral("deny"))
        return false;
    const bool sent = request({ { QStringLiteral("do"), QStringLiteral("answer") }, { QStringLiteral("ask"), ask }, { QStringLiteral("answer"), given } });
    reply.state = sent ? Reply::State::Sent : Reply::State::Unconfirmed;
    if (sent) {
        // Only a denial carries the typed words. With any other answer they stay, for the message.
        reply.submitted = text(given, "text");
        if (!reply.submitted.isEmpty())
            reply.words = reply.submitted;
    }
    refreshQuestion();
    return sent;
}

void SessionChat::refreshQuestion()
{
    m_current = 0;
    while (m_current < m_replies.size() && m_replies.at(m_current).state == Reply::State::Sent)
        ++m_current;
    ++m_askVersion;
    m_ask = asking() ? shapedAsk(m_replies.at(m_current).question) : QVariantMap {};
    emit asksChanged();
    emit draftChanged();
}

void SessionChat::reconcileReplies(bool snapshot)
{
    const auto previous = std::exchange(m_replies, {});
    // Words under a question that closed were never sent. They become the message.
    for (const auto& reply : previous) {
        if (reply.unsent() && !m_chat->asks.contains(reply.question))
            recoverReply(reply.words);
    }
    for (const auto& value : std::as_const(m_chat->asks)) {
        const auto ask = value.toObject();
        const auto kept = std::ranges::find(previous, ask, &Reply::question);
        auto& next = m_replies.emplaceBack();
        if (kept == previous.cend())
            next.question = ask;
        else
            next = *kept;
        if (snapshot && next.state == Reply::State::Sent)
            next.state = Reply::State::Unconfirmed;
    }
    refreshQuestion();
}

void SessionChat::unqueue(const QString& id)
{
    request({ { QStringLiteral("do"), QStringLiteral("unqueue") }, { QStringLiteral("id"), id } });
}

bool SessionChat::handOff(const QString& sessionId)
{
    if (!canWrite() || !std::ranges::any_of(m_chat->peers, [&sessionId](const QJsonValue& peer) {
            return text(peer.toObject(), "terminal") == sessionId;
        }))
        return false;
    return request({ { QStringLiteral("do"), QStringLiteral("handOff") },
        { QStringLiteral("destination"), m_chat->destination }, { QStringLiteral("terminal"), sessionId } });
}

void SessionChat::stop()
{
    if (canWrite() && working())
        request({ { QStringLiteral("do"), QStringLiteral("stop") }, { QStringLiteral("destination"), m_chat->destination },
            { QStringLiteral("revision"), static_cast<qint64>(m_chat->revision) } });
}

void SessionChat::askSettings()
{
    if (canWrite())
        request({ { QStringLiteral("do"), QStringLiteral("settings") }, { QStringLiteral("destination"), m_chat->destination } });
}

void SessionChat::set(const QString& key, const QString& value)
{
    if (!canWrite())
        return;
    for (qsizetype index = 0; index < m_chat->settings.size(); ++index) {
        auto setting = m_chat->settings.at(index).toObject();
        if (text(setting, "key") != key || setting.value(QStringLiteral("locked")).toBool())
            continue;
        if (!request({ { QStringLiteral("do"), QStringLiteral("set") }, { QStringLiteral("destination"), m_chat->destination },
                { QStringLiteral("key"), key }, { QStringLiteral("value"), value } }))
            return;
        setting.insert(QStringLiteral("value"), value);
        setting.remove(QStringLiteral("refusal"));
        m_chat->settings.replace(index, setting);
        shape();
        return;
    }
}

void SessionChat::toggle(const QString& id)
{
    if (!m_opened.removeOne(id))
        m_opened.append(id);
    emit openedChanged();
}

void SessionChat::ensureOpen(const QString& id)
{
    if (id.isEmpty() || m_opened.contains(id))
        return;
    m_opened.append(id);
    emit openedChanged();
}

bool SessionChat::request(const QJsonObject& request)
{
    if (!m_documents || m_pipe.isEmpty())
        return false;
    if (m_documents->send(m_pipe, QString::fromLatin1(QJsonDocument(request).toJson(QJsonDocument::Compact).toBase64())))
        return true;
    m_awaitsSnapshot = true;
    setLinked(false);
    return false;
}

void SessionChat::pipeOpened()
{
    m_awaitsSnapshot = true;
    setLinked(false);
}

void SessionChat::lose(const QString& reason)
{
    m_failure = reason;
    setLinked(false);
    emit stateChanged();
    finishAlone(false);
}

void SessionChat::pipeClosed()
{
    m_pipe.clear();
    setLinked(false);
    finishAlone(false);
}

void SessionChat::setLinked(bool linked)
{
    if (m_linked == linked)
        return;
    m_linked = linked;
    emit stateChanged();
}

void SessionChat::renew()
{
    if (!m_documents || m_pipe.isEmpty())
        return;
    m_awaitsSnapshot = true;
    setLinked(false);
    m_documents->renew(m_pipe);
}

std::optional<SessionChat::Snapshot> SessionChat::snapshotFrom(const QJsonObject& value)
{
    const auto items = value.value(QStringLiteral("items"));
    if (!value.value(QStringLiteral("revision")).isDouble() || !knownState(value.value(QStringLiteral("state")))
        || !value.value(QStringLiteral("facts")).isObject() || !items.isArray())
        return std::nullopt;
    Snapshot chat;
    chat.destination = text(value, "destination");
    if (chat.destination.isEmpty())
        return std::nullopt;
    chat.revision = static_cast<quint64>(value.value(QStringLiteral("revision")).toDouble());
    chat.state = value.value(QStringLiteral("state")).toString();
    chat.now = value.value(QStringLiteral("now")).toObject();
    chat.facts = value.value(QStringLiteral("facts")).toObject();
    chat.rows = value.value(QStringLiteral("rows")).toArray();
    for (const auto& item : items.toArray()) {
        if (!knownItem(item))
            return std::nullopt;
        chat.items.append(item.toObject());
    }
    chat.asks = value.value(QStringLiteral("asks")).toArray();
    chat.queued = value.value(QStringLiteral("queued")).toArray();
    chat.tasks = value.value(QStringLiteral("tasks")).toArray();
    chat.helpers = value.value(QStringLiteral("helpers")).toArray();
    chat.commands = value.value(QStringLiteral("commands")).toArray();
    chat.settings = value.value(QStringLiteral("settings")).toArray();
    chat.peers = value.value(QStringLiteral("peers")).toArray();
    return chat;
}

QJsonObject* SessionChat::Snapshot::lastItem(const QString& id)
{
    const auto item = std::find_if(items.rbegin(), items.rend(),
        [&id](const QJsonObject& known) { return text(known, "id") == id; });
    return item == items.rend() ? nullptr : &*item;
}

bool SessionChat::apply(Snapshot& chat, const QJsonObject& change)
{
    const auto kind = change.value(QStringLiteral("change")).toString();
    if (kind == QStringLiteral("insert")) {
        const auto index = change.value(QStringLiteral("index")).toInt(-1);
        const auto items = change.value(QStringLiteral("items"));
        if (index < 0 || index > chat.items.size() || !items.isArray())
            return false;
        const auto rows = items.toArray();
        if (!std::ranges::all_of(rows, knownItem))
            return false;
        auto out = chat.items.insert(index, rows.size(), QJsonObject {});
        for (const auto& row : rows)
            *out++ = row.toObject();
    } else if (kind == QStringLiteral("item")) {
        const auto item = change.value(QStringLiteral("item"));
        if (!knownItem(item))
            return false;
        if (auto* found = chat.lastItem(text(item.toObject(), "id")))
            *found = item.toObject();
        else
            chat.items.append(item.toObject());
    } else if (kind == QStringLiteral("text")) {
        auto* item = chat.lastItem(text(change, "id"));
        if (!item || (kindOf(*item) != QStringLiteral("text") && kindOf(*item) != QStringLiteral("reasoning")))
            return false;
        auto values = body(*item);
        values.insert(QStringLiteral("text"), text(values, "text") + text(change, "text"));
        item->insert(QStringLiteral("body"), values);
    } else if (kind == QStringLiteral("toolText")) {
        auto* item = chat.lastItem(text(change, "id"));
        if (!item || kindOf(*item) != QStringLiteral("tool"))
            return false;
        auto values = body(*item);
        auto tool = toolOf(*item);
        auto detail = tool.value(QStringLiteral("detail")).toObject();
        const auto shape = detailKind(tool);
        if (shape != QStringLiteral("command") && shape != QStringLiteral("plan"))
            return false;
        const auto key = shape == QStringLiteral("command") ? QStringLiteral("output") : QStringLiteral("text");
        auto words = detail.value(key).toString() + text(change, "text");
        if (const auto clip = change.value(QStringLiteral("clip")).toObject(); !clip.isEmpty()) {
            const auto head = clip.value(QStringLiteral("head")).toInt(-1);
            const auto tail = clip.value(QStringLiteral("tail")).toInt(-1);
            if (head < 0 || tail < 0 || head > words.size() - tail)
                return false;
            words = words.left(head) + text(clip, "separator") + words.right(tail);
        }
        detail.insert(key, words);
        tool.insert(QStringLiteral("detail"), detail);
        values.insert(QStringLiteral("tool"), tool);
        item->insert(QStringLiteral("body"), values);
    } else if (kind == QStringLiteral("remove")) {
        const auto id = text(change, "id");
        chat.items.removeIf([&id](const QJsonObject& item) { return text(item, "id") == id; });
    } else if (kind == QStringLiteral("asks")) {
        chat.asks = change.value(QStringLiteral("asks")).toArray();
    } else if (kind == QStringLiteral("queued")) {
        chat.queued = change.value(QStringLiteral("queued")).toArray();
    } else if (kind == QStringLiteral("tasks")) {
        chat.tasks = change.value(QStringLiteral("tasks")).toArray();
    } else if (kind == QStringLiteral("helpers")) {
        chat.helpers = change.value(QStringLiteral("helpers")).toArray();
    } else if (kind == QStringLiteral("commands")) {
        chat.commands = change.value(QStringLiteral("commands")).toArray();
    } else if (kind == QStringLiteral("settings")) {
        chat.settings = change.value(QStringLiteral("settings")).toArray();
    } else if (kind == QStringLiteral("peers")) {
        chat.peers = change.value(QStringLiteral("peers")).toArray();
    } else if (kind == QStringLiteral("facts")) {
        chat.facts = change.value(QStringLiteral("facts")).toObject();
    } else if (kind == QStringLiteral("state")) {
        if (!knownState(change.value(QStringLiteral("state"))))
            return false;
        chat.state = change.value(QStringLiteral("state")).toString();
        chat.now = change.value(QStringLiteral("now")).toObject();
    } else if (kind == QStringLiteral("reset")) {
        chat.destination = text(change, "destination");
        if (chat.destination.isEmpty())
            return false;
        chat.items.clear();
        chat.rows = {};
        chat.asks = {};
        chat.tasks = {};
        chat.helpers = {};
    } else {
        return false;
    }
    return true;
}

void SessionChat::receive(const QByteArray& frame)
{
    const auto value = QJsonDocument::fromJson(frame).object();
    const auto unreadable = [this] {
        qWarning().noquote() << "A chat frame could not be read";
        if (!m_awaitsSnapshot)
            renew();
    };
    if (value.contains(QStringLiteral("answerRejected"))) {
        const auto id = text(value, "answerRejected");
        const auto reply = std::ranges::find_if(m_replies, [&id](const Reply& entry) { return text(entry.question, "id") == id; });
        if (m_awaitsSnapshot || reply == m_replies.end() || reply->state != Reply::State::Sent)
            return;
        reply->state = Reply::State::Unconfirmed;
        refreshQuestion();
        return;
    }
    if (value.contains(QStringLiteral("snapshot"))) {
        auto chat = snapshotFrom(value.value(QStringLiteral("snapshot")).toObject());
        if (!chat) {
            unreadable();
            return;
        }
        m_awaitsSnapshot = false;
        m_chat = std::move(chat);
        followDraft(true);
        reconcileReplies(true);
        m_failure.clear();
        m_linked = true;
        shape();
        emit threadChanged();
        emit stateChanged();
        emit renewed();
        return;
    }
    const auto update = value.value(QStringLiteral("update")).toObject();
    const auto changes = update.value(QStringLiteral("changes"));
    if (!update.value(QStringLiteral("revision")).isDouble() || !changes.isArray()) {
        unreadable();
        return;
    }
    const auto revision = static_cast<quint64>(update.value(QStringLiteral("revision")).toDouble());
    if (m_awaitsSnapshot || !m_chat || revision <= m_chat->revision)
        return;
    if (revision != m_chat->revision + 1) {
        renew();
        return;
    }
    const auto listed = changes.toArray();
    const auto outline = update.value(QStringLiteral("outline")).toObject();
    if (outline.isEmpty() && grows(listed)) {
        for (const auto& value : listed) {
            const auto change = value.toObject();
            if (!apply(*m_chat, change)) {
                unreadable();
                return;
            }
            if (!m_needsShape)
                m_written[text(change, "id")].pending = true;
        }
        m_chat->revision = revision;
        if (m_visible)
            flushText();
        return;
    }
    auto chat = *m_chat;
    for (const auto& change : listed) {
        if (!apply(chat, change.toObject())) {
            unreadable();
            return;
        }
    }
    if (!outline.isEmpty()) {
        const auto from = outline.value(QStringLiteral("from")).toInt(-1);
        if (from < 0 || from > chat.rows.size() || !outline.value(QStringLiteral("rows")).isArray()) {
            unreadable();
            return;
        }
        while (chat.rows.size() > from)
            chat.rows.removeLast();
        for (const auto& row : outline.value(QStringLiteral("rows")).toArray())
            chat.rows.append(row);
    }
    chat.revision = revision;
    const bool stateMoved = chat.state != m_chat->state;
    const bool questionsChanged = chat.asks != m_chat->asks || chat.destination != m_chat->destination;
    const bool folderChanged = chat.facts.value(QStringLiteral("folder")) != m_chat->facts.value(QStringLiteral("folder"));
    m_chat = std::move(chat);
    followDraft();
    if (questionsChanged)
        reconcileReplies(false);
    else if (folderChanged && asking())
        refreshQuestion();
    shape();
    if (stateMoved)
        emit stateChanged();
}

bool SessionChat::grows(const QJsonArray& changes) const
{
    for (const auto& value : changes) {
        const auto change = value.toObject();
        const auto kind = text(change, "change");
        if (kind != QStringLiteral("text") && kind != QStringLiteral("toolText"))
            return false;
        if (!m_needsShape && !m_written.contains(text(change, "id")))
            return false;
    }
    return true;
}

void SessionChat::flushText()
{
    for (auto [id, written] : m_written.asKeyValueRange()) {
        if (!std::exchange(written.pending, false))
            continue;
        const auto* item = m_chat->lastItem(id);
        if (!item)
            continue;
        auto line = m_thread.value(written.line).toMap();
        if (written.entry >= 0) {
            auto entries = line.value(QStringLiteral("railEntries")).toList();
            entries[written.entry] = step(*item);
            line.insert(QStringLiteral("railEntries"), entries);
        } else {
            const auto values = kindOf(*item) == QStringLiteral("tool") ? toolOf(*item).value(QStringLiteral("detail")).toObject() : body(*item);
            const auto words = text(values, "text");
            line.insert(QStringLiteral("text"), words);
            if (written.prose)
                showProse(id, words);
        }
        m_thread.setValue(written.line, line);
    }
}

void SessionChat::retainProse(const QSet<QString>& kept)
{
    m_prose.removeIf([&kept](const auto& entry) {
        if (kept.contains(entry.key()))
            return false;
        if (entry.value().rows)
            entry.value().rows->deleteLater();
        return true;
    });
}

QVariantList SessionChat::blocks(const QString& id, const QString& text)
{
    auto& kept = m_prose[id];
    kept.reading.read(text, kodosi::text(m_chat->facts, "folder"), m_shownFiles);
    return kept.reading.blocks();
}

void SessionChat::showProse(const QString& id, const QString& text)
{
    auto& kept = m_prose[id];
    if (!kept.rows) {
        kept.rows = new KeyedListModel(this);
        kept.rows->setKey(QStringLiteral("key"));
    }
    const auto from = kept.reading.read(text, kodosi::text(m_chat->facts, "folder"), m_shownFiles);
    kept.rows->setValuesFrom(from, kept.reading.blocks());
}

KeyedListModel* SessionChat::prose(const QString& id) const
{
    const auto kept = m_prose.constFind(id);
    return kept == m_prose.cend() ? nullptr : kept->rows;
}

ChatProse::Lines SessionChat::said(const QString& id, const QString& text)
{
    if (text.isEmpty())
        return {};
    const auto folder = kodosi::text(m_chat->facts, "folder");
    auto& kept = m_prose[id];
    if (kept.said != text || kept.folder != folder || kept.shown != m_shownFiles || kept.lines.rich.isEmpty()) {
        kept.said = text;
        kept.folder = folder;
        kept.shown = m_shownFiles;
        kept.lines = ChatProse::lines(text, folder, m_shownFiles);
    }
    return kept.lines;
}

void SessionChat::showFiles(const QStringList& paths)
{
    if (m_shownFiles == paths)
        return;
    m_shownFiles = paths;
    if (m_chat) {
        if (asking())
            refreshQuestion();
        shape();
    }
}

QString SessionChat::nowWords() const
{
    const auto kind = text(m_chat->now, "kind");
    if (kind == QStringLiteral("writing"))
        return tr("writing");
    if (kind == QStringLiteral("waiting"))
        return tr("waiting");
    if (kind == QStringLiteral("retrying"))
        return tr("retrying");
    if (kind == QStringLiteral("compacting"))
        return tr("compacting");
    if (kind == QStringLiteral("tool")) {
        const auto id = text(m_chat->now, "item");
        for (auto index = m_chat->items.size() - 1; index >= 0; --index) {
            const auto& item = m_chat->items.at(index);
            if (text(item, "id") == id && kindOf(item) == QStringLiteral("tool"))
                return ChatWords::step(toolOf(item));
        }
    }
    return tr("thinking");
}

QVariantMap SessionChat::step(const QJsonObject& item)
{
    const auto id = text(item, "id");
    const auto tool = toolOf(item);
    const auto kind = text(tool, "kind");
    const auto target = text(tool, "target");
    const auto detail = tool.value(QStringLiteral("detail")).toObject();
    const auto shape = detailKind(tool);
    QVariantMap shown { { QStringLiteral("kind"), shape } };
    bool opens = false;
    if (shape == QStringLiteral("command")) {
        const auto command = text(detail, "command");
        const auto output = text(detail, "output");
        const auto background = detail.value(QStringLiteral("background")).toBool();
        shown.insert({ { QStringLiteral("command"), command }, { QStringLiteral("output"), output },
            { QStringLiteral("background"), background },
            { QStringLiteral("code"), command != target || !output.isEmpty() } });
        opens = !output.isEmpty() || background || command != target;
    } else if (shape == QStringLiteral("change")) {
        QVariantList shapedFiles;
        for (const auto& fileVal : detail.value(QStringLiteral("files")).toArray()) {
            const auto fileObj = fileVal.toObject();
            const auto filePath = text(fileObj, "path");
            const auto fileLines = fileObj.value(QStringLiteral("lines")).toArray();
            shapedFiles.append(QVariantMap {
                { QStringLiteral("path"), filePath },
                { QStringLiteral("display"), fileObj.value(QStringLiteral("display")).toString(filePath) },
                { QStringLiteral("name"), SessionCatalogModel::folderName(filePath) },
                { QStringLiteral("added"), fileObj.value(QStringLiteral("added")).toInt() },
                { QStringLiteral("removed"), fileObj.value(QStringLiteral("removed")).toInt() },
                { QStringLiteral("lines"), changeLines(fileLines, mostChangeLines) },
                { QStringLiteral("more"), fileLines.size() > mostChangeLines },
            });
        }
        shown.insert(QStringLiteral("files"), shapedFiles);
        opens = true;
    } else if (shape == QStringLiteral("output")) {
        shown.insert(QStringLiteral("text"), text(detail, "text"));
        opens = !text(detail, "text").isEmpty();
    } else if (shape == QStringLiteral("mcp")) {
        shown = detail.toVariantMap();
        if (detail.value(QStringLiteral("ms")).isDouble()) {
            const auto ms = static_cast<qint64>(detail.value(QStringLiteral("ms")).toDouble());
            shown.insert(QStringLiteral("duration"), ms >= 1000 ? ChatWords::duration(ms) : QStringLiteral("%1 ms").arg(ms));
        }
        opens = true;
    } else if (shape == QStringLiteral("question")) {
        const auto questions = detail.value(QStringLiteral("questions")).toArray();
        const auto given = detail.value(QStringLiteral("answers")).toArray();
        QVariantList pairs;
        for (qsizetype index = 0; index < questions.size(); ++index)
            pairs.append(QVariantMap { { QStringLiteral("question"), text(questions.at(index).toObject(), "question") },
                { QStringLiteral("answer"), index < given.size() ? given.at(index).toString() : QString {} } });
        shown.insert(QStringLiteral("pairs"), pairs);
        opens = !questions.isEmpty();
    } else if (shape == QStringLiteral("plan")) {
        shown.insert(QStringLiteral("blocks"), blocks(id + QStringLiteral(".plan"), text(detail, "text")));
        opens = true;
    } else if (shape == QStringLiteral("agent")) {
        const auto doing = detail.value(QStringLiteral("doing")).toObject();
        shown.insert({ { QStringLiteral("name"), text(detail, "name") },
            { QStringLiteral("steps"), detail.value(QStringLiteral("steps")).toInt() },
            { QStringLiteral("doing"), doing.isEmpty() ? QString {} : text(doing, "target") },
            { QStringLiteral("doingIcon"), doing.isEmpty() ? QString {} : ChatWords::icon(text(doing, "kind")) },
            { QStringLiteral("said"), said(id + QStringLiteral(".said"), text(detail, "said")).rich },
            { QStringLiteral("children"), detail.value(QStringLiteral("children")).toArray().toVariantList() } });
        opens = true;
    }
    const auto pictureTarget = text(tool, "pictureTarget");
    auto pictures = shownPictures(tool.value(QStringLiteral("pictures")), id, pictureTarget);
    QString reference;
    if (!pictureTarget.isEmpty() && text(tool, "state") == QStringLiteral("done")
        && std::ranges::all_of(pictures, [](const QVariant& picture) {
               return picture.toMap().value(QStringLiteral("name")).toString().isEmpty();
           })) {
        pictures.clear();
        auto caption = tool;
        caption.insert(QStringLiteral("target"), pictureTarget);
        reference = ChatWords::step(caption);
    }
    QVariantMap entry { { QStringLiteral("kind"), QStringLiteral("step") },
        { QStringLiteral("id"), id }, { QStringLiteral("tool"), kind },
        { QStringLiteral("icon"), ChatWords::icon(kind) }, { QStringLiteral("words"), ChatWords::step(tool) },
        { QStringLiteral("mono"), mono(kind) }, { QStringLiteral("open"), open(tool) },
        { QStringLiteral("state"), text(tool, "state") }, { QStringLiteral("name"), text(tool, "name") },
        { QStringLiteral("target"), target }, { QStringLiteral("opens"), opens || !pictures.isEmpty() },
        { QStringLiteral("detail"), shown }, { QStringLiteral("pictures"), pictures },
        { QStringLiteral("pictureReference"), reference } };
    const auto ind = indicator(workMark(tool));
    if (!ind.isEmpty())
        entry.insert(QStringLiteral("indicator"), ind);
    return entry;
}

QVariantMap SessionChat::shapedAsk(const QJsonObject& ask)
{
    const auto values = ask.value(QStringLiteral("body")).toObject();
    const auto kind = text(values, "kind");
    QVariantMap shaped { { QStringLiteral("id"), text(ask, "id") }, { QStringLiteral("kind"), kind },
        { QStringLiteral("version"), m_askVersion } };
    if (kind == QStringLiteral("permission")) {
        const auto tool = values.value(QStringLiteral("tool")).toObject();
        const auto target = text(tool, "target");
        const auto detail = tool.value(QStringLiteral("detail")).toObject();
        const auto command = detailKind(tool) == QStringLiteral("command") ? text(detail, "command") : QString {};
        const auto permission = values.value(QStringLiteral("always")).toObject();
        const auto [always, code] = offer(permission);
        QVariantList lines;
        for (const auto& file : detail.value(QStringLiteral("files")).toArray()) {
            lines.append(changeLines(file.toObject().value(QStringLiteral("lines")).toArray(), mostAskLines - lines.size()));
            if (lines.size() == mostAskLines)
                break;
        }
        shaped.insert({ { QStringLiteral("icon"), ChatWords::icon(text(tool, "kind")) },
            { QStringLiteral("name"), text(tool, "name") },
            { QStringLiteral("title"), target.isEmpty() ? text(tool, "name") : target },
            { QStringLiteral("command"), command },
            { QStringLiteral("lines"), lines },
            { QStringLiteral("always"), always }, { QStringLiteral("alwaysCode"), code },
            { QStringLiteral("sessionOnly"), permission.value(QStringLiteral("session")).toBool() },
            { QStringLiteral("helper"), text(values, "helper") } });
    } else if (kind == QStringLiteral("question")) {
        const auto questions = values.value(QStringLiteral("questions")).toArray();
        QVariantList shapedQuestions;
        QStringList topics;
        for (const auto& value : questions) {
            const auto question = value.toObject();
            if (!text(question, "header").isEmpty())
                topics.append(text(question, "header"));
            QVariantList options;
            for (const auto& option : question.value(QStringLiteral("options")).toArray())
                options.append(QVariantMap { { QStringLiteral("label"), text(option.toObject(), "label") },
                    { QStringLiteral("description"), text(option.toObject(), "description") } });
            shapedQuestions.append(QVariantMap { { QStringLiteral("question"), text(question, "question") },
                { QStringLiteral("multiple"), question.value(QStringLiteral("multiple")).toBool() },
                { QStringLiteral("optional"), question.value(QStringLiteral("optional")).toBool() },
                { QStringLiteral("options"), options } });
        }
        shaped.insert({ { QStringLiteral("questions"), shapedQuestions },
            { QStringLiteral("topics"), topics.join(QStringLiteral(" · ")) },
            { QStringLiteral("direct"), questions.size() == 1
                    && !questions.first().toObject().value(QStringLiteral("optional")).toBool()
                    && !questions.first().toObject().value(QStringLiteral("multiple")).toBool() } });
    } else if (kind == QStringLiteral("plan")) {
        QVariantList choices;
        for (const auto& choice : values.value(QStringLiteral("choices")).toArray())
            choices.append(QVariantMap { { QStringLiteral("choice"), choice.toString() },
                { QStringLiteral("label"), planLabel(choice.toString()) } });
        shaped.insert({ { QStringLiteral("blocks"), blocks(text(ask, "id") + QStringLiteral(".ask"), text(values, "text")) },
            { QStringLiteral("choices"), choices } });
    }
    return shaped;
}

QVariantMap SessionChat::shapedFacts() const
{
    const auto& facts = m_chat->facts;
    QVariantMap shaped { { QStringLiteral("agent"), text(facts, "agent") }, { QStringLiteral("model"), text(facts, "model") },
        { QStringLiteral("effort"), text(facts, "effort") },
        { QStringLiteral("background"), facts.value(QStringLiteral("background")).toInt() } };
    const auto mode = text(facts, "mode");
    shaped.insert({ { QStringLiteral("mode"), mode }, { QStringLiteral("modeLabel"), ChatWords::mode(mode) },
        { QStringLiteral("modeIcon"), ChatWords::modeIcon(mode) } });
    const auto context = facts.value(QStringLiteral("context")).toObject();
    if (!context.isEmpty()) {
        shaped.insert({ { QStringLiteral("context"), context.value(QStringLiteral("used")).toInt() },
            { QStringLiteral("contextLevel"), context.value(QStringLiteral("level")).toString() } });
        const QLocale locale;
        shaped.insert(QStringLiteral("tokens"), tr("%1 of %2 tokens")
                .arg(locale.toString(static_cast<qint64>(context.value(QStringLiteral("tokens")).toDouble())),
                    locale.toString(static_cast<qint64>(context.value(QStringLiteral("window")).toDouble()))));
    }
    QVariantList limits;
    for (const auto& limit : facts.value(QStringLiteral("limits")).toArray())
        limits.append(AgentLauncherModel::describedLimit(limit.toObject().toVariantMap()));
    shaped.insert(QStringLiteral("limits"), limits);
    shaped.insert(QStringLiteral("limit"), AgentLauncherModel::nearestLimit(limits, {}));
    const auto cost = facts.value(QStringLiteral("cost")).toDouble();
    shaped.insert(QStringLiteral("cost"), cost > 0 ? ChatWords::cost(cost) : QString {});
    const auto credits = facts.value(QStringLiteral("credits")).toObject();
    if (!credits.isEmpty()) {
        const auto spent = credits.value(QStringLiteral("used")).toDouble();
        QVariantMap shown { { QStringLiteral("spent"), ChatWords::credits(spent) } };
        const auto limit = credits.value(QStringLiteral("limit"));
        if (limit.isDouble()) {
            shown.insert({ { QStringLiteral("limit"), ChatWords::credits(limit.toDouble()) },
                { QStringLiteral("used"), credits.value(QStringLiteral("share")).toInt() },
                { QStringLiteral("level"), credits.value(QStringLiteral("level")).toString() } });
        }
        shaped.insert(QStringLiteral("credits"), shown);
    }
    return shaped;
}

void SessionChat::shape()
{
    if (m_destination != m_chat->destination) {
        m_destination = m_chat->destination;
        m_reading.clear();
        if (!m_opened.isEmpty()) {
            m_opened.clear();
            emit openedChanged();
        }
        emit conversationChanged();
    }
    m_needsShape = m_visible == 0;
    if (m_needsShape)
        return;
    QVariantList peers;
    for (const auto& value : m_chat->peers) {
        const auto peer = value.toObject();
        peers.append(QVariantMap { { QStringLiteral("terminal"), text(peer, "terminal") }, { QStringLiteral("name"), text(peer, "name") },
            { QStringLiteral("agent"), text(peer, "agent") }, { QStringLiteral("place"), text(peer, "place") } });
    }
    if (peers != m_peers) {
        m_peers = peers;
        emit peersChanged();
    }
    QJsonObject starting;
    for (const auto& value : m_chat->queued) {
        const auto waiting = value.toObject();
        if (waiting.value(QStringLiteral("starting")).toBool()) {
            starting = waiting;
            break;
        }
    }
    const auto live = working();
    auto folded = rows(m_chat->items, m_chat->rows);
    if (!starting.isEmpty()) {
        auto& row = folded.emplaceBack();
        row.id = text(starting, "id");
        row.kind = QStringLiteral("person");
        row.item = { { QStringLiteral("body"), starting } };
    }
    QVariantList lines;
    QVariantList album;
    QSet<QString> inAlbum;
    const auto addToAlbum = [&album, &inAlbum](const QVariantList& pictures) {
        for (const auto& picture : pictures) {
            const auto name = picture.toMap().value(QStringLiteral("name")).toString();
            if (name.isEmpty() || inAlbum.contains(name))
                continue;
            inAlbum.insert(name);
            album.append(picture);
        }
    };
    std::optional<QDate> day;
    bool agentBefore = false;
    QSet<QString> kept;
    QSet<QString> expandable;
    QHash<QString, Written> written;
    for (const auto& row : std::as_const(folded)) {
        if (row.at > 0) {
            const auto date = QDateTime::fromMSecsSinceEpoch(row.at).date();
            if (day && *day != date) {
                lines.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("day.") + row.id },
                    { QStringLiteral("kind"), QStringLiteral("day") }, { QStringLiteral("at"), row.at } });
                agentBefore = false;
            }
            day = date;
        }
        const bool agents = row.agents();
        QVariantMap line { { QStringLiteral("id"), row.id }, { QStringLiteral("kind"), row.kind },
            { QStringLiteral("at"), row.at }, { QStringLiteral("agents"), agents }, { QStringLiteral("lead"), agents && !agentBefore } };
        agentBefore = agents;
        if (row.kind == QStringLiteral("person")) {
            const auto values = body(row.item);
            const auto by = values.value(QStringLiteral("by")).toObject();
            const auto pictures = shownPictures(values.value(QStringLiteral("pictures")), row.id);
            line.insert({ { QStringLiteral("text"), text(values, "text") }, { QStringLiteral("byId"), text(by, "id") },
                { QStringLiteral("byName"), text(by, "name") }, { QStringLiteral("pictures"), pictures },
                { QStringLiteral("files"), fileNames(values) } });
            if (const auto relay = values.value(QStringLiteral("relay")).toObject(); !relay.isEmpty()) {
                const auto session = text(relay, "session");
                QString sessionId;
                if (!session.isEmpty()) {
                    for (const auto& entry : std::as_const(m_peers)) {
                        const auto peer = entry.toMap();
                        const auto peerName = peer.value(QStringLiteral("name")).toString();
                        if (peerName == session || peerName.compare(session, Qt::CaseInsensitive) == 0) {
                            sessionId = peer.value(QStringLiteral("terminal")).toString();
                            if (peerName == session)
                                break;
                        }
                    }
                }
                line.insert(QStringLiteral("relay"),
                    QVariantMap {
                        { QStringLiteral("person"), text(relay, "person") },
                        { QStringLiteral("agent"), text(relay, "agent") },
                        { QStringLiteral("agentLabel"), text(relay, "agentLabel") },
                        { QStringLiteral("session"), session },
                        { QStringLiteral("sessionId"), sessionId },
                        { QStringLiteral("project"), text(relay, "project") },
                        { QStringLiteral("count"), relay.value(QStringLiteral("count")).toInt() },
                    });
            }
            insertMentions(line, values);
            addToAlbum(pictures);
        } else if (row.kind == QStringLiteral("pictures")) {
            const auto values = body(row.item);
            const auto pictures = shownPictures(values.value(QStringLiteral("pictures")), row.id, text(values, "text"));
            line.insert({ { QStringLiteral("text"), text(values, "text") }, { QStringLiteral("pictures"), pictures } });
            addToAlbum(pictures);
        } else if (row.kind == QStringLiteral("reasoning")) {
            expandable.insert(row.id);
            line.insert({ { QStringLiteral("text"), text(body(row.item), "text") }, { QStringLiteral("live"), row.live } });
            if (row.live)
                written.insert(row.id, Written { .line = lines.size() });
        } else if (row.kind == QStringLiteral("canvasFile")) {
            line.insert(body(row.item).toVariantMap());
        } else if (row.kind == QStringLiteral("sources")) {
            expandable.insert(row.id);
            line.insert(body(row.item).toVariantMap());
        } else if (row.kind == QStringLiteral("answer") || row.kind == QStringLiteral("plan")) {
            kept.insert(row.id);
            showProse(row.id, row.text);
            if (row.live)
                written.insert(row.id, Written { .line = lines.size(), .prose = true });
            line.insert({ { QStringLiteral("live"), row.live }, { QStringLiteral("text"), row.text },
                { QStringLiteral("ends"), !row.close.isEmpty() } });
            if (!row.close.isEmpty())
                insertClose(line, row.close);
        } else if (row.kind == QStringLiteral("work")) {
            expandable.insert(row.id);
            expandable.insert(row.id + QStringLiteral(".rail"));
            expandable.insert(row.id + QStringLiteral(".thought"));
            expandable.insert(row.id + QStringLiteral(".files"));
            const auto stepCount = row.trail.value(QStringLiteral("steps")).toInt();
            const auto decisionsCount = row.trail.value(QStringLiteral("decisions")).toInt();
            const auto helpersCount = row.trail.value(QStringLiteral("helpers")).toInt();
            const auto failedCount = row.trail.value(QStringLiteral("failed")).toInt();
            const auto asking = row.trail.value(QStringLiteral("asking")).toBool();
            const auto duration = row.trail.value(QStringLiteral("ms")).toInteger();
            const auto batches = row.trail.value(QStringLiteral("batches")).toArray();
            QStringList reasoningTexts;
            QVariantList pictures;
            QSet<QString> seenPictures;
            QStringList pictureFiles;
            QVariantList changedFiles;
            QHash<QString, qsizetype> changedIndex;
            int changedAdded = 0;
            int changedRemoved = 0;
            QString firstFailed;
            QString firstHelper;

            const auto mergeFileEntry = [](QVariantList& list, QHash<QString, qsizetype>& idxMap, const QVariantMap& entry) {
                const auto path = entry.value(QStringLiteral("path")).toString();
                if (idxMap.contains(path)) {
                    const auto idx = idxMap.value(path);
                    auto existing = list.at(idx).toMap();
                    existing.insert(QStringLiteral("added"),
                        existing.value(QStringLiteral("added")).toInt() + entry.value(QStringLiteral("added")).toInt());
                    existing.insert(QStringLiteral("removed"),
                        existing.value(QStringLiteral("removed")).toInt() + entry.value(QStringLiteral("removed")).toInt());
                    auto lines = existing.value(QStringLiteral("lines")).toList();
                    const auto incoming = entry.value(QStringLiteral("lines")).toList();
                    bool more = existing.value(QStringLiteral("more")).toBool() || entry.value(QStringLiteral("more")).toBool();
                    for (const auto& l : incoming) {
                        if (lines.size() >= mostChangeLines) {
                            more = true;
                            break;
                        }
                        lines.append(l);
                    }
                    existing.insert(QStringLiteral("lines"), lines);
                    existing.insert(QStringLiteral("more"), more);
                    list[idx] = existing;
                } else {
                    idxMap.insert(path, list.size());
                    list.append(entry);
                }
            };

            QVariantList railEntries;
            QVariantList pendingBatchFiles;
            QHash<QString, qsizetype> pendingBatchIndex;
            QString pendingBatchId;
            int pendingBatchAdded = 0;
            int pendingBatchRemoved = 0;
            const auto flushFileBatch = [&] {
                if (pendingBatchId.isEmpty())
                    return;
                const auto batchId = QStringLiteral("files.") + pendingBatchId;
                expandable.insert(batchId);
                railEntries.append(QVariantMap {
                    { QStringLiteral("id"), batchId },
                    { QStringLiteral("kind"), QStringLiteral("fileBatch") },
                    { QStringLiteral("count"), static_cast<int>(pendingBatchFiles.size()) },
                    { QStringLiteral("added"), pendingBatchAdded },
                    { QStringLiteral("removed"), pendingBatchRemoved },
                    { QStringLiteral("files"), pendingBatchFiles },
                });
                pendingBatchFiles.clear();
                pendingBatchIndex.clear();
                pendingBatchId.clear();
                pendingBatchAdded = 0;
                pendingBatchRemoved = 0;
            };

            qsizetype batch = 0;
            for (qsizetype index = 0; index < row.work.size(); ++index) {
                const auto& item = row.work.at(index);
                if (batch < batches.size() && index == batches.at(batch).toObject().value(QStringLiteral("end")).toInt()) {
                    flushFileBatch();
                    ++batch;
                }
                const bool batched = batch < batches.size() && index >= batches.at(batch).toObject().value(QStringLiteral("start")).toInt();
                const auto itemKind = kindOf(item);
                const auto id = text(item, "id");
                if (itemKind == QStringLiteral("reasoning")) {
                    const auto thought = text(body(item), "text");
                    if (!thought.isEmpty())
                        reasoningTexts.append(thought);
                    continue;
                }
                if (itemKind != QStringLiteral("tool"))
                    continue;
                const auto tool = toolOf(item);
                if (detailKind(tool) == QStringLiteral("plan"))
                    kept.insert(id + QStringLiteral(".plan"));
                if (detailKind(tool) == QStringLiteral("agent"))
                    kept.insert(id + QStringLiteral(".said"));
                const auto shown = step(item);
                const auto mark = workMark(tool);
                if (mark == WorkMark::Failed && firstFailed.isEmpty())
                    firstFailed = id;
                if (text(tool, "kind") == QStringLiteral("agent") && firstHelper.isEmpty())
                    firstHelper = id;
                if (shown.value(QStringLiteral("opens")).toBool())
                    expandable.insert(id);
                const auto images = shown.value(QStringLiteral("pictures")).toList();
                addToAlbum(images);
                for (const auto& image : images) {
                    const auto name = image.toMap().value(QStringLiteral("name")).toString();
                    if (name.isEmpty() || seenPictures.contains(name))
                        continue;
                    seenPictures.insert(name);
                    pictures.append(image);
                }
                const auto reference = shown.value(QStringLiteral("pictureReference")).toString();
                if (!reference.isEmpty())
                    pictureFiles.append(reference);

                if (text(tool, "state") == QStringLiteral("done") && detailKind(tool) == QStringLiteral("change")) {
                    const auto detail = shown.value(QStringLiteral("detail")).toMap();
                    const auto detailFiles = detail.value(QStringLiteral("files")).toList();
                    if (batched && pendingBatchId.isEmpty())
                        pendingBatchId = id;
                    for (qsizetype fileIdx = 0; fileIdx < detailFiles.size(); ++fileIdx) {
                        const auto fileMap = detailFiles.at(fileIdx).toMap();
                        const auto path = fileMap.value(QStringLiteral("display")).toString();
                        const auto slash = path.lastIndexOf(u'/');
                        const auto trimmed = path.startsWith(u'/') ? path.mid(1) : path;
                        const auto firstSlash = trimmed.indexOf(u'/');
                        const auto added = fileMap.value(QStringLiteral("added")).toInt();
                        const auto removed = fileMap.value(QStringLiteral("removed")).toInt();
                        changedAdded += added;
                        changedRemoved += removed;
                        QVariantMap fileEntry {
                            { QStringLiteral("id"), detailFiles.size() == 1 ? id : id + u'.' + QString::number(fileIdx) },
                            { QStringLiteral("path"), path },
                            { QStringLiteral("dir"), slash >= 0 ? path.left(slash + 1) : QString {} },
                            { QStringLiteral("name"), SessionCatalogModel::folderName(path) },
                            { QStringLiteral("topDir"), firstSlash >= 0 ? trimmed.left(firstSlash + 1) : QString {} },
                            { QStringLiteral("added"), added },
                            { QStringLiteral("removed"), removed },
                            { QStringLiteral("lines"), fileMap.value(QStringLiteral("lines")).toList() },
                            { QStringLiteral("more"), fileMap.value(QStringLiteral("more")).toBool() },
                        };
                        mergeFileEntry(changedFiles, changedIndex, fileEntry);
                        if (batched) {
                            mergeFileEntry(pendingBatchFiles, pendingBatchIndex, fileEntry);
                            pendingBatchAdded += added;
                            pendingBatchRemoved += removed;
                        }
                    }
                }
                if (!batched) {
                    if (open(tool) && detailKind(tool) == QStringLiteral("command"))
                        written.insert(id, Written { .line = lines.size(), .entry = railEntries.size() });
                    railEntries.append(shown);
                }
            }
            flushFileBatch();

            pictureFiles.removeDuplicates();
            QString summary;
            if (asking) {
                summary = QCoreApplication::translate("ChatStep", "Needs your answer");
            } else if (stepCount == 0) {
                summary = tr("Thought");
            } else {
                const auto stepsText = tr("%n steps", "", stepCount);
                summary = decisionsCount > 0 ? tr("%1, %2").arg(stepsText, tr("%n decisions", "", decisionsCount)) : stepsText;
            }
            line.insert({
                { QStringLiteral("summary"), summary },
                { QStringLiteral("stepsCount"), stepCount },
                { QStringLiteral("failedCount"), failedCount },
                { QStringLiteral("helpersCount"), helpersCount },
                { QStringLiteral("duration"), duration >= 1000 ? ChatWords::duration(duration) : QString {} },
                { QStringLiteral("reasoning"), reasoningTexts },
                { QStringLiteral("pictures"), pictures },
                { QStringLiteral("pictureFiles"), pictureFiles.join(QStringLiteral(" · ")) },
                { QStringLiteral("changedFiles"), changedFiles },
                { QStringLiteral("changedAdded"), changedAdded },
                { QStringLiteral("changedRemoved"), changedRemoved },
                { QStringLiteral("firstFailed"), firstFailed },
                { QStringLiteral("firstHelper"), firstHelper },
                { QStringLiteral("railEntries"), railEntries },
            });
            if (asking || failedCount)
                line.insert(QStringLiteral("indicator"), asking ? QStringLiteral("question") : QStringLiteral("failed"));
        } else if (row.kind == QStringLiteral("end") && !row.close.isEmpty()) {
            if (!row.text.isEmpty())
                line.insert(QStringLiteral("text"), row.text);
            insertClose(line, row.close);
        } else if (row.kind == QStringLiteral("note")) {
            const auto note = body(row.item).value(QStringLiteral("note")).toObject();
            line.insert({ { QStringLiteral("note"), row.text }, { QStringLiteral("error"), text(note, "error") },
                { QStringLiteral("text"), text(note, "text") } });
        }
        lines.append(line);
    }
    if (m_opened.removeIf([&expandable](const QString& id) { return !expandable.contains(id); }))
        emit openedChanged();
    if (!m_chat->now.isEmpty())
        lines.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("now") }, { QStringLiteral("kind"), QStringLiteral("now") },
            { QStringLiteral("agents"), true }, { QStringLiteral("lead"), !agentBefore }, { QStringLiteral("at"), 0 },
            { QStringLiteral("words"), nowWords() } });
    for (auto index = lines.size() - 1; index >= 0; --index) {
        auto line = lines.at(index).toMap();
        const auto kind = line.value(QStringLiteral("kind")).toString();
        const bool isFooter = (kind == QStringLiteral("end") && !line.value(QStringLiteral("text")).toString().isEmpty())
            || ((kind == QStringLiteral("answer") || kind == QStringLiteral("plan")) && line.value(QStringLiteral("ends")).toBool());
        if (isFooter) {
            line.insert(QStringLiteral("latest"), true);
            lines[index] = line;
            break;
        }
    }
    m_written = written;
    m_thread.setValues(lines);
    const bool empty = folded.isEmpty() && !live;
    if (empty != m_empty) {
        m_empty = empty;
        emit threadChanged();
    }
    if (!m_ask.isEmpty())
        kept.insert(m_ask.value(QStringLiteral("id")).toString() + QStringLiteral(".ask"));
    QVariantList queued;
    for (const auto& value : m_chat->queued) {
        const auto waiting = value.toObject();
        if (waiting.value(QStringLiteral("starting")).toBool())
            continue;
        const auto pictures = shownPictures(waiting.value(QStringLiteral("pictures")), QStringLiteral("queued.") + text(waiting, "id"));
        QVariantMap entry { { QStringLiteral("id"), text(waiting, "id") }, { QStringLiteral("text"), text(waiting, "text") },
            { QStringLiteral("refused"), text(waiting, "refused") },
            { QStringLiteral("terminal"), waiting.value(QStringLiteral("terminal")).toBool() },
            { QStringLiteral("given"), text(waiting, "given") }, { QStringLiteral("pictures"), pictures },
            { QStringLiteral("files"), fileNames(waiting) } };
        insertMentions(entry, waiting);
        queued.append(entry);
        addToAlbum(pictures);
    }
    if (queued != m_queued) {
        m_queued = queued;
        emit queuedChanged();
    }
    if (album != m_album) {
        m_album = album;
        emit albumChanged();
    }
    QVariantList tasks;
    const bool unfinished = std::ranges::any_of(m_chat->tasks, [](const QJsonValue& task) {
        return text(task.toObject(), "state") != QStringLiteral("done");
    });
    if (unfinished) {
        for (const auto& task : m_chat->tasks)
            tasks.append(QVariantMap { { QStringLiteral("text"), text(task.toObject(), "text") },
                { QStringLiteral("state"), text(task.toObject(), "state") } });
    }
    if (tasks != m_tasks) {
        m_tasks = tasks;
        emit tasksChanged();
    }
    QVariantList helpers;
    for (const auto& value : std::as_const(m_chat->helpers)) {
        const auto detail = value.toObject();
        const auto key = text(detail, "id") + QStringLiteral(".said");
        kept.insert(key);
        const auto lines = said(key, text(detail, "said"));
        QVariantMap helper { { QStringLiteral("id"), text(detail, "id") }, { QStringLiteral("name"), text(detail, "name") },
            { QStringLiteral("task"), text(detail, "task") }, { QStringLiteral("steps"), detail.value(QStringLiteral("steps")).toInt() },
            { QStringLiteral("said"), lines.rich }, { QStringLiteral("saidWords"), lines.plain } };
        const auto doing = detail.value(QStringLiteral("doing")).toObject();
        if (!doing.isEmpty())
            helper.insert(QStringLiteral("doing"), QVariantMap { { QStringLiteral("kind"), text(doing, "kind") },
                { QStringLiteral("target"), text(doing, "target") }, { QStringLiteral("icon"), ChatWords::icon(text(doing, "kind")) } });
        helpers.append(helper);
    }
    retainProse(kept);
    if (helpers != m_helpers) {
        m_helpers = helpers;
        emit helpersChanged();
    }
    const auto facts = shapedFacts();
    if (facts != m_facts) {
        m_facts = facts;
        emit factsChanged();
    }
    QVariantList commands;
    for (const auto& value : m_chat->commands) {
        const auto command = value.toObject();
        commands.append(QVariantMap { { QStringLiteral("name"), text(command, "name") },
            { QStringLiteral("description"), text(command, "description") }, { QStringLiteral("opens"), text(command, "opens") },
            { QStringLiteral("terminal"), command.value(QStringLiteral("terminal")).toBool() },
            { QStringLiteral("origin"), text(command, "origin") }, { QStringLiteral("hint"), text(command, "hint") } });
    }
    if (commands != m_commands) {
        m_commands = commands;
        emit commandsChanged();
    }
    QVariantList settings;
    for (const auto& value : m_chat->settings) {
        const auto setting = value.toObject();
        QStringList options;
        for (const auto& option : setting.value(QStringLiteral("options")).toArray())
            options.append(option.toString());
        settings.append(QVariantMap { { QStringLiteral("key"), text(setting, "key") }, { QStringLiteral("label"), text(setting, "label") },
            { QStringLiteral("description"), text(setting, "description") }, { QStringLiteral("kind"), text(setting, "kind") },
            { QStringLiteral("value"), text(setting, "value") }, { QStringLiteral("options"), options },
            { QStringLiteral("locked"), setting.value(QStringLiteral("locked")).toBool() },
            { QStringLiteral("refusal"), text(setting, "refusal") } });
    }
    if (settings != m_settings) {
        m_settings = settings;
        emit settingsChanged();
    }
}

QString SessionChat::control(const QString& draft) const
{
    const auto words = draft.trimmed();
    if (m_draft.literal || asking() || !words.startsWith(u'/'))
        return {};
    const auto name = words.sliced(1);
    for (const auto& command : m_commands) {
        const auto values = command.toMap();
        if (values.value(QStringLiteral("name")).toString() == name)
            return values.value(QStringLiteral("opens")).toString();
    }
    return {};
}

void SessionChat::follow(const QString& link, const QString& otherComputer)
{
    const auto decision = followLink(link, otherComputer);
    if (decision.action == LinkDecision::Action::Ask)
        emit linkQuestionRequested(decision.url, decision.shown);
    else if (decision.action == LinkDecision::Action::Refuse)
        emit linkRefused(decision.shown, decision.reason);
}

SessionChats::SessionChats(CanvasDocuments& documents, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
    , m_documents(documents)
    , m_sessions(sessions)
{
    connect(&documents, &CanvasDocuments::opened, this, [this](const QString& pipe) {
        if (auto* chat = byPipe(pipe))
            chat->pipeOpened();
    });
    connect(&documents, &CanvasDocuments::chatReceived, this, [this](const QString& pipe, const QByteArray& frame) {
        if (auto* chat = byPipe(pipe))
            chat->receive(frame);
    });
    connect(&documents, &CanvasDocuments::lost, this, [this](const QString& pipe, const QString& reason) {
        if (auto* chat = byPipe(pipe))
            chat->lose(reason);
    });
    connect(&documents, &CanvasDocuments::closed, this, [this](const QString& pipe) {
        if (auto* chat = byPipe(pipe))
            chat->pipeClosed();
    });
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &SessionChats::forgetClosed);
}

SessionChat* SessionChats::chat(const QString& sessionId)
{
    auto* chat = m_chats.value(sessionId);
    if (chat == nullptr) {
        chat = new SessionChat(m_documents, sessionId, this);
        m_chats.insert(sessionId, chat);
    }
    return chat;
}

QString SessionChats::modelName(const QString& model, const QVariantMap& models)
{
    return ChatWords::modelName(model, models);
}

QString SessionChats::modeIcon(const QString& mode)
{
    return ChatWords::modeIcon(mode);
}

void SessionChats::apply(const QJsonObject& event)
{
    if (const auto done = m_pictureRequests.take(event.value(QStringLiteral("requestId")).toString())) {
        const auto file = event.value(QStringLiteral("type")).toString() == QStringLiteral("chat.result")
            ? event.value(QStringLiteral("file")).toString() : QString {};
        if (file.isEmpty())
            qInfo().noquote() << "A picture of a chat did not come:" << event.value(QStringLiteral("message")).toString();
        done(file);
        return;
    }
    for (auto* chat : std::as_const(m_chats)) {
        if (chat->answered(event))
            return;
    }
}

void SessionChats::abandonPending(const QString& reason)
{
    for (auto* chat : std::as_const(m_chats))
        chat->abandonSend(reason);
    for (const auto& done : std::exchange(m_pictureRequests, {}))
        done({});
}

void SessionChats::reopenWatched()
{
    for (auto* chat : std::as_const(m_chats))
        chat->openIfNeeded();
}

void SessionChats::reset()
{
    // The catalog has changed account. A tile can still be waiting for QML to detach.
    for (auto* chat : std::exchange(m_chats, {}))
        chat->retire();
    for (const auto& done : std::exchange(m_pictureRequests, {}))
        done({});
}

void SessionChat::retire()
{
    m_documents.clear();
    pipeClosed();
    deleteLater();
}

void SessionChats::pictureFile(const QString& sessionId, const QString& name, bool smallCopy, std::function<void(const QString&)> done)
{
    const auto* chat = m_chats.value(sessionId);
    const auto pipe = chat ? m_documents.connection(chat->pipe()) : QString {};
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject asked { { QStringLiteral("type"), QStringLiteral("chat.picture") }, { QStringLiteral("requestId"), request },
        { QStringLiteral("pipe"), pipe }, { QStringLiteral("name"), name }, { QStringLiteral("small"), smallCopy } };
    if (pipe.isEmpty() || !m_documents.commands().send(QJsonDocument(asked).toJson(QJsonDocument::Compact))) {
        done({});
        return;
    }
    m_pictureRequests.insert(request, std::move(done));
}

void SessionChats::copyPicture(const QString& sessionId, const QString& name)
{
    pictureFile(sessionId, name, false, [](const QString& file) {
        if (file.isEmpty())
            return;
        QThreadPool::globalInstance()->start([file] {
            QImageReader reader(file);
            reader.setAutoTransform(true);
            auto picture = reader.read();
            if (picture.isNull()) {
                qInfo().noquote() << "A picture of a chat could not be read:" << reader.errorString();
                return;
            }
            QMetaObject::invokeMethod(QCoreApplication::instance(),
                [picture = std::move(picture)] { QGuiApplication::clipboard()->setImage(picture); });
        });
    });
}

void SessionChats::savePicture(const QString& sessionId, const QString& name)
{
    pictureFile(sessionId, name, false, [owner = QPointer(this), name](const QString& file) {
        if (file.isEmpty())
            return;
        QThreadPool::globalInstance()->start([owner, name, file] {
            QFile picture(file);
            if (!picture.open(QIODevice::ReadOnly))
                return;
            QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, name, content = picture.readAll()] {
                if (owner)
                    emit owner->copyReady(name, content);
            });
        });
    });
}

void SessionChats::sendAlone(const QString& request, const QString& sessionId, const QString& incarnation, const QString& agent,
    const QString& words)
{
    chat(sessionId)->sendAlone(words, agent, incarnation, [this, request](const bool sent) { emit aloneSent(request, sent); });
}

SessionChat* SessionChats::byPipe(const QString& pipe) const
{
    if (pipe.isEmpty())
        return nullptr;
    for (auto* chat : m_chats) {
        if (chat->pipe() == pipe)
            return chat;
    }
    return nullptr;
}

void SessionChats::forgetClosed()
{
    for (auto entry = m_chats.begin(); entry != m_chats.end();) {
        if (!m_sessions.containsSession(entry.key()) && !entry.value()->watched() && !entry.value()->sending()) {
            entry.value()->deleteLater();
            entry = m_chats.erase(entry);
        } else {
            ++entry;
        }
    }
}

}
