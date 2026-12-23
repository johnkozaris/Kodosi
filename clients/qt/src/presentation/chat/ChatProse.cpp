#include "presentation/chat/ChatProse.hpp"
#include "presentation/Link.hpp"
#include "runtime/RuntimeCall.hpp"

#include <kodosi_runtime.h>

#include <QByteArray>
#include <QDebug>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QStringList>
#include <QStringView>
#include <QUrl>
#include <QVariantMap>

#include <algorithm>
#include <optional>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
QString preWrapped(const QString& html)
{
    return u"<span style=\"white-space:pre-wrap\">"_s + html + u"</span>"_s;
}

/// The first room for the runtime's answer about these words.
qsizetype room(const QByteArray& words)
{
    return std::max<qsizetype>(4096, words.size() * 4);
}

QJsonArray runtimeBlocks(const QString& text, const QString& folder, const QStringList& shown)
{
    const auto words = text.toUtf8();
    const auto place = folder.toUtf8();
    const auto files = shown.join(u'\n').toUtf8();
    const auto blocks = runtimeAnswer(
        [&](std::uint8_t* out, std::uintptr_t capacity) {
            return kodosi_prose(runtimeBytes(words), runtimeSize(words), runtimeBytes(place), runtimeSize(place),
                runtimeBytes(files), runtimeSize(files), out, capacity);
        },
        room(words));
    if (!blocks) {
        qWarning().noquote() << u"The words of an agent could not be read: error %1"_s.arg(blocks.error());
        return {};
    }
    return QJsonDocument::fromJson(*blocks).array();
}

struct Written {
    QJsonArray blocks;
    qsizetype settled = 0;
    qsizetype from = 0;
    qsizetype drawn = 0;
};

std::optional<Written> runtimeWritten(const QByteArray& words, const QString& folder, const QStringList& shown, qsizetype drawn)
{
    const auto place = folder.toUtf8();
    const auto files = shown.join(u'\n').toUtf8();
    const auto read = runtimeAnswer(
        [&](std::uint8_t* out, std::uintptr_t capacity) {
            return kodosi_prose_written(runtimeBytes(words), runtimeSize(words), runtimeBytes(place), runtimeSize(place),
                runtimeBytes(files), runtimeSize(files), static_cast<std::uintptr_t>(drawn), out, capacity);
        },
        room(words));
    if (!read) {
        qWarning().noquote() << u"The words that an agent writes could not be read: error %1"_s.arg(read.error());
        return std::nullopt;
    }
    const auto written = QJsonDocument::fromJson(*read).object();
    return Written { .blocks = written.value(u"blocks"_s).toArray(),
        .settled = static_cast<qsizetype>(written.value(u"settled"_s).toInteger()),
        .from = static_cast<qsizetype>(written.value(u"from"_s).toInteger()),
        .drawn = static_cast<qsizetype>(written.value(u"drawn"_s).toInteger()) };
}

QJsonArray runtimeRuns(const QByteArray& words, const QByteArray& named)
{
    const auto runs = runtimeAnswer(
        [&](std::uint8_t* out, std::uintptr_t capacity) {
            return kodosi_prose_inline(
                runtimeBytes(words), runtimeSize(words), runtimeBytes(named), runtimeSize(named), out, capacity);
        },
        room(words));
    if (!runs) {
        qWarning().noquote() << u"The words of a person could not be read: error %1"_s.arg(runs.error());
        return { QJsonObject { { u"text"_s, QString::fromUtf8(words) } } };
    }
    return QJsonDocument::fromJson(*runs).array();
}

QString fileAddress(const QString& path)
{
    if (path.startsWith(u"~/"))
        return path;
    return QUrl::fromLocalFile(path).toString(QUrl::FullyEncoded);
}

QString runsHtml(const QJsonArray& runs)
{
    const auto tagged = [](const QString& words, const QString& tag) {
        return u'<' + tag + u'>' + words + u"</"_s + tag + u'>';
    };
    QString out;
    for (const auto& value : runs) {
        const auto run = value.toObject();
        auto words = run.value(u"text"_s).toString().toHtmlEscaped();
        if (run.value(u"code"_s).toBool())
            words = tagged(words, u"code"_s);
        if (run.value(u"struck"_s).toBool())
            words = tagged(words, u"s"_s);
        if (run.value(u"emphasis"_s).toBool())
            words = tagged(words, u"i"_s);
        if (run.value(u"strong"_s).toBool())
            words = tagged(words, u"b"_s);
        const auto link = run.value(u"link"_s).toString();
        const auto file = run.value(u"file"_s).toString();
        const auto target = !link.isEmpty() ? link : file.isEmpty() ? QString {} : fileAddress(file);
        if (!target.isEmpty())
            words = u"<a href=\""_s + target.toHtmlEscaped() + u"\">"_s + words + u"</a>"_s;
        out += words;
    }
    return out;
}

