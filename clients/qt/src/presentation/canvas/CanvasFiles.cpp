#include "presentation/canvas/CanvasFiles.hpp"
#include "presentation/agents/AgentPictures.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "runtime/CommandSink.hpp"

#include <QCoreApplication>
#include <QDateTime>
#include <QJSValue>
#include <QJsonArray>
#include <QMutexLocker>
#include <QPointer>
#include <QThreadPool>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qsizetype mostBytes = 64 * 1024 * 1024;
constexpr qsizetype mostStored = 64;
constexpr qsizetype mostPublished = 16;
constexpr int mostRounds = 4;
const auto pageScheme = u"kodosi-canvas"_s;
const auto browserItem = u"browser"_s;

/// Lets the oldest contents go. The newest always stays.
void bound(auto& contents, qsizetype most)
{
    qsizetype bytes = 0;
    for (const auto& content : std::as_const(contents))
        bytes += content.data.size();
    while ((contents.size() > most || bytes > mostBytes) && contents.size() > 1)
        bytes -= contents.takeFirst().data.size();
}
}

CanvasFiles::CanvasFiles(CommandSink& commands, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_sessions(sessions)
{
    connect(&sessions, &SessionCatalogModel::received, this, &CanvasFiles::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasFiles::observe);
}

QJsonObject CanvasFiles::item(const QString& sessionId, const QString& key) const
{
    if (const auto* session = m_sessions.session(sessionId)) {
        for (const auto& item : session->canvas["items"_L1].toArray()) {
            if (item["key"_L1] == key)
                return item.toObject();
        }
    }
    return {};
}

// A computer that is out of reach says nothing about its files, so what came from it stays.
bool CanvasFiles::keeps(const File& file, qint64 revision) const
{
    const auto* session = m_sessions.session(file.sessionId);
    if (!session)
        return false;
    if (!session->connected)
        return true;
    if (file.key == browserItem)
        return session->canvas[browserItem].isObject();
    const auto item = this->item(file.sessionId, file.key);
    return !item.isEmpty() && !item["missing"_L1].toBool() && item["revision"_L1].toInteger() <= revision;
}

void CanvasFiles::observe()
{
    m_stored.removeIf([this](const Stored& content) { return !keeps(content.file, content.revision); });
    const QMutexLocker lock(&m_publishing);
    m_published.removeIf([this](const Published& content) { return !keeps(content.file, content.revision); });
}

bool CanvasFiles::load(const QString& sessionId, const QString& key)
{
    return read(sessionId, key, &Reading::display);
}

void CanvasFiles::saveCopy(const QString& sessionId, const QString& key)
{
    if (read(sessionId, key, &Reading::copy))
        emit copyReady(item(sessionId, key)["name"_L1].toString(), m_stored.last().data);
}

void CanvasFiles::takeStill(const QString& sessionId, const QString& key, const QJSValue& done)
{
    const auto give = [this, done](const QByteArray& picture) {
        if (picture.isEmpty())
            done.call();
        else
            makeStill([picture] { return picture; }, done);
    };
    const auto item = this->item(sessionId, key);
    const File file { sessionId, key, item["hasPreview"_L1].toBool() };
    // The browser takes a new picture each time, and the moment names it.
    if (key == browserItem)
        begin(file, QDateTime::currentMSecsSinceEpoch()).still = give;
    else if (const auto found = std::ranges::find(m_stored, file, &Stored::file); found != m_stored.end())
        give(found->data);
    else
        begin(file, item["revision"_L1].toInteger()).still = give;
}

void CanvasFiles::makeStill(const QImage& view, int top, const QJSValue& done)
{
    makeStill([view, top] { return pngBytes(view.copy(0, top, view.width(), view.height() - top)); }, done);
}

void CanvasFiles::makeStill(std::function<QByteArray()> picture, const QJSValue& done)
{
    // Only this thread may touch `done`. The other one carries it.
    QThreadPool::globalInstance()->start([owner = QPointer(this), picture = std::move(picture), done = std::make_shared<QJSValue>(done)]() mutable {
        auto still = webPicture(picture());
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, still = std::move(still), done = std::move(done)] {
            if (still) {
                done->call({ still->type, QString::fromLatin1(still->data.toBase64()), still->size.width(), still->size.height() });
                return;
            }
            if (owner)
                owner->m_commands.report(unreadablePicture());
            done->call();
        });
    });
}

bool CanvasFiles::read(const QString& sessionId, const QString& key, bool Reading::* use)
{
    const auto item = this->item(sessionId, key);
    if (item.isEmpty() || item["missing"_L1].toBool())
        return false;
    const File file { sessionId, key, use != &Reading::copy && item["hasPreview"_L1].toBool() };
    const auto revision = item["revision"_L1].toInteger();
    if (const auto found = std::ranges::find(m_stored, file, &Stored::file); found != m_stored.end() && found->revision >= revision) {
        std::ranges::rotate(found, found + 1, m_stored.end());
        return true;
    }
    begin(file, revision).*use = true;
    return false;
}

