#include "presentation/CanvasModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/Link.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <kodosi_runtime.h>

#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QJsonArray>
#include <QJsonDocument>
#include <QSet>
#include <QTimer>
#include <QUuid>

#include <algorithm>
#include <array>
#include <cmath>
#include <utility>

namespace kodosi {
namespace {
constexpr qsizetype mostStoredBytes = 64 * 1024 * 1024;
constexpr qsizetype mostStoredFiles = 64;
constexpr qint64 mostItemBytes = 32 * 1024 * 1024;
constexpr int mostPublished = 16;
constexpr int mostRounds = 4;
const auto browserItem = QStringLiteral("browser");
const auto screenItem = QStringLiteral("screen");
const auto pageScheme = QStringLiteral("kodosi-canvas");

quint64 number(const QVariant& value)
{
    return value.toULongLong();
}

quint64 windowRevision(const SessionCatalogModel::Session& session)
{
    if (!session.isOwner || !session.projectId.isEmpty() || !session.sharedWith.isEmpty()
        || session.status != QStringLiteral("running") || session.stalled
        || (session.kind != QStringLiteral("local") && session.connectionState != QStringLiteral("connected")))
        return 0;
    return number(session.canvas.value(QStringLiteral("desktopRevision")));
}

qint64 now()
{
    return QDateTime::currentMSecsSinceEpoch();
}

std::optional<QByteArray> decoded(const QJsonValue& value)
{
    auto result = QByteArray::fromBase64Encoding(
        value.toString().toLatin1(), QByteArray::AbortOnBase64DecodingErrors);
    if (!value.isString() || !result)
        return std::nullopt;
    return std::move(*result);
}

/// What the runtime's canvas view reads of a canvas.
QJsonObject held(const QVariantMap& canvas)
{
    const auto whole = [](const QVariant& value) { return static_cast<qint64>(number(value)); };
    QJsonArray files;
    for (const auto& value : canvas.value(QStringLiteral("items")).toList()) {
        const auto item = value.toMap();
        files.append(QJsonObject { { QStringLiteral("key"), item.value(QStringLiteral("key")).toString() },
            { QStringLiteral("changed"), whole(item.value(QStringLiteral("changed"))) } });
    }
    QJsonObject held { { QStringLiteral("files"), files },
        { screenItem, canvas.value(screenItem).typeId() == QMetaType::QVariantMap } };
    if (const auto browser = canvas.value(browserItem).toMap(); !browser.isEmpty())
        held.insert(browserItem, whole(browser.value(QStringLiteral("changed"))));
    for (const auto& name : { QStringLiteral("open"), QStringLiteral("change") }) {
        if (const auto mark = canvas.value(name).toMap(); !mark.isEmpty())
            held.insert(name, QJsonObject { { QStringLiteral("key"), mark.value(QStringLiteral("key")).toString() },
                                  { QStringLiteral("at"), whole(mark.value(QStringLiteral("at"))) } });
    }
    return held;
}

QJsonObject viewAction(QLatin1StringView type, QLatin1StringView field = {}, const QJsonValue& value = {})
{
    QJsonObject action { { QStringLiteral("type"), type } };
    if (!field.isEmpty())
        action.insert(field, value);
    return action;
}

}

CanvasModel::CanvasModel(CommandDispatcher& commands, SessionCatalogModel& sessions, quint64 started, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_sessions(sessions)
    , m_started(started)
{
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &CanvasModel::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasModel::observe);
}

QString CanvasModel::storedId(const QString& sessionId, const QString& key)
{
    return sessionId + QLatin1Char('\n') + key;
}

QVariantMap CanvasModel::item(const QString& sessionId, const QString& key) const
{
    const auto session = m_sessions.session(sessionId);
    if (!session)
        return {};
    for (const auto& value : session->canvas.value(QStringLiteral("items")).toList()) {
        if (const auto item = value.toMap(); item.value(QStringLiteral("key")).toString() == key)
            return item;
    }
    return {};
}

void CanvasModel::touch()
{
    ++m_revision;
    emit changed();
}

void CanvasModel::observe()
{
    QSet<QString> ids;
    bool retired = false;
    for (const auto& id : m_sessions.canvasOwners()) {
        ids.insert(id);
        const auto session = m_sessions.session(id).value_or(SessionCatalogModel::Session {});
        const auto& canvas = session.canvas;
        const auto revision = windowRevision(session);
        if (const auto old = m_desktops.constFind(id);
            old != m_desktops.cend() && (!revision || old->incarnation != session.incarnationId)) {
            m_desktops.erase(old);
            retired = true;
        }
        if (revision) {
            auto& desktop = m_desktops[id];
            if (revision != desktop.revision) {
                desktop.incarnation = session.incarnationId;
                desktop.revision = revision;
                readDesktop(id, desktop);
            }
        }
        if (canvas.value(browserItem).toMap().value(QStringLiteral("state")).toString() != QStringLiteral("asleep"))
            m_woken.remove(id);
        const bool here = session.kind == QStringLiteral("local");
        const Observed now { canvas, here || session.connectionState == QStringLiteral("connected") };
        if (const auto last = m_observed.constFind(id); last == m_observed.cend() || *last != now) {
            m_observed.insert(id, now);
            auto action = viewAction(QLatin1StringView("observe"), QLatin1StringView("connected"), now.connected);
            if (!canvas.isEmpty())
                action.insert(QStringLiteral("canvas"), held(canvas));
            if (here)
                action.insert(QStringLiteral("started"), static_cast<qint64>(m_started));
            step(id, action);
        }
    }
    const auto gone = [&ids](const QString& id) { return !ids.contains(id); };
    if (m_desktops.removeIf([&](const auto& entry) { return gone(entry.key()); }) || retired) {
        m_requests.removeIf([&](const auto& entry) {
            const auto& request = entry.value();
            if (request.asked != Asked::Desktop && request.asked != Asked::DesktopRead)
                return false;
            const auto desktop = m_desktops.constFind(request.sessionId);
            return desktop == m_desktops.cend() || desktop->incarnation != request.key;
        });
        emit desktopChanged();
    }
    m_observed.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_views.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_chosen.removeIf([&](const auto& entry) { return gone(entry.key()); });
    m_woken.removeIf(gone);
    const auto keeps = [this](const QString& id, std::optional<quint64> revision) {
        const auto session = id.section(QLatin1Char('\n'), 0, 0);
        const auto owner = m_observed.constFind(session);
        if (owner == m_observed.cend())
            return false;
        if (!owner->connected)
            return true;
        const auto file = item(session, id.section(QLatin1Char('\n'), 1));
        return !file.isEmpty() && !file.value(QStringLiteral("missing")).toBool()
            && (!revision || number(file.value(QStringLiteral("revision"))) <= *revision);
    };
    m_readings.removeIf([&](const auto& entry) { return !keeps(entry.key(), std::nullopt); });
    m_requests.removeIf([&](const auto& entry) {
        const auto& request = entry.value();
        return request.asked == Asked::Read && !m_readings.contains(storedId(request.sessionId, request.key));
    });
    m_storedOrder.removeIf([&](const QString& id) {
        if (keeps(id, m_stored.value(id).revision))
            return false;
        m_stored.remove(id);
        return true;
    });
    m_published.removeIf([&](const Published& page) { return !keeps(page.source, page.revision); });
    if (m_drawn.removeIf([&](const auto& entry) { return gone(entry.key()); }) > 0)
        touch();
}

// Takes one action on a session's canvas view through the runtime, which owns the rule
// (runtime/src/canvas/view.rs), and keeps what it says to draw.
QJsonObject CanvasModel::step(const QString& sessionId, const QJsonObject& action)
{
    const auto view = m_views.value(sessionId);
    const auto asked = QJsonDocument(action).toJson(QJsonDocument::Compact);
    const auto answer = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_step(
            runtimeBytes(view), runtimeSize(view), runtimeBytes(asked), runtimeSize(asked), out, capacity);
    });
    if (!answer) {
        qWarning().noquote() << QStringLiteral("The canvas could not take the step %1: error %2")
                                    .arg(action[QStringLiteral("type")].toString())
                                    .arg(answer.error());
        return {};
    }
    const auto step = QJsonDocument::fromJson(*answer).object();
    const auto shown = step[QStringLiteral("drawn")].toObject();
    m_views.insert(sessionId, QJsonDocument(step[QStringLiteral("view")].toObject()).toJson(QJsonDocument::Compact));
    const Drawn drawn { shown[QStringLiteral("current")].toString(), shown[QStringLiteral("new")].toVariant().toStringList(),
        shown[QStringLiteral("shelf")].toBool(), shown[QStringLiteral("opening")].toBool(),
        shown[QStringLiteral("emptyFiles")].toBool() };
    if (m_drawn.value(sessionId) != drawn) {
        m_drawn.insert(sessionId, drawn);
        touch();
    }
    return step;
}