QString richText(const QJsonArray& runs)
{
    return preWrapped(runsHtml(runs));
}

QVariantMap shaped(const QJsonObject& block)
{
    const auto kind = block.value(u"kind"_s).toString();
    QVariantList lists;
    const auto levels = block.value(u"lists"_s).toArray();
    for (const auto& list : levels)
        lists.append(list.toInt());
    QVariantMap shaped { { u"kind"_s, kind }, { u"lists"_s, lists },
        { u"quote"_s, block.value(u"quote"_s).toInt() },
        { u"mark"_s, block.value(u"mark"_s).toString() } };
    if (block.contains(u"number"_s))
        shaped.insert(u"number"_s, block.value(u"number"_s).toInteger());
    if (kind == "code"_L1) {
        shaped.insert(u"language"_s, block.value(u"language"_s).toString());
        shaped.insert(u"text"_s, block.value(u"text"_s).toString());
    } else if (kind == "table"_L1) {
        const auto cells = [](const QJsonArray& row) {
            QVariantList cells;
            for (const auto& cell : row)
                cells.append(richText(cell.toArray()));
            return cells;
        };
        QVariantList rows;
        const auto lines = block.value(u"rows"_s).toArray();
        for (const auto& row : lines)
            rows.append(QVariant(cells(row.toArray())));
        shaped.insert(u"sides"_s, block.value(u"sides"_s).toArray().toVariantList());
        shaped.insert(u"header"_s, cells(block.value(u"header"_s).toArray()));
        shaped.insert(u"rows"_s, rows);
    } else if (kind != "rule"_L1) {
        shaped.insert(u"level"_s, block.value(u"level"_s).toInt());
        shaped.insert(u"html"_s, richText(block.value(u"runs"_s).toArray()));
    }
    return shaped;
}

QVariantMap placed(const QJsonObject& block, qsizetype index, const QVariantMap& earlier)
{
    auto placed = shaped(block);
    int above = 0;
    int quoteBefore = 0;
    if (index > 0) {
        const auto lists = placed.value(u"lists"_s).toList();
        const auto earlierLists = earlier.value(u"lists"_s).toList();
        quoteBefore = earlier.value(u"quote"_s).toInt();
        if (placed.value(u"kind"_s).toString() == "heading"_L1)
            above = placed.value(u"level"_s).toInt() < 3 ? 18 : 14;
        else if (earlier.value(u"kind"_s).toString() == "heading"_L1)
            above = 6;
        else if (!lists.isEmpty() && !earlierLists.isEmpty() && (lists.first().toInt() > 0) == (earlierLists.first().toInt() > 0))
            above = 5;
        else
            above = 10;
    }
    placed.insert({ { u"key"_s, QString::number(index) }, { u"above"_s, above },
        { u"quoteBefore"_s, quoteBefore } });
    return placed;
}

ProseLines proseLines(const QString& text, const QString& folder, const QStringList& shown)
{
    const auto plain = [](const QJsonArray& runs) {
        QString words;
        for (const auto& run : runs)
            words += run.toObject().value(u"text"_s).toString();
        return words;
    };
    const auto row = [](const QJsonArray& cells, const auto& words) {
        QStringList row;
        for (const auto& cell : cells)
            row.append(words(cell.toArray()));
        return row.join(u", "_s);
    };
    QStringList rich;
    QStringList plainLines;
    for (const auto& value : runtimeBlocks(text, folder, shown)) {
        const auto block = value.toObject();
        const auto kind = block.value(u"kind"_s).toString();
        QString line;
        QString words;
        if (kind == "code"_L1) {
            words = block.value(u"text"_s).toString();
            line = u"<code>"_s + words.toHtmlEscaped() + u"</code>"_s;
        } else if (kind == "table"_L1) {
            QStringList rows { row(block.value(u"header"_s).toArray(), runsHtml) };
            QStringList plainRows { row(block.value(u"header"_s).toArray(), plain) };
            for (const auto& cells : block.value(u"rows"_s).toArray()) {
                rows.append(row(cells.toArray(), runsHtml));
                plainRows.append(row(cells.toArray(), plain));
            }
            line = rows.join(u'\n');
            words = plainRows.join(u'\n');
        } else if (kind != "rule"_L1) {
            line = runsHtml(block.value(u"runs"_s).toArray());
            words = plain(block.value(u"runs"_s).toArray());
        }
        if (line.isEmpty())
            continue;
        const auto mark = block.value(u"mark"_s).toString();
        QString sign;
        if (mark == "number"_L1)
            sign = QString::number(block.value(u"number"_s).toInteger()) + u". "_s;
        else if (mark == "done"_L1)
            sign = u"\u2713 "_s;
        else if (!mark.isEmpty())
            sign = u"\u2022 "_s;
        rich.append(sign + line);
        plainLines.append(sign + words);
    }
    if (rich.isEmpty())
        return {};
    return { .rich = preWrapped(rich.join(u'\n')), .plain = plainLines.join(u'\n') };
}
}

