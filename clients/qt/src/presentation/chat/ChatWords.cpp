#include "presentation/chat/ChatWords.hpp"

#include <QHash>
#include <QLocale>
#include <cmath>

namespace kodosi {

QString ChatWords::icon(const QString& kind)
{
    static const QHash<QString, QString> icons { { QStringLiteral("command"), QStringLiteral("prompt") },
        { QStringLiteral("read"), QStringLiteral("doc") }, { QStringLiteral("edit"), QStringLiteral("edit") },
        { QStringLiteral("write"), QStringLiteral("compose") }, { QStringLiteral("search"), QStringLiteral("search") },
        { QStringLiteral("web"), QStringLiteral("web") }, { QStringLiteral("agent"), QStringLiteral("agents") },
        { QStringLiteral("question"), QStringLiteral("ask") }, { QStringLiteral("plan"), QStringLiteral("tasks") } };
    return icons.value(kind, QStringLiteral("tools"));
}

QString ChatWords::mode(const QString& mode)
{
    if (mode == QStringLiteral("ask"))
        return tr("Ask");
    if (mode == QStringLiteral("auto"))
        return tr("Auto");
    if (mode == QStringLiteral("unrestricted"))
        return tr("Unrestricted");
    if (mode == QStringLiteral("edits"))
        return tr("Edits");
    if (mode == QStringLiteral("plan"))
        return tr("Plan");
    if (mode == QStringLiteral("rules"))
        return tr("Rules");
    return {};
}

QString ChatWords::modeIcon(const QString& mode)
{
    static const QHash<QString, QString> icons { { QStringLiteral("ask"), QStringLiteral("ask") },
        { QStringLiteral("auto"), QStringLiteral("wand") }, { QStringLiteral("unrestricted"), QStringLiteral("unrestricted") },
        { QStringLiteral("edits"), QStringLiteral("edit") }, { QStringLiteral("plan"), icon(QStringLiteral("plan")) },
        { QStringLiteral("rules"), QStringLiteral("lock") } };
    return icons.value(mode);
}

QString ChatWords::trail(int steps, int decisions)
{
    if (steps == 0 && decisions == 0)
        return tr("Thought");
    const auto decided = tr("%n decisions", "", decisions);
    if (steps == 0)
        return decided;
    const auto done = tr("%n steps", "", steps);
    return decisions > 0 ? tr("%1, %2").arg(done, decided) : done;
}

QString ChatWords::duration(qint64 ms)
{
    const auto seconds = ms / 1000 + (ms % 1000 >= 500 ? 1 : 0);
    QStringList parts;
    if (seconds >= 3600)
        parts.append(tr("%1h").arg(seconds / 3600));
    if (seconds % 3600 >= 60)
        parts.append(tr("%1m").arg(seconds / 60 % 60));
    if (seconds % 60 > 0 || seconds == 0)
        parts.append(tr("%1s").arg(seconds % 60));
    auto words = parts.takeFirst();
    for (const auto& part : parts)
        words = tr("%1 %2", "the parts of a duration").arg(words, part);
    return words;
}

QString ChatWords::cost(double dollars)
{
    return QLocale().toCurrencyString(dollars, tr("$", "the sign of US dollars"), 2);
}

QString ChatWords::credits(double count)
{
    return QLocale().toString(std::round(count * 100) / 100, 'f', QLocale::FloatingPointShortest);
}

QString ChatWords::modelName(const QString& model, const QVariantMap& models)
{
    const auto known = models.value(QStringLiteral("models")).toList();
    for (const auto& entry : known) {
        const auto option = entry.toMap();
        if (option.value(QStringLiteral("id")).toString() == model)
            return option.value(QStringLiteral("label")).toString();
    }
    const auto parts = model.section(u'[', 0, 0).split(u'-');
    for (const auto& entry : known) {
        const auto option = entry.toMap();
        const auto at = parts.indexOf(option.value(QStringLiteral("id")).toString());
        if (at < 0)
            continue;
        QStringList version;
        for (auto part = at + 1; part < parts.size(); ++part) {
            const auto& piece = parts.at(part);
            if (piece.isEmpty() || piece.size() > 2 || !std::ranges::all_of(piece, [](QChar c) { return c.isDigit(); }))
                break;
            version.append(piece);
        }
        const auto label = option.value(QStringLiteral("label")).toString();
        return version.isEmpty() ? label : label + u' ' + version.join(u'.');
    }
    return model;
}

}