QString CanvasModel::current(const QString& sessionId) const
{
    return m_drawn.value(sessionId).current;
}

bool CanvasModel::showsEmptyFiles(const QString& sessionId) const
{
    return m_drawn.value(sessionId).emptyFiles;
}

void CanvasModel::pick(const QString& sessionId, const QString& key)
{
    step(sessionId, viewAction(QLatin1StringView("pick"), QLatin1StringView("key"), key));
}

bool CanvasModel::showsSomething(const QString& sessionId) const
{
    const auto session = m_sessions.session(sessionId);
    return session
        && (showsEmptyFiles(sessionId) || !session->canvas.value(QStringLiteral("items")).toList().isEmpty() || holds(sessionId, browserItem)
            || holds(sessionId, screenItem));
}

void CanvasModel::show(const QString& sessionId, const QString& section)
{
    const auto kind = QLatin1StringView("kind");
    if (section == QStringLiteral("files")) {
        m_chosen.remove(sessionId);
    } else {
        choose(sessionId, section);
        if (!holds(sessionId, section)) {
            step(sessionId, viewAction(QLatin1StringView("expect"), kind, section));
            if (section == browserItem)
                wake(sessionId);
            else if (const auto error = ask(Asked::Act, sessionId, { { QStringLiteral("type"), QStringLiteral("showScreen") } });
                !error.isEmpty())
                emit problem(error);
            return;
        }
    }
    step(sessionId, viewAction(QLatin1StringView("show"), kind, section));
}

