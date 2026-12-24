#include "presentation/settings/DesktopSettings.hpp"

#include "app/AppLanguage.hpp"

#include <QDir>
#include <QFileInfo>
#include <QFontDatabase>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

DesktopSettings::DesktopSettings(std::unique_ptr<QSettings> file, bool keepRunningByDefault)
    : m_file(std::move(file))
    , m_keepRunningByDefault(keepRunningByDefault)
{
}

void DesktopSettings::store(QAnyStringView key, const QVariant& value)
{
    m_file->setValue(key, value);
    save();
}

void DesktopSettings::save()
{
    m_file->sync();
    m_error = m_file->status() == QSettings::NoError ? QString {} : tr("Kodosi could not save its settings.");
    emit changed();
}

TerminalSettings DesktopSettings::terminal() const
{
    const auto usual = usualTerminal();
    return TerminalSettings {
        .fontFamily = m_file->value(u"terminal/fontFamily", usual.fontFamily).toString(),
        .fontSize = m_file->value(u"terminal/fontSize", usual.fontSize).toInt(),
        .lineHeight = m_file->value(u"terminal/lineHeight", usual.lineHeight).toDouble(),
        .cursor = m_file->value(u"terminal/cursor", usual.cursor).toInt(),
        .blink = m_file->value(u"terminal/blink", usual.blink).toBool(),
        .scrollback = m_file->value(u"terminal/scrollback", usual.scrollback).toInt(),
    }.bounded();
}

void DesktopSettings::setTerminal(const TerminalSettings& settings)
{
    m_file->setValue(u"terminal/fontFamily", settings.fontFamily);
    m_file->setValue(u"terminal/fontSize", settings.fontSize);
    m_file->setValue(u"terminal/lineHeight", settings.lineHeight);
    m_file->setValue(u"terminal/cursor", settings.cursor);
    m_file->setValue(u"terminal/blink", settings.blink);
    m_file->setValue(u"terminal/scrollback", settings.scrollback);
    save();
}

QString DesktopSettings::homeDirectory() const
{
    return QDir::homePath();
}

QString DesktopSettings::workingDirectory() const
{
    const QFileInfo folder(m_file->value(u"terminal/directory").toString());
    return folder.isDir() && folder.isReadable() ? folder.canonicalFilePath() : homeDirectory();
}

void DesktopSettings::setWorkingDirectory(const QString& path)
{
    if (const QFileInfo folder(path); folder.isAbsolute() && folder.isDir() && folder.isReadable())
        store(u"terminal/directory", folder.canonicalFilePath());
}

QVariantMap DesktopSettings::viewers() const
{
    QVariantMap viewers { { u"documents"_s, true }, { u"documentPages"_s, true }, { u"darkDocuments"_s, false }, { u"sheets"_s, true },
        { u"darkSheets"_s, true }, { u"presentations"_s, true }, { u"pdfs"_s, true }, { u"darkPdfs"_s, false }, { u"texts"_s, true } };
    for (auto viewer = viewers.begin(); viewer != viewers.end(); ++viewer)
        *viewer = m_file->value(u"viewers/"_s + viewer.key(), *viewer).toBool();
    return viewers;
}

void DesktopSettings::setViewer(const QString& name, bool on)
{
    store(u"viewers/"_s + name, on);
}

QString DesktopSettings::currentLanguage() const
{
    return AppLanguage::current();
}

QString DesktopSettings::nextLanguage() const
{
    const auto next = AppLanguage::resolved(language());
    return next == AppLanguage::current() ? QString {} : AppLanguage::name(next);
}

QVariantList DesktopSettings::languages() const
{
    QVariantList languages;
    for (const auto& choice : AppLanguage::choices())
        languages.append(QVariantMap { { u"value"_s, choice.tag }, { u"label"_s, choice.name } });
    return languages;
}

QStringList DesktopSettings::fixedFonts()
{
    auto families = QFontDatabase::families();
    families.removeIf([](const QString& family) { return QFontDatabase::isPrivateFamily(family) || !QFontDatabase::isFixedPitch(family); });
    return families;
}

}