ProseReading::ProseReading(QObject* parent)
    : KeyedListModel(parent)
{
    setKey(u"key"_s);
}

void ProseReading::read(const QString& text, const QString& folder, const QStringList& shown)
{
    const bool append = folder == m_folder && shown == m_shown && text.startsWith(m_text);
    if (append && text.size() == m_text.size())
        return;
    if (!append) {
        m_unread.clear();
        m_settled = m_drawn = 0;
    }
    m_unread += QStringView(text).sliced(append ? m_text.size() : 0).toUtf8();
    m_text = text;
    m_folder = folder;
    m_shown = shown;
    const auto written = runtimeWritten(m_unread, folder, shown, m_drawn);
    if (!written)
        return;
    const auto first = m_settled;
    auto previous = value(first - 1).toMap();
    QVariantList tail;
    for (const auto& block : written->blocks) {
        previous = placed(block.toObject(), first + tail.size(), previous);
        tail.append(previous);
    }
    m_settled += written->settled;
    m_unread.remove(0, written->from);
    m_drawn = written->drawn;
    replaceTail(first, tail);
}

void ChatTranscript::setPlace(const QString& folder, const QStringList& files)
{
    if (m_folder != folder || m_files != files)
        m_said.clear();
    m_folder = folder;
    m_files = files;
}

ProseLines ChatTranscript::said(const QString& id, const QString& text)
{
    if (text.isEmpty())
        return {};
    auto& said = m_said[id];
    if (said.text != text)
        said = { .text = text, .lines = proseLines(text, m_folder, m_files) };
    return said.lines;
}

KeyedListModel* ChatTranscript::show(const QString& id, const QString& text)
{
    auto* model = m_prose.value(id);
    if (!model) {
        model = new ProseReading(this);
        m_prose.insert(id, model);
    }
    model->read(text, m_folder, m_files);
    return model;
}

void ChatTranscript::retain(const QSet<QString>& ids)
{
    m_prose.removeIf([&ids](const auto& entry) {
        if (ids.contains(entry.key()))
            return false;
        entry.value()->deleteLater();
        return true;
    });
    m_said.removeIf([&ids](const auto& entry) { return !ids.contains(entry.key()); });
}

void ChatTranscript::toggle(const QString& id)
{
    if (!m_opened.removeOne(id))
        m_opened.append(id);
    emit openedChanged();
}

void ChatTranscript::open(const QString& id)
{
    if (!id.isEmpty() && !m_opened.contains(id))
        toggle(id);
}

void ChatTranscript::closeAllBut(const QSet<QString>& ids)
{
    if (m_opened.removeIf([&ids](const QString& id) { return !ids.contains(id); }) > 0)
        emit openedChanged();
}

QVariantList ChatProse::said(const QString& text, const QJsonArray& names)
{
    const auto message = text.toUtf8();
    const auto named = QJsonDocument(names).toJson(QJsonDocument::Compact);
    const auto key = named + message;
    if (const auto* kept = m_said.object(key))
        return *kept;
    QVariantList parts;
    QJsonArray words;
    QString plain;
    const auto close = [&] {
        if (words.isEmpty())
            return;
        parts.append(QVariantMap { { u"text"_s, plain }, { u"html"_s, runsHtml(words) },
            { u"mention"_s, -1 } });
        words = {};
        plain.clear();
    };
    const auto runs = runtimeRuns(message, named);
    for (const auto& value : runs) {
        const auto run = value.toObject();
        const auto written = run.value(u"text"_s).toString();
        if (!run.contains(u"mention"_s)) {
            words.append(run);
            plain += written;
            continue;
        }
        close();
        parts.append(QVariantMap { { u"text"_s, written }, { u"html"_s, written.toHtmlEscaped() },
            { u"mention"_s, run.value(u"mention"_s).toInt() } });
    }
    close();
    m_said.insert(key, new QVariantList(parts), key.size() + runCost * runs.size());
    return parts;
}

QVariantMap ChatProse::follow(const QString& link, const QString& otherComputer)
{
    const auto decision = followLink(link, otherComputer);
    switch (decision.action) {
    case LinkDecision::Action::Open:
        return { { u"action"_s, u"open"_s } };
    case LinkDecision::Action::Ask:
        return { { u"action"_s, u"ask"_s }, { u"url"_s, decision.url },
            { u"shown"_s, decision.shown } };
    case LinkDecision::Action::Refuse:
        break;
    }
    return { { u"action"_s, u"refuse"_s }, { u"shown"_s, decision.shown },
        { u"reason"_s, decision.reason } };
}

}
