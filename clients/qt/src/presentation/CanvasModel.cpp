#include "presentation/CanvasModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/Link.hpp"
#include "runtime/CommandSink.hpp"
#include "runtime/RuntimeCall.hpp"

#include <kodosi_runtime.h>

#include <QDesktopServices>
#include <QDir>
#include <QJsonArray>
#include <QSet>
#include <QTimer>

#include <algorithm>
#include <memory>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto browserItem = u"browser"_s;
const auto screenItem = u"screen"_s;

quint64 windowRevision(const SessionCatalogModel::Session& session)
{
    const bool own = session.isOwner && session.projectId.isEmpty() && session.sharedWith.isEmpty();
    return own && session.canType() && !session.stalled ? static_cast<quint64>(session.canvas["desktopRevision"_L1].toInteger()) : 0;
}

/// What the runtime's canvas view reads of a canvas.
QJsonObject seenOf(const QJsonObject& canvas)
{
    QJsonArray files;
    for (const auto& item : canvas["items"_L1].toArray())
        files.append(QJsonObject { { u"key"_s, item["key"_L1] }, { u"changed"_s, item["changed"_L1] } });
    QJsonObject seen { { u"files"_s, files }, { screenItem, canvas[screenItem].isObject() } };
    if (const auto browser = canvas[browserItem]; browser.isObject())
        seen.insert(browserItem, browser["changed"_L1]);
    for (const auto mark : { "open"_L1, "change"_L1 }) {
        if (canvas[mark].isObject())
            seen.insert(mark, canvas[mark]);
    }
    return seen;
}

QString answerOf(const auto& ask)
{
    return QString::fromUtf8(runtimeAnswer(ask).value_or(QByteArray {}));
}
}

CanvasModel::CanvasModel(CommandSink& commands, SessionCatalogModel& sessions, quint64 started, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_sessions(sessions)
    , m_started(started)
{
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &CanvasModel::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasModel::observe);
}

void CanvasModel::observe()
{
    QSet<QString> there;
    bool windowsGone = false;
    for (const auto* session : m_sessions.canvasOwners()) {
        there.insert(session->id);
        auto& canvas = m_canvases[session->id];
        windowsGone = observeDesktop(*session, canvas) || windowsGone;
        if (session->canvas[browserItem]["state"_L1] != "asleep"_L1)
            canvas.woken = false;
        QJsonObject action { { u"type"_s, u"observe"_s },
            { u"connected"_s, session->local() || session->connectionState == "connected"_L1 } };
        if (!session->canvas.isEmpty())
            action.insert("canvas"_L1, seenOf(session->canvas));
        if (session->local())
            action.insert("started"_L1, static_cast<qint64>(m_started));
        if (canvas.seen != action) {
            canvas.seen = action;
            step(session->id, action);
        }
    }
    m_canvases.removeIf([&](const auto& entry) {
        const bool gone = !there.contains(entry.key());
        windowsGone = windowsGone || (gone && entry->desktop);
        return gone;
    });
    if (windowsGone)
        emit desktopChanged();
    if (m_views.removeIf([&there](const auto& entry) { return !there.contains(entry.key()); }) > 0)
        emit changed();
}

// Takes one action on a session's canvas view through the runtime, which owns the rule
// (runtime/src/canvas/view.rs), and keeps what it says to draw.
QJsonObject CanvasModel::step(const QString& sessionId, const QJsonObject& action)
{
    auto& canvas = m_canvases[sessionId];
    auto next = runtimeStep(kodosi_canvas_step, canvas.view, action);
    if (next.isEmpty())
        return {};
    if (const auto current = next.value("drawn"_L1)["current"_L1]; m_watched.value(sessionId) > 0 && current.isString()) {
        const auto seen = runtimeStep(kodosi_canvas_step, next["view"_L1].toObject(), { { u"type"_s, u"saw"_s }, { u"key"_s, current } });
        for (const auto part : { "view"_L1, "drawn"_L1 })
            next.insert(part, seen[part]);
    }
    canvas.view = next["view"_L1].toObject();
    const auto drawn = next["drawn"_L1].toObject().toVariantMap();
    if (m_views.value(sessionId) != drawn) {
        m_views.insert(sessionId, drawn);
        emit changed();
    }
    return next;
}

void CanvasModel::pick(const QString& sessionId, const QString& key)
{
    step(sessionId, { { u"type"_s, u"pick"_s }, { u"key"_s, key } });
}