void CanvasModel::choose(const QString& sessionId, const QString& section)
{
    m_chosen.insert(sessionId, section);
    emit videoChosen(sessionId, section);
}

bool CanvasModel::hostsSession(const QString& sessionId) const
{
    const auto session = m_sessions.session(sessionId);
    return session && session->kind == QStringLiteral("local");
}

bool CanvasModel::takeChoice(const QString& sessionId, const QString& section)
{
    if (m_chosen.value(sessionId) != section)
        return false;
    m_chosen.remove(sessionId);
    return true;
}

void CanvasModel::open(const QString& sessionId, const QString& section)
{
    if (section.isEmpty())
        step(sessionId, viewAction(QLatin1StringView("open")));
    else
        show(sessionId, section);
}

bool CanvasModel::showsShelf(const QString& sessionId) const
{
    return m_drawn.value(sessionId).shelf;
}

void CanvasModel::showShelf(const QString& sessionId, bool shown)
{
    step(sessionId, viewAction(QLatin1StringView("shelf"), QLatin1StringView("shown"), shown));
}

QVariantMap CanvasModel::desktopWindows() const
{
    QVariantMap result;
    for (auto it = m_desktops.cbegin(); it != m_desktops.cend(); ++it) {
        if (!it->state.isEmpty())
            result.insert(it.key(), it->state);
    }
    return result;
}

QString CanvasModel::controlledSession() const
{
    for (auto it = m_desktops.cbegin(); it != m_desktops.cend(); ++it) {
        if (hostsSession(it.key()) && !it->state.value(QStringLiteral("run")).toString().isEmpty())
            return it.key();
    }
    return {};
}

