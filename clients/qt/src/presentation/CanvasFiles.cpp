#include "presentation/CanvasFiles.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/CommandSink.hpp"

#include <QJsonArray>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qsizetype mostBytes = 64 * 1024 * 1024;
constexpr qsizetype mostStored = 64;
constexpr qsizetype mostPublished = 16;
constexpr qint64 mostItemBytes = 32 * 1024 * 1024;
constexpr int mostRounds = 4;
const auto pageScheme = u"kodosi-canvas"_s;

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
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &CanvasFiles::observe);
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
bool CanvasFiles::keeps(const File& file, std::optional<qint64> revision) const
{
    const auto* session = m_sessions.session(file.sessionId);
    if (!session)
        return false;
    if (!session->local() && session->connectionState != "connected"_L1)
        return true;
    const auto item = this->item(file.sessionId, file.key);
    return !item.isEmpty() && !item["missing"_L1].toBool() && (!revision || item["revision"_L1].toInteger() <= *revision);
}

void CanvasFiles::observe()
{
    m_readings.removeIf([this](const auto& entry) { return !keeps(entry.key(), std::nullopt); });
    m_stored.removeIf([this](const Stored& content) { return !keeps(content.file, content.revision); });
    m_published.removeIf([this](const Published& content) { return !keeps(content.file, content.revision); });
}

bool CanvasFiles::load(const QString& sessionId, const QString& key)
{
    return read(sessionId, key, false);
}

void CanvasFiles::saveCopy(const QString& sessionId, const QString& key)
{
    read(sessionId, key, true);
}

bool CanvasFiles::read(const QString& sessionId, const QString& key, bool copy)
{
    const auto item = this->item(sessionId, key);
    if (item.isEmpty() || item["missing"_L1].toBool())
        return false;
    const File file { sessionId, key, !copy && item["hasPreview"_L1].toBool() };
    const auto revision = item["revision"_L1].toInteger();
    if (const auto found = std::ranges::find(m_stored, file, &Stored::file); found != m_stored.end() && found->revision >= revision) {
        std::ranges::rotate(found, found + 1, m_stored.end());
        if (copy)
            emit copyReady(item["name"_L1].toString(), m_stored.last().data);
        return true;
    }
    auto& reading = m_readings[file];
    const bool begins = !reading;
    if (begins)
        reading = std::make_shared<Reading>(Reading { .revision = revision, .data = {}, .total = {} });
    reading->copy |= copy;
    reading->display |= !copy;
    if (begins)
        askPart(file, reading);
    return false;
}

void CanvasFiles::askPart(const File& file, const std::shared_ptr<Reading>& reading)
{
    const QJsonObject request { { u"type"_s, u"read"_s }, { u"key"_s, file.key }, { u"preview"_s, file.preview },
        { u"revision"_s, reading->revision }, { u"offset"_s, reading->data.size() } };
    m_commands.ask("canvas.request"_L1, { { u"sessionId"_s, file.sessionId }, { u"request"_s, request } }, this,
        [this, file, reading](const CommandSink::Answer& answer) {
            // The file went meanwhile, and another reading of it can have begun.
            if (m_readings.value(file) != reading)
                return;
            if (answer)
                receivePart(file, reading, answer->value("answer"_L1).toObject());
            else
                endReading(file, answer.error().message);
        });
}

void CanvasFiles::receivePart(const File& file, const std::shared_ptr<Reading>& reading, const QJsonObject& answer)
{
    const auto kind = answer["answer"_L1].toString();
    const auto listed = item(file.sessionId, file.key)["revision"_L1].toInteger();
    if (kind == "stale"_L1 || listed > reading->revision) {
        const auto newer = answer["revision"_L1].toInteger(-1);
        if (newer < 0 || ++reading->rounds >= mostRounds) {
            endReading(file, tr("This item kept changing while Kodosi read it."));
            return;
        }
        reading->revision = std::max(listed, newer);
        reading->data.clear();
        reading->total.reset();
        askPart(file, reading);
        return;
    }
    const auto total = answer["total"_L1].toInteger(-1);
    const auto part = QByteArray::fromBase64Encoding(answer["data"_L1].toString().toLatin1(), QByteArray::AbortOnBase64DecodingErrors);
    if (kind != "part"_L1 || answer["key"_L1] != file.key || answer["revision"_L1].toInteger(-1) != reading->revision
        || answer["offset"_L1].toInteger(-1) != reading->data.size() || total < 0 || total > mostItemBytes
        || reading->total.value_or(total) != total || !part || reading->data.size() + (*part).size() > total
        || ((*part).isEmpty() && total != reading->data.size())) {
        endReading(file, tr("Kodosi got a canvas answer it cannot read."));
        return;
    }
    reading->data += *part;
    reading->total = total;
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
}

void CanvasFiles::endReading(const File& file, const QString& failure)
{
    const auto reading = m_readings.take(file);
    if (reading->display)
        emit failed(file.sessionId, file.key, failure);
    if (reading->copy)
        m_commands.report({ .message = failure, .cause = {} });
}

int CanvasFiles::publish(const QString& sessionId, const QString& key)
{
    const auto item = this->item(sessionId, key);
    const File file { sessionId, key, item["hasPreview"_L1].toBool() };
    const auto content = std::ranges::find(m_stored, file, &Stored::file);
    if (content == m_stored.end() || content->revision < item["revision"_L1].toInteger())
        return 0;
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
    m_published.clear();
    m_readings.clear();
}
}