bool CanvasModel::showsSomething(const QString& sessionId) const
{
    const auto* session = m_sessions.session(sessionId);
    return session
        && (m_views.value(sessionId).toMap().value(u"emptyFiles"_s).toBool() || !session->canvas["items"_L1].toArray().isEmpty()
            || holds(sessionId, browserItem) || holds(sessionId, screenItem));
}

void CanvasModel::show(const QString& sessionId, const QString& section)
{
    auto& canvas = m_canvases[sessionId];
    canvas.fresh = section != "files"_L1 && !holds(sessionId, section);
    canvas.chosen = section == "files"_L1 ? QString {} : section;
    const bool fresh = canvas.fresh;
    if (!canvas.chosen.isEmpty())
        emit videoChosen(sessionId, section);
    step(sessionId, { { u"type"_s, fresh ? u"expect"_s : u"show"_s }, { u"kind"_s, section } });
    if (fresh && section == browserItem)
        wake(sessionId);
    else if (fresh)
        expect(sessionId, { { u"type"_s, u"showScreen"_s } });
}

void CanvasModel::open(const QString& sessionId, const QString& section)
{
    if (section.isEmpty())
        step(sessionId, { { u"type"_s, u"open"_s } });
    else
        show(sessionId, section);
}

void CanvasModel::showShelf(const QString& sessionId, bool shown)
{
    step(sessionId, { { u"type"_s, u"shelf"_s }, { u"shown"_s, shown } });
}

void CanvasModel::watch(const QString& sessionId, bool shown)
{
    m_watched[sessionId] += shown ? 1 : -1;
    if (const auto current = m_views.value(sessionId).toMap().value(u"current"_s).toString(); shown && !current.isEmpty())
        step(sessionId, { { u"type"_s, u"saw"_s }, { u"key"_s, current } });
}

void CanvasModel::reveal(const QString& sessionId, const QString& key)
{
    step(sessionId, { { u"type"_s, u"reveal"_s }, { u"key"_s, key } });
}

bool CanvasModel::follow(const QString& sessionId, bool open, bool opens)
{
    return step(sessionId, { { u"type"_s, u"follow"_s }, { u"open"_s, open }, { u"opens"_s, opens } })["revealed"_L1].toBool();
}

void CanvasModel::closeCanvas(const QString& sessionId)
{
    m_canvases[sessionId].chosen.clear();
    step(sessionId, { { u"type"_s, u"shut"_s } });
}

bool CanvasModel::hostsSession(const QString& sessionId) const
{
    const auto* session = m_sessions.session(sessionId);
    return session && session->local();
}

bool CanvasModel::holds(const QString& sessionId, const QString& key) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!session)
        return false;
    if (key == browserItem || key == screenItem)
        return session->canvas[key].isObject();
    return std::ranges::any_of(session->canvas["items"_L1].toArray(), [&key](const QJsonValue& item) { return item["key"_L1] == key; });
}

bool CanvasModel::takeChoice(const QString& sessionId, const QString& section)
{
    const auto canvas = m_canvases.find(sessionId);
    if (canvas == m_canvases.end() || canvas->chosen != section)
        return false;
    canvas->chosen.clear();
    return true;
}

bool CanvasModel::opensBrowser(const QString& sessionId) const
{
    const auto canvas = m_canvases.constFind(sessionId);
    return canvas != m_canvases.cend() && canvas->fresh && canvas->chosen == browserItem;
}

void CanvasModel::expect(const QString& sessionId, const QJsonObject& request)
{
    m_commands.ask("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, request } }, this,
        [this, sessionId](const CommandSink::Answer& answer) {
            if (answer)
                return;
            // Nothing comes that the canvas could wait for.
            if (m_views.value(sessionId).toMap().value(u"opening"_s).toBool()) {
                m_canvases[sessionId].chosen.clear();
                step(sessionId, { { u"type"_s, u"expect"_s } });
            }
            m_commands.report(answer.error());
        });
}

void CanvasModel::wake(const QString& sessionId)
{
    expect(sessionId, { { u"type"_s, u"act"_s }, { u"action"_s, QJsonObject { { u"do"_s, u"wake"_s } } } });
}