void CanvasModel::readDesktop(const QString& id, Desktop& desktop)
{
    if (desktop.reading || desktop.revision <= number(desktop.state.value(QStringLiteral("revision"))))
        return;
    const auto error = ask(Asked::DesktopRead, id,
        { { QStringLiteral("type"), QStringLiteral("desktop") },
            { QStringLiteral("intent"), QJsonObject { { QStringLiteral("do"), QStringLiteral("state") } } } },
        desktop.incarnation);
    if (error.isEmpty())
        desktop.reading = desktop.revision;
    else
        retryDesktop(id, desktop, error);
}

void CanvasModel::retryDesktop(const QString& id, Desktop& desktop, const QString& error)
{
    if (desktop.revision <= number(desktop.state.value(QStringLiteral("revision"))))
        return;
    if (desktop.retried == desktop.revision) {
        if (!error.isEmpty())
            emit problem(error);
        return;
    }
    desktop.retried = desktop.revision;
    QTimer::singleShot(1000, this, [this, id, incarnation = desktop.incarnation, revision = desktop.revision] {
        auto current = m_desktops.find(id);
        if (current != m_desktops.end() && current->incarnation == incarnation && current->revision == revision
            && current->retried == revision)
            readDesktop(id, *current);
    });
}

void CanvasModel::desktopIntent(const QString& sessionId, const QVariantMap& intent)
{
    const auto session = m_sessions.session(sessionId);
    const auto desktop = m_desktops.constFind(sessionId);
    if (!session || !windowRevision(*session) || desktop == m_desktops.cend()
        || desktop->incarnation != session->incarnationId
        || desktop->state.value(QStringLiteral("run")) != intent.value(QStringLiteral("run")))
        return;
    const auto error = ask(Asked::Desktop, sessionId,
        { { QStringLiteral("type"), QStringLiteral("desktop") },
            { QStringLiteral("intent"), QJsonObject::fromVariantMap(intent) } },
        session->incarnationId);
    if (!error.isEmpty())
        emit problem(error);
}

bool CanvasModel::opens(const QString& sessionId) const
{
    return m_drawn.value(sessionId).opening;
}

bool CanvasModel::holds(const QString& sessionId, const QString& key) const
{
    const auto session = m_sessions.session(sessionId);
    if (!session)
        return false;
    if (key == browserItem)
        return !session->canvas.value(browserItem).toMap().isEmpty();
    if (key == screenItem)
        return session->canvas.value(screenItem).typeId() == QMetaType::QVariantMap;
    return !item(sessionId, key).isEmpty();
}

QString CanvasModel::shownAt(const QString& sessionId, const QString& link) const
{
    const auto session = m_sessions.session(sessionId);
    if (!session)
        return {};
    QStringList files;
    for (const auto& item : session->canvas.value(QStringLiteral("items")).toList())
        files.append(item.toMap().value(QStringLiteral("key")).toString());
    QStringList tabs;
    for (const auto& tab : session->canvas.value(browserItem).toMap().value(QStringLiteral("tabs")).toList())
        tabs.append(tab.toMap().value(QStringLiteral("url")).toString());
    const auto address = link.toUtf8();
    const auto home = session->canvas.value(QStringLiteral("home")).toString().toUtf8();
    const auto keys = files.join(u'\n').toUtf8();
    const auto pages = tabs.join(u'\n').toUtf8();
    const auto key = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_link(runtimeBytes(address), runtimeSize(address), runtimeBytes(home), runtimeSize(home),
            runtimeBytes(keys), runtimeSize(keys), runtimeBytes(pages), runtimeSize(pages), out, capacity);
    });
    return QString::fromUtf8(key.value_or(QByteArray {}));
}

bool CanvasModel::isNew(const QString& sessionId, const QString& key) const
{
    return m_drawn.value(sessionId).fresh.contains(key);
}

bool CanvasModel::hasNews(const QString& sessionId) const
{
    return !m_drawn.value(sessionId).fresh.isEmpty();
}

void CanvasModel::saw(const QString& sessionId, const QString& key)
{
    step(sessionId, viewAction(QLatin1StringView("saw"), QLatin1StringView("key"), key));
}

bool CanvasModel::follow(const QString& sessionId, bool open, bool opens)
{
    auto action = viewAction(QLatin1StringView("follow"), QLatin1StringView("open"), open);
    action.insert(QStringLiteral("opens"), opens);
    return step(sessionId, action)[QStringLiteral("revealed")].toBool();
}