CanvasFiles::Reading& CanvasFiles::begin(const File& file, qint64 revision)
{
    auto& reading = m_readings[file];
    if (!reading) {
        reading = std::make_shared<Reading>(Reading { .revision = revision, .data = {}, .still = {} });
        askPart(file, reading);
    }
    return *reading;
}

void CanvasFiles::askPart(const File& file, const std::shared_ptr<Reading>& reading)
{
    const QJsonObject request { { u"type"_s, u"read"_s }, { u"key"_s, file.key }, { u"preview"_s, file.preview },
        { u"revision"_s, reading->revision }, { u"offset"_s, reading->data.size() } };
    m_commands.ask("canvas.request"_L1, { { u"sessionId"_s, file.sessionId }, { u"request"_s, request } }, this,
        [this, file, reading](const CommandSink::Answer& answer) {
            if (answer)
                receivePart(file, reading, answer->value("answer"_L1).toObject());
            else
                endReading(file, *reading, answer.error().message);
        });
}

void CanvasFiles::receivePart(const File& file, const std::shared_ptr<Reading>& reading, const QJsonObject& answer)
{
    const auto kind = answer["answer"_L1].toString();
    const auto listed = item(file.sessionId, file.key)["revision"_L1].toInteger();
    if (kind == "stale"_L1 || listed > reading->revision) {
        const auto newer = answer["revision"_L1].toInteger(-1);
        if (newer < 0 || ++reading->rounds >= mostRounds) {
            endReading(file, *reading, tr("This item kept changing while Kodosi read it."));
            return;
        }
        reading->revision = std::max(listed, newer);
        reading->data.clear();
        askPart(file, reading);
        return;
    }
    const auto total = answer["total"_L1].toInteger(-1);
    const auto part = QByteArray::fromBase64Encoding(answer["data"_L1].toString().toLatin1(), QByteArray::AbortOnBase64DecodingErrors);
    if (kind != "part"_L1 || !part || ((*part).isEmpty() && total != 0)) {
        endReading(file, *reading, tr("Kodosi got a canvas answer it cannot read."));
        return;
    }
    reading->data += *part;
    if (reading->data.size() < total) {
        askPart(file, reading);
        return;
    }
    m_readings.remove(file);
    m_stored.removeIf([&file](const Stored& content) { return content.file == file; });
    m_stored.append({ file, reading->revision, reading->data });
    bound(m_stored, mostStored);
    if (reading->display)
        emit loaded(file.sessionId, file.key);
    if (reading->copy)
        emit copyReady(item(file.sessionId, file.key)["name"_L1].toString(), reading->data);
    if (reading->still)
        reading->still(reading->data);
}

void CanvasFiles::endReading(const File& file, const Reading& reading, const QString& failure)
{
    m_readings.remove(file);
    if (reading.display)
        emit failed(file.sessionId, file.key, failure);
    if (reading.copy || reading.still)
        m_commands.report({ .message = failure, .cause = {} });
    if (reading.still)
        reading.still({});
}

int CanvasFiles::publish(const QString& sessionId, const QString& key)
{
    const auto item = this->item(sessionId, key);
    const File file { sessionId, key, item["hasPreview"_L1].toBool() };
    const auto content = std::ranges::find(m_stored, file, &Stored::file);
    if (content == m_stored.end() || content->revision < item["revision"_L1].toInteger())
        return 0;
    const QMutexLocker lock(&m_publishing);
    const auto shown = std::ranges::find_if(
        m_published, [&](const Published& page) { return page.file == file && page.revision == content->revision; });
    if (shown != m_published.end()) {
        std::ranges::rotate(shown, shown + 1, m_published.end());
        return m_published.last().number;
    }
    m_published.append({ ++m_publishedCount, file, content->revision,
        item["kind"_L1] == "pdf"_L1 ? "application/pdf"_ba : "text/html;charset=utf-8"_ba, content->data });
    bound(m_published, mostPublished);
    return m_publishedCount;
}

QString CanvasFiles::pageAddress(const QString& sessionId, const QString& key)
{
    const auto number = publish(sessionId, key);
    return number == 0 ? QString {} : u"%1://page/%2"_s.arg(pageScheme, QString::number(number));
}

QString CanvasFiles::pictureAddress(const QString& sessionId, const QString& key)
{
    const auto number = publish(sessionId, key);
    return number == 0 ? QString {} : u"image://canvas/item/%1"_s.arg(number);
}

std::optional<QByteArray> CanvasFiles::published(int number) const
{
    const QMutexLocker lock(&m_publishing);
    const auto found = std::ranges::find(m_published, number, &Published::number);
    return found == m_published.end() ? std::nullopt : std::optional(found->data);
}

std::optional<std::pair<QByteArray, QByteArray>> CanvasFiles::published(const QUrl& address) const
{
    if (address.scheme() != pageScheme || address.host() != "page"_L1)
        return std::nullopt;
    const auto found = std::ranges::find(m_published, address.path().mid(1).toInt(), &Published::number);
    return found == m_published.end() ? std::nullopt : std::optional(std::pair(found->type, found->data));
}

void CanvasFiles::reset()
{
    m_stored.clear();
    m_readings.clear();
    const QMutexLocker lock(&m_publishing);
    m_published.clear();
}
}