void CanvasModel::wakeAsleep(const QString& sessionId)
{
    const auto* session = m_sessions.session(sessionId);
    const auto browser = session ? session->canvas[browserItem].toObject() : QJsonObject {};
    auto& canvas = m_canvases[sessionId];
    if (browser["state"_L1] != "asleep"_L1 || !browser["problem"_L1].toString().isEmpty() || canvas.woken)
        return;
    const QJsonObject wakes { { u"type"_s, u"act"_s }, { u"action"_s, QJsonObject { { u"do"_s, u"wake"_s } } } };
    canvas.woken = m_commands.send("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, wakes } }).has_value();
}

void CanvasModel::request(const QString& sessionId, const QJsonObject& request)
{
    m_commands.perform("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, request } });
}

void CanvasModel::remove(const QString& sessionId, const QString& key)
{
    request(sessionId, { { u"type"_s, u"remove"_s }, { u"keys"_s, QJsonArray { key } } });
}

void CanvasModel::removeAll(const QString& sessionId)
{
    request(sessionId, { { u"type"_s, u"remove"_s }, { u"keys"_s, QJsonArray {} } });
}

void CanvasModel::trash(const QString& sessionId, const QString& key)
{
    request(sessionId, { { u"type"_s, u"trash"_s }, { u"key"_s, key } });
}

bool CanvasModel::attach(const QString& sessionId, const QUrl& file)
{
    return attach(sessionId, file, false, [this, sessionId](const QString& key) {
        if (key.isEmpty())
            return;
        m_canvases[sessionId].chosen.clear();
        reveal(sessionId, key);
    });
}

void CanvasModel::giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files)
{
    // The page gets every file that was chosen, in that order, or none.
    struct Giving {
        QStringList keys;
        qsizetype waiting;
    };
    const auto giving = std::make_shared<Giving>(QStringList(files.size()), files.size());
    const auto give = [this, sessionId, chooser, giving] {
        if (giving->waiting == 0)
            emit filesGiven(sessionId, chooser, giving->keys.contains(QString {}) ? QStringList {} : giving->keys);
    };
    give();
    for (qsizetype i = 0; i < files.size(); ++i) {
        attach(sessionId, files.at(i), true, [giving, give, i](const QString& key) {
            giving->keys[i] = key;
            --giving->waiting;
            give();
        });
    }
}

bool CanvasModel::attach(const QString& sessionId, const QUrl& file, bool toPage, std::function<void(const QString& key)> done)
{
    if (!file.isLocalFile()) {
        m_commands.report({ .message = unreadableFile(), .cause = {} });
        done({});
        return false;
    }
    const QJsonObject fields { { u"sessionId"_s, sessionId }, { u"path"_s, QDir::toNativeSeparators(file.toLocalFile()) },
        { u"page"_s, toPage } };
    return !m_commands.ask("canvas.attach"_L1, fields, this, [this, done = std::move(done)](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        done(answer ? answer->value("answer"_L1)["key"_L1].toString() : QString {});
    }).isEmpty();
}

QString CanvasModel::shownAt(const QString& sessionId, const QString& link) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!session)
        return {};
    const auto listed = [](const QJsonValue& entries, QLatin1StringView field) {
        QStringList values;
        for (const auto& entry : entries.toArray())
            values.append(entry[field].toString());
        return values.join(u'\n').toUtf8();
    };
    const auto address = link.toUtf8();
    const auto home = session->canvas["home"_L1].toString().toUtf8();
    const auto files = listed(session->canvas["items"_L1], "key"_L1);
    const auto pages = listed(session->canvas[browserItem]["tabs"_L1], "url"_L1);
    return answerOf([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_link(runtimeBytes(address), runtimeSize(address), runtimeBytes(home), runtimeSize(home),
            runtimeBytes(files), runtimeSize(files), runtimeBytes(pages), runtimeSize(pages), out, capacity);
    });
}

void CanvasModel::follow(const QString& sessionId, const QUrl& link)
{
    const auto* session = m_sessions.session(sessionId);
    const auto decision
        = decideLink(link.toString(QUrl::FullyEncoded), session && !session->local() ? session->computer() : QString {});
    switch (decision.action) {
    case LinkDecision::Action::Open:
        QDesktopServices::openUrl(decision.url);
        return;
    case LinkDecision::Action::Ask:
        emit linkQuestionRequested(sessionId, decision.url, decision.shown);
        return;
    case LinkDecision::Action::Refuse:
        emit linkRefused(sessionId, decision.shown, decision.reason);
        return;
    }
}