void CanvasModel::reveal(const QString& sessionId, const QString& key)
{
    step(sessionId, viewAction(QLatin1StringView("reveal"), QLatin1StringView("key"), key));
}

void CanvasModel::closeCanvas(const QString& sessionId)
{
    m_chosen.remove(sessionId);
    step(sessionId, viewAction(QLatin1StringView("shut")));
}

void CanvasModel::remove(const QString& sessionId, const QString& key)
{
    if (const auto error = ask(Asked::Remove, sessionId,
            { { QStringLiteral("type"), QStringLiteral("remove") },
                { QStringLiteral("keys"), QJsonArray { key } } },
            key);
        !error.isEmpty())
        emit problem(error);
}

void CanvasModel::removeAll(const QString& sessionId)
{
    if (const auto error = ask(Asked::Remove, sessionId,
            { { QStringLiteral("type"), QStringLiteral("remove") }, { QStringLiteral("keys"), QJsonArray {} } }, {});
        !error.isEmpty())
        emit problem(error);
}

void CanvasModel::trash(const QString& sessionId, const QString& key)
{
    if (const auto error = ask(Asked::Remove, sessionId,
            { { QStringLiteral("type"), QStringLiteral("trash") }, { QStringLiteral("key"), key } }, key);
        !error.isEmpty())
        emit problem(error);
}

QString CanvasModel::question(const QString& sessionId, const QString& key, const QString& words) const
{
    QString address;
    const auto session = m_sessions.session(sessionId);
    for (const auto& value : key == browserItem && session ? session->canvas.value(browserItem).toMap().value(QStringLiteral("tabs")).toList()
                                                           : QVariantList {}) {
        if (const auto tab = value.toMap(); tab.value(QStringLiteral("active")).toBool())
            address = tab.value(QStringLiteral("url")).toString();
    }
    const auto place = key.toUtf8();
    const auto page = address.toUtf8();
    const auto said = words.toUtf8();
    const auto asked = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_canvas_question(runtimeBytes(place), runtimeSize(place), runtimeBytes(page), runtimeSize(page),
            runtimeBytes(said), runtimeSize(said), out, capacity);
    });
    return QString::fromUtf8(asked.value_or(QByteArray {}));
}

