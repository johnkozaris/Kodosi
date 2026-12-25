#include "presentation/chat/DraftAttachments.hpp"

#include "presentation/agents/AgentPictures.hpp"

#include <kodosi_runtime.h>

#include <QClipboard>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>
#include <QMimeData>
#include <QMimeDatabase>
#include <QPointer>
#include <QThreadPool>
#include <QVariantMap>

#include <algorithm>
#include <numeric>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr int thumbnailPixels = 144;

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
    return u"data:image/png;base64,"_s + QString::fromLatin1(pngBytes(square).toBase64());
}

}

DraftAttachments::~DraftAttachments()
{
    removePictureFiles(contents().pictures + m_sent.pictures);
}

QVariantList DraftAttachments::pictures() const
{
    QVariantList shown;
    for (const auto& picture : m_pictures)
        shown.append(QVariantMap { { u"thumbnail"_s, picture.thumbnail } });
    return shown;
}

QVariantList DraftAttachments::files() const
{
    QVariantList shown;
    for (const auto& file : m_files)
        shown.append(QVariantMap { { u"name"_s, file.name } });
    return shown;
}

DraftAttachments::Contents DraftAttachments::contents() const
{
    Contents contents;
    for (const auto& picture : m_pictures)
        contents.pictures.append(picture.file);
    for (const auto& file : m_files)
        contents.files.append(file.path);
    return contents;
}

qint64 DraftAttachments::bytes() const
{
    const auto pictures = std::accumulate(m_pictures.cbegin(), m_pictures.cend(), qint64(0),
        [](qint64 sum, const Picture& picture) { return sum + picture.bytes; });
    return std::accumulate(m_files.cbegin(), m_files.cend(), pictures, [](qint64 sum, const File& file) { return sum + file.bytes; });
}

bool DraftAttachments::takes(const qint64 more)
{
    if (m_pictures.size() + m_waiting.size() + m_files.size() < KODOSI_MESSAGE_MAX_FILES && bytes() + more <= KODOSI_MESSAGE_MAX_BYTES)
        return true;
    emit refused(tr("A message takes up to %1 files, %2 MB in all.").arg(KODOSI_MESSAGE_MAX_FILES).arg(KODOSI_MESSAGE_MAX_BYTES >> 20));
    return false;
}

bool DraftAttachments::paste()
{
    const auto* mime = QGuiApplication::clipboard()->mimeData();
    return mime != nullptr && add(*mime);
}

QByteArray DraftAttachments::inkFor(const QString& encoded) const
{
    if (m_sending || !m_waiting.isEmpty() || m_pictures.size() + m_files.size() >= KODOSI_MESSAGE_MAX_FILES)
        return {};
    const auto png = QByteArray::fromBase64(encoded.toLatin1(), QByteArray::AbortOnBase64DecodingErrors);
    return bytes() + png.size() <= KODOSI_MESSAGE_MAX_BYTES ? png : QByteArray {};
}

bool DraftAttachments::canAddInk(const QString& encoded) const
{
    return !inkFor(encoded).isEmpty();
}

bool DraftAttachments::addInk(const QString& encoded)
{
    const auto png = inkFor(encoded);
    if (png.isEmpty())
        return false;
    QMimeData image;
    image.setData(u"image/png"_s, png);
    return add(image);
}

bool DraftAttachments::add(const QMimeData& mime)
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
    emit refused({});
    prepare({ .open = std::move(picture), .file = {} });
    emit changed();
    return true;
}

void DraftAttachments::addFiles(const QList<QUrl>& files)
{
    emit refused({});
    const QMimeDatabase types;
    for (const auto& url : files) {
        const QFileInfo file(url.toLocalFile());
        if (!url.isLocalFile() || !file.isFile() || !file.isReadable()) {
            emit refused(unreadableFile());
        } else if (types.mimeTypeForFile(file).name().startsWith("image/"_L1)) {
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
    emit changed();
}

void DraftAttachments::attach(const QFileInfo& file)
{
    const auto path = QDir::toNativeSeparators(file.absoluteFilePath());
    if (std::ranges::none_of(m_files, [&path](const File& kept) { return kept.path == path; }) && takes(file.size()))
        m_files.append({ .path = path, .name = file.fileName(), .bytes = file.size() });
}

void DraftAttachments::prepare(Waiting waiting)
{
    if (!takes(0))
        return;
    m_waiting.append(std::move(waiting));
    if (m_waiting.size() == 1)
        prepareNext();
}

void DraftAttachments::prepareNext()
{
    QThreadPool::globalInstance()->start([owner = QPointer(this), version = m_version, open = m_waiting.first().open, file = agentPictureFile()] {
        const auto source = open();
        auto picture = source ? ready(*source, file) : std::nullopt;
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, version, picture = std::move(picture), file] {
            if (owner && owner->m_version == version)
                owner->take(picture, file);
            else
                QFile::remove(file);
        });
    });
}

void DraftAttachments::take(const std::optional<Picture>& picture, const QString& file)
{
    const auto taken = m_waiting.takeFirst();
    if (!m_waiting.isEmpty())
        prepareNext();
    if (picture && takes(picture->bytes)) {
        m_pictures.append(*picture);
    } else {
        QFile::remove(file);
        if (!picture && taken.file.isEmpty())
            emit refused(unreadablePicture());
        else if (!picture)
            attach(QFileInfo(taken.file));
    }
    emit changed();
}

std::optional<DraftAttachments::Picture> DraftAttachments::ready(QIODevice& source, const QString& file)
{
    const auto bytes = readyPicture(source, file);
    if (!bytes)
        return std::nullopt;
    QFile kept(file);
    const auto shown = kept.open(QIODevice::ReadOnly) ? smallPicture(kept) : QImage();
    return Picture { .file = file, .bytes = *bytes, .thumbnail = shown.isNull() ? QString() : thumbnail(shown) };
}

void DraftAttachments::removePicture(const int index)
{
    if (index < 0 || index >= m_pictures.size() || m_sent.pictures.contains(m_pictures.at(index).file))
        return;
    removePictureFiles({ m_pictures.takeAt(index).file });
    emit refused({});
    emit changed();
}

void DraftAttachments::removeFile(const int index)
{
    if (index < 0 || index >= m_files.size() || m_sent.files.contains(m_files.at(index).path))
        return;
    m_files.removeAt(index);
    emit refused({});
    emit changed();
}

void DraftAttachments::beginSend()
{
    m_sending = true;
    m_sent = contents();
    emit changed();
}

void DraftAttachments::endSend(const bool accepted)
{
    m_sending = false;
    const auto sent = std::exchange(m_sent, {});
    if (accepted) {
        m_pictures.removeIf([&sent](const Picture& picture) { return sent.pictures.contains(picture.file); });
        m_files.removeIf([&sent](const File& file) { return sent.files.contains(file.path); });
    }
    const auto kept = contents().pictures;
    auto gone = sent.pictures;
    gone.removeIf([&kept](const QString& file) { return kept.contains(file); });
    removePictureFiles(gone);
    emit changed();
}

void DraftAttachments::clear()
{
    ++m_version;
    auto discard = contents().pictures;
    // The pictures of a message that is underway go with its receipt. Its files can be in the next draft again.
    discard.removeIf([this](const QString& file) { return m_sent.pictures.contains(file); });
    m_sent.files.clear();
    m_pictures.clear();
    m_waiting.clear();
    m_files.clear();
    removePictureFiles(discard);
    emit refused({});
    emit changed();
}

}