QString CanvasModel::question(const QString& sessionId, const QString& key, const QString& words) const
{
    QString address;
    if (const auto* session = m_sessions.session(sessionId); session && key == browserItem) {
        for (const auto& tab : session->canvas[browserItem]["tabs"_L1].toArray()) {
            if (tab["active"_L1].toBool())
                address = tab["url"_L1].toString();
        }
    }
    const auto place = key.toUtf8();
    const auto page = address.toUtf8();
    const auto said = words.toUtf8();
    return answerOf([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_question(runtimeBytes(place), runtimeSize(place), runtimeBytes(page), runtimeSize(page),
            runtimeBytes(said), runtimeSize(said), out, capacity);
    });
}

bool CanvasModel::Desktop::behind() const
{
    return revision > static_cast<quint64>(state["revision"_L1].toInteger());
}

QVariantMap CanvasModel::desktopWindows() const
{
    QVariantMap windows;
    for (const auto& [id, canvas] : m_canvases.asKeyValueRange()) {
        if (canvas.desktop && !canvas.desktop->state.isEmpty())
            windows.insert(id, canvas.desktop->state.toVariantMap());
    }
    return windows;
}

QString CanvasModel::controlledSession() const
{
    for (const auto& [id, canvas] : m_canvases.asKeyValueRange()) {
        if (canvas.desktop && hostsSession(id) && !canvas.desktop->state["run"_L1].toString().isEmpty())
            return id;
    }
    return {};
}

bool CanvasModel::observeDesktop(const SessionCatalogModel::Session& session, Canvas& canvas)
{
    const auto revision = windowRevision(session);
    const bool gone = canvas.desktop && (revision == 0 || canvas.desktop->incarnation != session.incarnationId);
    if (gone)
        canvas.desktop.reset();
    if (revision != 0 && !(canvas.desktop && canvas.desktop->revision == revision)) {
        if (!canvas.desktop)
            canvas.desktop.emplace(Desktop { .incarnation = session.incarnationId, .state = {} });
        canvas.desktop->revision = revision;
        readDesktop(session.id);
    }
    return gone;
}

void CanvasModel::readDesktop(const QString& sessionId)
{
    auto& desktop = m_canvases[sessionId].desktop;
    if (!desktop || desktop->reading || !desktop->behind())
        return;
    desktop->reading = true;
    askDesktop(sessionId, { { u"do"_s, u"state"_s } });
}

void CanvasModel::desktopIntent(const QString& sessionId, const QVariantMap& intent)
{
    const auto& desktop = m_canvases[sessionId].desktop;
    if (desktop && desktop->state["run"_L1].toString() == intent.value(u"run"_s).toString())
        askDesktop(sessionId, QJsonObject::fromVariantMap(intent));
}

void CanvasModel::askDesktop(const QString& sessionId, const QJsonObject& intent)
{
    const QJsonObject request { { u"type"_s, u"desktop"_s }, { u"intent"_s, intent } };
    const bool reads = intent["do"_L1] == "state"_L1;
    m_commands.ask("canvas.request"_L1, { { u"sessionId"_s, sessionId }, { u"request"_s, request } }, this,
        [this, sessionId, reads, incarnation = m_canvases[sessionId].desktop->incarnation,
            asked = m_canvases[sessionId].desktop->revision](const CommandSink::Answer& answer) {
            const auto canvas = m_canvases.find(sessionId);
            if (canvas == m_canvases.end() || !canvas->desktop || canvas->desktop->incarnation != incarnation)
                return;
            auto& desktop = *canvas->desktop;
            if (reads)
                desktop.reading = false;
            const auto state = answer ? answer->value("answer"_L1)["state"_L1].toObject() : QJsonObject {};
            const auto revision = static_cast<quint64>(state["revision"_L1].toInteger());
            if (answer && revision >= desktop.revision && revision >= static_cast<quint64>(desktop.state["revision"_L1].toInteger())
                && state != desktop.state) {
                desktop.state = state;
                emit desktopChanged();
            } else if (reads && asked != desktop.revision) {
                readDesktop(sessionId);
            } else if (reads && desktop.behind() && desktop.retried != asked) {
                desktop.retried = asked;
                QTimer::singleShot(1000, this, [this, sessionId, incarnation, asked] {
                    const auto later = m_canvases.value(sessionId).desktop;
                    if (later && later->incarnation == incarnation && later->revision == asked)
                        readDesktop(sessionId);
                });
            } else if (!answer) {
                m_commands.report(answer.error());
            }
        });
}

void CanvasModel::reset()
{
    m_canvases.clear();
    m_views.clear();
    emit desktopChanged();
    emit changed();
}
}
