#include "presentation/chat/ChatProse.hpp"
#include "presentation/Link.hpp"
#include "runtime/RuntimeBridge.hpp"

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

namespace kodosi {
namespace {
QString preWrapped(const QString& html)
{
    return QStringLiteral("<span style=\"white-space:pre-wrap\">") + html + QStringLiteral("</span>");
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
        qWarning().noquote() << QStringLiteral("The words of an agent could not be read: error %1").arg(blocks.error());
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
        qWarning().noquote() << QStringLiteral("The words that an agent writes could not be read: error %1").arg(read.error());
        return std::nullopt;
    }
    const auto written = QJsonDocument::fromJson(*read).object();
    return Written { .blocks = written.value(QStringLiteral("blocks")).toArray(),
        .settled = static_cast<qsizetype>(written.value(QStringLiteral("settled")).toInteger()),
        .from = static_cast<qsizetype>(written.value(QStringLiteral("from")).toInteger()),
        .drawn = static_cast<qsizetype>(written.value(QStringLiteral("drawn")).toInteger()) };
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
        qWarning().noquote() << QStringLiteral("The words of a person could not be read: error %1").arg(runs.error());
        return { QJsonObject { { QStringLiteral("text"), QString::fromUtf8(words) } } };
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
        return u'<' + tag + u'>' + words + QStringLiteral("</") + tag + u'>';
    };
    QString out;
    for (const auto& value : runs) {
        const auto run = value.toObject();
        auto words = run.value(QStringLiteral("text")).toString().toHtmlEscaped();
        if (run.value(QStringLiteral("code")).toBool())
            words = tagged(words, QStringLiteral("code"));
        if (run.value(QStringLiteral("struck")).toBool())
            words = tagged(words, QStringLiteral("s"));
        if (run.value(QStringLiteral("emphasis")).toBool())
            words = tagged(words, QStringLiteral("i"));
        if (run.value(QStringLiteral("strong")).toBool())
            words = tagged(words, QStringLiteral("b"));
        const auto link = run.value(QStringLiteral("link")).toString();
        const auto file = run.value(QStringLiteral("file")).toString();
        const auto target = !link.isEmpty() ? link : file.isEmpty() ? QString {} : fileAddress(file);
        if (!target.isEmpty())
            words = QStringLiteral("<a href=\"") + target.toHtmlEscaped() + QStringLiteral("\">") + words + QStringLiteral("</a>");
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
    const auto kind = block.value(QStringLiteral("kind")).toString();
    QVariantList lists;
    const auto levels = block.value(QStringLiteral("lists")).toArray();
    for (const auto& list : levels)
        lists.append(list.toInt());
    QVariantMap shaped { { QStringLiteral("kind"), kind }, { QStringLiteral("lists"), lists },
        { QStringLiteral("quote"), block.value(QStringLiteral("quote")).toInt() },
        { QStringLiteral("mark"), block.value(QStringLiteral("mark")).toString() } };
    if (block.contains(QStringLiteral("number")))
        shaped.insert(QStringLiteral("number"), block.value(QStringLiteral("number")).toInteger());
    if (kind == QStringLiteral("code")) {
        shaped.insert(QStringLiteral("language"), block.value(QStringLiteral("language")).toString());
        shaped.insert(QStringLiteral("text"), block.value(QStringLiteral("text")).toString());
    } else if (kind == QStringLiteral("table")) {
        const auto cells = [](const QJsonArray& row) {
            QVariantList cells;
            for (const auto& cell : row)
                cells.append(richText(cell.toArray()));
            return cells;
        };
        QVariantList rows;
        const auto lines = block.value(QStringLiteral("rows")).toArray();
        for (const auto& row : lines)
            rows.append(QVariant(cells(row.toArray())));
        shaped.insert(QStringLiteral("sides"), block.value(QStringLiteral("sides")).toArray().toVariantList());
        shaped.insert(QStringLiteral("header"), cells(block.value(QStringLiteral("header")).toArray()));
        shaped.insert(QStringLiteral("rows"), rows);
    } else if (kind != QStringLiteral("rule")) {
        shaped.insert(QStringLiteral("level"), block.value(QStringLiteral("level")).toInt());
        shaped.insert(QStringLiteral("html"), richText(block.value(QStringLiteral("runs")).toArray()));
    }
    return shaped;
}

QVariantMap placed(const QJsonObject& block, qsizetype index, const QVariantMap& earlier)
{
    auto placed = shaped(block);
    int above = 0;
    int quoteBefore = 0;
    if (index > 0) {
        const auto lists = placed.value(QStringLiteral("lists")).toList();
        const auto earlierLists = earlier.value(QStringLiteral("lists")).toList();
        quoteBefore = earlier.value(QStringLiteral("quote")).toInt();
        if (placed.value(QStringLiteral("kind")).toString() == QStringLiteral("heading"))
            above = placed.value(QStringLiteral("level")).toInt() < 3 ? 18 : 14;
        else if (earlier.value(QStringLiteral("kind")).toString() == QStringLiteral("heading"))
            above = 6;
        else if (!lists.isEmpty() && !earlierLists.isEmpty() && (lists.first().toInt() > 0) == (earlierLists.first().toInt() > 0))
            above = 5;
        else
            above = 10;
    }
    placed.insert({ { QStringLiteral("key"), QString::number(index) }, { QStringLiteral("above"), above },
        { QStringLiteral("quoteBefore"), quoteBefore } });
    return placed;
}
}