void CanvasModel::follow(const QString& sessionId, const QUrl& link)
{
    const auto session = m_sessions.session(sessionId);
    const auto elsewhere = session && session->kind != QStringLiteral("local")
        ? SessionCatalogModel::computerOf(*session)
        : QString();
    const auto decision = decideLink(link.toString(QUrl::FullyEncoded), elsewhere);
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

bool CanvasModel::load(const QString& sessionId, const QString& key)
{
    const auto item = this->item(sessionId, key);
    if (item.isEmpty() || item.value(QStringLiteral("missing")).toBool())
        return false;
    const auto id = storedId(sessionId, key);
    if (const auto found = m_stored.constFind(id);
        found != m_stored.cend() && found->revision >= number(item.value(QStringLiteral("revision")))) {
        m_storedOrder.removeOne(id);
        m_storedOrder.append(id);
        return true;
    }
    read(sessionId, key, false);
    return false;
}

void CanvasModel::read(const QString& sessionId, const QString& key, bool copy)
{
    const auto id = storedId(sessionId, key);
    if (const auto found = m_readings.find(id); found != m_readings.end()) {
        found->copy = found->copy || copy;
        return;
    }
    m_readings.insert(id,
        { sessionId, key, number(item(sessionId, key).value(QStringLiteral("revision"))), {}, std::nullopt, 0, copy });
    askPart(id);
}

void CanvasModel::askPart(const QString& id)
{
    const auto& reading = m_readings[id];
    const auto error = ask(Asked::Read, reading.sessionId,
        { { QStringLiteral("type"), QStringLiteral("read") }, { QStringLiteral("key"), reading.key },
            { QStringLiteral("revision"), static_cast<qint64>(reading.revision) },
            { QStringLiteral("offset"), reading.data.size() } },
        reading.key);
    if (!error.isEmpty())
        endReading(id, error);
}

void CanvasModel::receivePart(const Request& request, const QJsonObject& answer)
{
    const auto id = storedId(request.sessionId, request.key);
    const auto found = m_readings.find(id);
    if (found == m_readings.end())
        return;
    auto& reading = *found;
    const auto kind = answer.value(QStringLiteral("answer")).toString();
    const auto listed = number(item(request.sessionId, request.key).value(QStringLiteral("revision")));
    if (kind == QStringLiteral("stale") || listed > reading.revision) {
        const auto newer = answer.value(QStringLiteral("revision")).toInteger(-1);
        if (newer < 0 || ++reading.rounds >= mostRounds) {
            endReading(id, tr("This item kept changing while Kodosi read it."));
            return;
        }
        reading.revision = std::max(listed, static_cast<quint64>(newer));
        reading.data.clear();
        reading.total.reset();
        askPart(id);
        return;
    }
    const auto offset = answer.value(QStringLiteral("offset")).toInteger(-1);
    const auto total = answer.value(QStringLiteral("total")).toInteger(-1);
    const auto part = decoded(answer.value(QStringLiteral("data")));
    if (kind != QStringLiteral("part") || answer.value(QStringLiteral("key")).toString() != reading.key
        || answer.value(QStringLiteral("revision")).toInteger(-1) != static_cast<qint64>(reading.revision)
        || offset != reading.data.size() || total < 0 || total > mostItemBytes
        || (reading.total && *reading.total != static_cast<quint64>(total)) || !part
        || reading.data.size() + part->size() > total || (part->isEmpty() && total != reading.data.size())) {
        endReading(id, tr("Kodosi got a canvas answer it cannot read."));
        return;
    }
    reading.data += *part;
    reading.total = static_cast<quint64>(total);
    if (reading.data.size() < total) {
        askPart(id);
        return;
    }
    const auto done = m_readings.take(id);
    store(id, done.revision, done.data);
    emit loaded(done.sessionId, done.key);
    if (done.copy)
        emit copyReady(item(done.sessionId, done.key).value(QStringLiteral("name")).toString(), done.data);
}

void CanvasModel::endReading(const QString& id, const QString& failure)
{
    const auto reading = m_readings.take(id);
    emit failed(reading.sessionId, reading.key, failure);
    if (reading.copy)
        emit problem(failure);
}

void CanvasModel::store(const QString& id, quint64 revision, QByteArray data)
{
    m_storedOrder.removeOne(id);
    m_stored.insert(id, { revision, std::move(data) });
    m_storedOrder.append(id);
    qsizetype bytes = 0;
    for (const auto& stored : std::as_const(m_stored))
        bytes += stored.data.size();
    while ((bytes > mostStoredBytes || m_storedOrder.size() > mostStoredFiles) && m_storedOrder.size() > 1)
        bytes -= m_stored.take(m_storedOrder.takeFirst()).data.size();
}

std::optional<QByteArray> CanvasModel::stored(const QString& sessionId, const QString& key) const
{
    const auto found = m_stored.constFind(storedId(sessionId, key));
    return found == m_stored.cend() ? std::nullopt : std::optional(found->data);
}

int CanvasModel::publish(const QString& sessionId, const QString& key)
{
    const auto source = storedId(sessionId, key);
    const auto content = m_stored.constFind(source);
    if (content == m_stored.cend())
        return 0;
    const auto shown = std::ranges::find_if(m_published, [&](const Published& page) {
        return page.source == source && page.revision == content->revision;
    });
    auto page = shown == m_published.end() ? Published { ++m_publishedCount, source, content->revision, {}, content->data }
                                           : *shown;
    if (shown != m_published.end())
        m_published.erase(shown);
    page.type = item(sessionId, key).value(QStringLiteral("kind")).toString() == QStringLiteral("pdf")
        ? QByteArrayLiteral("application/pdf")
        : QByteArrayLiteral("text/html;charset=utf-8");
    m_published.append(std::move(page));
    qsizetype bytes = 0;
    for (const auto& held : std::as_const(m_published))
        bytes += held.data.size();
    while (m_published.size() > mostPublished || bytes > mostStoredBytes)
        bytes -= m_published.takeFirst().data.size();
    return m_published.last().number;
}

QString CanvasModel::pageAddress(const QString& sessionId, const QString& key)
{
    const auto number = publish(sessionId, key);
    return number == 0 ? QString {} : QStringLiteral("%1://page/%2").arg(pageScheme, QString::number(number));
}

QString CanvasModel::pictureAddress(const QString& sessionId, const QString& key)
{
    const auto number = publish(sessionId, key);
    return number == 0 ? QString {} : QStringLiteral("image://canvas/item/%1").arg(number);
}

std::optional<QByteArray> CanvasModel::published(int number) const
{
    const auto found = std::ranges::find(m_published, number, &Published::number);
    return found == m_published.end() ? std::nullopt : std::optional(found->data);
}

std::optional<std::pair<QByteArray, QByteArray>> CanvasModel::published(const QUrl& address) const
{
    const auto path = address.path();
    if (address.scheme() != pageScheme || address.host() != QStringLiteral("page") || !path.startsWith(QLatin1Char('/')))
        return std::nullopt;
    bool valid = false;
    const auto number = path.mid(1).toInt(&valid);
    const auto found = std::ranges::find(m_published, number, &Published::number);
    if (!valid || found == m_published.end())
        return std::nullopt;
    return std::pair(found->type, found->data);
}

void CanvasModel::saveCopy(const QString& sessionId, const QString& key)
{
    const auto item = this->item(sessionId, key);
    if (item.isEmpty())
        return;
    const auto found = m_stored.constFind(storedId(sessionId, key));
    if (found != m_stored.cend() && found->revision >= number(item.value(QStringLiteral("revision"))))
        emit copyReady(item.value(QStringLiteral("name")).toString(), found->data);
    else
        read(sessionId, key, true);
}

bool CanvasModel::attach(const QString& sessionId, const QUrl& file)
{
    return attach(file, { Asked::Attach, sessionId, {}, now() });
}

void CanvasModel::giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files)
{
    if (files.isEmpty()) {
        emit filesGiven(sessionId, chooser, {});
        return;
    }
    auto giving = std::make_shared<Giving>(chooser, QStringList(files.size()), files.size());
    for (qsizetype i = 0; i < files.size(); ++i) {
        const Request request { Asked::Give, sessionId, {}, now(), giving, i };
        if (!attach(files.at(i), request))
            gave(request, {});
    }
}

