#include "presentation/notes/Notes.hpp"

#include <QCoreApplication>
#include <QDate>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QMimeDatabase>
#include <QPointer>
#include <QStringDecoder>
#include <QThreadPool>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

std::optional<QByteArray> bounded(const QString& path, const qint64 most)
{
    QFile file(path);
    if (most <= 0 || !file.open(QIODevice::ReadOnly) || file.size() > most)
        return std::nullopt;
    auto bytes = file.read(most + 1);
    return bytes.size() > most ? std::nullopt : std::optional(std::move(bytes));
}

QJsonArray attached(const QStringList& paths)
{
    qint64 budget = 30 * 1024 * 1024;
    const QMimeDatabase kinds;
    QJsonArray files;
    for (const auto& path : paths) {
        const QFileInfo info(path);
        const auto kind = kinds.mimeTypeForFile(info).name();
        QJsonObject file { { u"name"_s, info.fileName() }, { u"mime"_s, kind },
            { u"size"_s, info.size() }, { u"localPath"_s, path } };
        const qint64 most = kind.startsWith("image/"_L1) ? 25 * 1024 * 1024 : 22 * 1024;
        if (const auto bytes = bounded(path, std::min(budget, most))) {
            budget -= bytes->size();
            file.insert(u"size"_s, bytes->size());
            file.insert(u"data"_s, QString::fromLatin1(bytes->toBase64()));
        }
        files.append(file);
    }
    return files;
}

/// The page says that it could not import one without a text.
QJsonArray written(const QStringList& paths)
{
    qint64 budget = 2 * 1024 * 1024;
    QJsonArray notes;
    for (const auto& path : paths) {
        QJsonObject note { { u"name"_s, QFileInfo(path).fileName() } };
        if (const auto bytes = bounded(path, std::min<qint64>(budget, 256 * 1024))) {
            budget -= bytes->size();
            QStringDecoder utf8(QStringDecoder::Utf8);
            const QString text = utf8(*bytes);
            if (!utf8.hasError())
                note.insert(u"text"_s, text);
        }
        notes.append(note);
    }
    return notes;
}

}

Notes::Notes(CommandSink& commands, bool drawn)
    : m_commands(commands)
    , m_drawn(drawn)
{
    commands.hear("notes.frame"_L1, this, [this](const QJsonObject& event) { emit received(event["frame"_L1].toString()); });
    commands.hear("notes.state"_L1, this, [this](const QJsonObject& event) {
        const auto named = event["notebook"_L1];
        turn(named.isDouble() ? std::optional(static_cast<qulonglong>(named.toInteger())) : std::nullopt);
    });
}

void Notes::send(qulonglong notebook, const QString& frame)
{
    (void)m_commands.send("notes.send"_L1, { { u"notebook"_s, static_cast<qint64>(notebook) }, { u"frame"_s, frame } });
}

void Notes::add(const QString& words)
{
    if (!m_notebook)
        return;
    const QJsonObject frame { { u"type"_s, u"add"_s },
        { u"day"_s, QDate::currentDate().toString(Qt::ISODate) }, { u"text"_s, words } };
    send(*m_notebook, QString::fromUtf8(QJsonDocument(frame).toJson(QJsonDocument::Compact)));
}

void Notes::read(const bool markdown, const QList<QUrl>& files)
{
    QStringList paths;
    for (const auto& file : files.first(std::min<qsizetype>(files.size(), 20))) {
        if (file.isLocalFile())
            paths.append(file.toLocalFile());
    }
    QThreadPool::globalInstance()->start([owner = QPointer(this), markdown, paths] {
        const auto read = QString::fromUtf8(QJsonDocument(markdown ? written(paths) : attached(paths)).toJson(QJsonDocument::Compact));
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, markdown, read] {
            if (owner)
                emit owner->filesRead(markdown, read);
        });
    });
}

void Notes::turn(std::optional<qulonglong> notebook)
{
    if (std::exchange(m_notebook, notebook) != notebook)
        emit notebookChanged();
}

}