ProseReading::ProseReading(QObject* parent)
    : KeyedListModel(parent)
{
    setKey(QStringLiteral("key"));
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

KeyedListModel* ChatTranscript::show(const QString& id, const QString& text, const QString& folder, const QStringList& files)
{
    auto* model = m_prose.value(id);
    if (!model) {
        model = new ProseReading(this);
        m_prose.insert(id, model);
    }
    model->read(text, folder, files);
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

ChatProse::Lines ChatProse::lines(const QString& text, const QString& folder, const QStringList& shown)
{
    const auto plain = [](const QJsonArray& runs) {
        QString words;
        for (const auto& run : runs)
            words += run.toObject().value(QStringLiteral("text")).toString();
        return words;
    };
    const auto row = [](const QJsonArray& cells, const auto& words) {
        QStringList row;
        for (const auto& cell : cells)
            row.append(words(cell.toArray()));
        return row.join(QStringLiteral(", "));
    };
    QStringList rich;
    QStringList plainLines;
    for (const auto& value : runtimeBlocks(text, folder, shown)) {
        const auto block = value.toObject();
        const auto kind = block.value(QStringLiteral("kind")).toString();
        QString line;
        QString words;
        if (kind == QStringLiteral("code")) {
            words = block.value(QStringLiteral("text")).toString();
            line = QStringLiteral("<code>") + words.toHtmlEscaped() + QStringLiteral("</code>");
        } else if (kind == QStringLiteral("table")) {
            QStringList rows { row(block.value(QStringLiteral("header")).toArray(), runsHtml) };
            QStringList plainRows { row(block.value(QStringLiteral("header")).toArray(), plain) };
            for (const auto& cells : block.value(QStringLiteral("rows")).toArray()) {
                rows.append(row(cells.toArray(), runsHtml));
                plainRows.append(row(cells.toArray(), plain));
            }
            line = rows.join(u'\n');
            words = plainRows.join(u'\n');
        } else if (kind != QStringLiteral("rule")) {
            line = runsHtml(block.value(QStringLiteral("runs")).toArray());
            words = plain(block.value(QStringLiteral("runs")).toArray());
        }
        if (line.isEmpty())
            continue;
        const auto mark = block.value(QStringLiteral("mark")).toString();
        QString sign;
        if (mark == QStringLiteral("number"))
            sign = QString::number(block.value(QStringLiteral("number")).toInteger()) + QStringLiteral(". ");
        else if (mark == QStringLiteral("done"))
            sign = QStringLiteral("\u2713 ");
        else if (!mark.isEmpty())
            sign = QStringLiteral("\u2022 ");
        rich.append(sign + line);
        plainLines.append(sign + words);
    }
    if (rich.isEmpty())
        return {};
    return { .rich = preWrapped(rich.join(u'\n')), .plain = plainLines.join(u'\n') };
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
        parts.append(QVariantMap { { QStringLiteral("text"), plain }, { QStringLiteral("html"), runsHtml(words) },
            { QStringLiteral("mention"), -1 } });
        words = {};
        plain.clear();
    };
    const auto runs = runtimeRuns(message, named);
    for (const auto& value : runs) {
        const auto run = value.toObject();
        const auto written = run.value(QStringLiteral("text")).toString();
        if (!run.contains(QStringLiteral("mention"))) {
            words.append(run);
            plain += written;
            continue;
        }
        close();
        parts.append(QVariantMap { { QStringLiteral("text"), written }, { QStringLiteral("html"), written.toHtmlEscaped() },
            { QStringLiteral("mention"), run.value(QStringLiteral("mention")).toInt() } });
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
        return { { QStringLiteral("action"), QStringLiteral("open") } };
    case LinkDecision::Action::Ask:
        return { { QStringLiteral("action"), QStringLiteral("ask") }, { QStringLiteral("url"), decision.url },
            { QStringLiteral("shown"), decision.shown } };
    case LinkDecision::Action::Refuse:
        break;
    }
    return { { QStringLiteral("action"), QStringLiteral("refuse") }, { QStringLiteral("shown"), decision.shown },
        { QStringLiteral("reason"), decision.reason } };
}

}