void CanvasModel::gave(const Request& request, const QString& key)
{
    auto& giving = *request.giving;
    giving.keys[request.position] = key;
    if (--giving.waiting == 0)
        emit filesGiven(request.sessionId, giving.chooser, giving.keys.contains(QString {}) ? QStringList {} : giving.keys);
}

bool CanvasModel::attach(const QUrl& file, const Request& request)
{
    if (!file.isLocalFile()) {
        emit problem(unreadableFile());
        return false;
    }
    const auto id = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject command { { QStringLiteral("type"), QStringLiteral("canvas.attach") },
        { QStringLiteral("requestId"), id }, { QStringLiteral("sessionId"), request.sessionId },
        { QStringLiteral("path"), QDir::toNativeSeparators(file.toLocalFile()) },
        { QStringLiteral("page"), request.asked == Asked::Give } };
    if (const auto sent = m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact)); !sent) {
        emit problem(sent.error().message);
        return false;
    }
    m_requests.insert(id, request);
    return true;
}

void CanvasModel::act(const QString& sessionId, const QVariantMap& action)
{
    if (const auto error = ask(Asked::Act, sessionId,
            { { QStringLiteral("type"), QStringLiteral("act") },
                { QStringLiteral("action"), QJsonObject::fromVariantMap(action) } });
        !error.isEmpty())
        emit problem(error);
}

void CanvasModel::wake(const QString& sessionId)
{
    act(sessionId, { { QStringLiteral("do"), QStringLiteral("wake") } });
}

