#include "AppLanguage.hpp"

#include <QCoreApplication>
#include <QLibraryInfo>
#include <QLocale>
#include <QTranslator>

#include <kodosi_runtime.h>

#include <array>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi::AppLanguage {
namespace {

QString g_current = u"en"_s;
QTranslator* g_own = nullptr;
QTranslator* g_qt = nullptr;

[[maybe_unused]] constexpr std::array qtTexts {
    QT_TRANSLATE_NOOP("QPlatformTheme", "OK"),
    QT_TRANSLATE_NOOP("QPlatformTheme", "Cancel"),
    QT_TRANSLATE_NOOP("QPlatformTheme", "Close"),
    QT_TRANSLATE_NOOP("QGnomeTheme", "&OK"),
    QT_TRANSLATE_NOOP("QGnomeTheme", "&Cancel"),
    QT_TRANSLATE_NOOP("QGnomeTheme", "&Close"),
    QT_TRANSLATE_NOOP("UndoAction", "Undo"),
    QT_TRANSLATE_NOOP("RedoAction", "Redo"),
    QT_TRANSLATE_NOOP("CutAction", "Cut"),
    QT_TRANSLATE_NOOP("CopyAction", "Copy"),
    QT_TRANSLATE_NOOP("PasteAction", "Paste"),
    QT_TRANSLATE_NOOP("DeleteAction", "Delete"),
    QT_TRANSLATE_NOOP("SelectAllAction", "Select All"),
};

QString qtName(const QString& tag)
{
    return tag == "zh-Hans"_L1 ? u"zh_CN"_s : tag;
}

QString supported(const QString& asked)
{
    const auto lower = asked.toLower().replace(u'_', u'-');
    if (lower.startsWith("zh"_L1))
        return !lower.contains(u"hans"_s)
                && (lower.contains(u"hant"_s) || lower.endsWith("-tw"_L1)
                    || lower.endsWith("-hk"_L1) || lower.endsWith("-mo"_L1))
            ? QString()
            : u"zh-Hans"_s;
    for (const auto& choice : choices()) {
        if (lower == choice.tag || lower.startsWith(choice.tag + u'-'))
            return choice.tag;
    }
    return {};
}

QString system()
{
    for (const auto& asked : QLocale::system().uiLanguages()) {
        if (const auto tag = supported(asked); !tag.isEmpty())
            return tag;
    }
    return u"en"_s;
}

}

const QList<Choice>& choices()
{
    static const QList<Choice> all {
        { u"en"_s, u"English"_s },
        { u"de"_s, u"Deutsch"_s },
        { u"el"_s, u"Ελληνικά"_s },
        { u"es"_s, u"Español"_s },
        { u"fr"_s, u"Français"_s },
        { u"it"_s, u"Italiano"_s },
        { u"ja"_s, u"日本語"_s },
        { u"ko"_s, u"한국어"_s },
        { u"zh-Hans"_s, u"简体中文"_s },
    };
    return all;
}

QString resolved(const QString& chosen)
{
    const auto tag = supported(chosen);
    return tag.isEmpty() ? system() : tag;
}

QString name(const QString& tag)
{
    for (const auto& choice : choices()) {
        if (choice.tag == tag)
            return choice.name;
    }
    return tag;
}

void install(QCoreApplication& app, const QString& chosen)
{
    const auto tag = resolved(chosen);
    kodosi_set_language(tag.toUtf8().constData());
    for (auto* translator : { std::exchange(g_own, nullptr), std::exchange(g_qt, nullptr) }) {
        if (translator != nullptr) {
            QCoreApplication::removeTranslator(translator);
            delete translator;
        }
    }
    g_current = tag;
    const QLocale locale(qtName(tag));
    // Dates and numbers look as in the region of the person, whatever the language of the app is.
    QLocale::setDefault(QLocale(locale.language(), locale.script(), QLocale::system().territory()));
    g_own = new QTranslator(&app);
    if (g_own->load(u":/i18n/kodosi_%1.qm"_s.arg(qtName(tag))))
        QCoreApplication::installTranslator(g_own);
    if (tag == "en"_L1)
        return;
    g_qt = new QTranslator(&app);
    if (g_qt->load(locale, u"qt"_s, u"_"_s, QLibraryInfo::path(QLibraryInfo::TranslationsPath)))
        QCoreApplication::installTranslator(g_qt);
}

QString current()
{
    return g_current;
}

}