void CanvasModel::wakeAsleep(const QString& sessionId)
{
    const auto session = m_sessions.session(sessionId);
    const auto browser = session ? session->canvas.value(browserItem).toMap() : QVariantMap {};
    if (browser.value(QStringLiteral("state")).toString() != QStringLiteral("asleep")
        || !browser.value(QStringLiteral("problem")).toString().isEmpty() || m_woken.contains(sessionId))
        return;
    m_woken.insert(sessionId);
    if (const auto error = ask(Asked::Wake, sessionId,
            { { QStringLiteral("type"), QStringLiteral("act") },
                { QStringLiteral("action"), QJsonObject { { QStringLiteral("do"), QStringLiteral("wake") } } } });
        !error.isEmpty())
        m_woken.remove(sessionId);
}

QString CanvasModel::ask(Asked asked, const QString& sessionId, QJsonObject request, const QString& key)
{
    const auto id = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject command { { QStringLiteral("type"), QStringLiteral("canvas.request") },
        { QStringLiteral("requestId"), id }, { QStringLiteral("sessionId"), sessionId },
        { QStringLiteral("request"), request } };
    if (const auto sent = m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact)); !sent)
        return sent.error().message;
    m_requests.insert(id, { asked, sessionId, key, now() });
    return {};
}

void CanvasModel::apply(const QJsonObject& event)
{
    const auto type = event.value(QStringLiteral("type")).toString();
    const auto found = m_requests.constFind(event.value(QStringLiteral("requestId")).toString());
    if ((type != QStringLiteral("canvas.result") && type != QStringLiteral("canvas.error")) || found == m_requests.cend())
        return;
    const auto request = *found;
    m_requests.erase(found);
    const bool failed = type == QStringLiteral("canvas.error");
    const auto message = event.value(QStringLiteral("message")).toString();
    const auto answer = event.value(QStringLiteral("answer")).toObject();
    switch (request.asked) {
    case Asked::Desktop:
    case Asked::DesktopRead: {
        auto desktop = m_desktops.find(request.sessionId);
        if (desktop == m_desktops.end() || desktop->incarnation != request.key)
            return;
        const auto read = request.asked == Asked::DesktopRead ? std::exchange(desktop->reading, 0) : 0;
        const auto state = answer.value(QStringLiteral("state")).toObject().toVariantMap();
        const auto revision = number(state.value(QStringLiteral("revision")));
        if (!failed && revision >= desktop->revision && revision >= number(desktop->state.value(QStringLiteral("revision")))
            && state != desktop->state) {
            desktop->state = state;
            emit desktopChanged();
        } else if (read && read != desktop->revision) {
            readDesktop(request.sessionId, *desktop);
        } else if (read) {
            retryDesktop(request.sessionId, *desktop, message);
        } else if (failed) {
            emit problem(message);
        }
        return;
    }
    case Asked::Read:
        if (failed)
            endReading(storedId(request.sessionId, request.key), message);
        else
            receivePart(request, answer);
        return;
    case Asked::Act:
        if (failed && opens(request.sessionId)) {
            m_chosen.remove(request.sessionId);
            step(request.sessionId, viewAction(QLatin1StringView("expect")));
        }
        if (failed)
            emit problem(message);
        return;
    case Asked::Wake:
        return;
    case Asked::Remove:
        if (failed)
            emit problem(message);
        return;
    case Asked::Attach:
        if (failed) {
            emit problem(message);
        } else {
            m_chosen.remove(request.sessionId);
            reveal(request.sessionId, answer.value(QStringLiteral("key")).toString());
        }
        return;
    case Asked::Give:
        if (failed)
            emit problem(message);
        gave(request, failed ? QString() : answer.value(QStringLiteral("key")).toString());
        return;
    }
}

void CanvasModel::abandonPending(const QString& message)
{
    for (const auto& id : m_requests.keys())
        apply(lostAnswer(QStringLiteral("canvas.request"), id, message));
}

void CanvasModel::reset()
{
    m_desktops.clear();
    emit desktopChanged();
    m_drawn.clear();
    m_views.clear();
    m_observed.clear();
    m_chosen.clear();
    m_woken.clear();
    m_stored.clear();
    m_storedOrder.clear();
    m_readings.clear();
    m_requests.clear();
    m_published.clear();
    touch();
}
}
