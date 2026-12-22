#include "presentation/DesktopSettings.hpp"
#include "app/AppLanguage.hpp"
#include "terminal/TerminalSettings.hpp"
#include <QDir>
#include <QFileInfo>
#include <QFontDatabase>
#include <QList>
#include <algorithm>
#include <cmath>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
struct KnownAgent {
    QString id, label;
};
const QList<KnownAgent>& knownAgents()
{
    static const QList<KnownAgent> agents { { u"claude"_s, u"Claude Code"_s },
        { u"codex"_s, u"Codex"_s }, { u"copilot"_s, u"Copilot CLI"_s },
        { u"cursor"_s, u"Cursor"_s }, { u"opencode"_s, u"OpenCode"_s },
        { u"antigravity"_s, u"Antigravity CLI"_s } };
    return agents;
}
const QList<std::pair<QString, bool>>& viewerDefaults()
{
    static const QList<std::pair<QString, bool>> defaults { { u"documents"_s, true },
        { u"documentPages"_s, true }, { u"darkDocuments"_s, false },
        { u"sheets"_s, true }, { u"darkSheets"_s, true },
        { u"presentations"_s, true }, { u"pdfs"_s, true },
        { u"darkPdfs"_s, false }, { u"texts"_s, true } };
    return defaults;
}
}
DesktopSettings::DesktopSettings(std::unique_ptr<QSettings> settings, bool keepRunningByDefault, QObject* parent)
    : QObject(parent)
    , m_settings(std::move(settings))
    , m_keepRunningByDefault(keepRunningByDefault)
{
    const auto family
        = m_settings->value(u"terminal/fontFamily"_s, u"monospace"_s).toString();
    if (!family.trimmed().isEmpty() && family.size() <= 256 && !family.contains(QChar::Null))
        m_fontFamily = family;
    m_fontSize = terminalFontPixels.clamp(m_settings->value(u"terminal/fontSize"_s, 13).toInt());
    m_scrollback
        = terminalScrollbackLines.clamp(m_settings->value(u"terminal/scrollback"_s, 10000).toInt());
    m_cursor = static_cast<CursorStyle>(
        std::clamp(m_settings->value(u"terminal/cursor"_s, 0).toInt(), 0, 2));
    const auto line = m_settings->value(u"terminal/lineHeight"_s, 1.0).toDouble();
    m_lineHeight = std::isfinite(line) ? terminalLineHeights.clamp(line) : 1.0;
    m_blink = m_settings->value(u"terminal/blink"_s, false).toBool();
    m_directory = m_settings->value(u"terminal/directory"_s).toString();
    m_branchFolder = m_settings->value(u"terminal/branchFolder"_s).toString();
    m_computer = m_settings->value(u"terminal/computer"_s).toString();
    if (const auto keep = m_settings->value(u"app/keepRunning"_s); keep.isValid())
        m_keepRunning = keep.toBool();
    m_opensCanvas = m_settings->value(u"canvas/opensItself"_s, true).toBool();
    m_notifies = m_settings->value(u"app/notifies"_s, true).toBool();
    m_updatesAutomatically = m_settings->value(u"app/updatesAutomatically"_s, true).toBool();
    m_language = m_settings->value(u"app/language"_s).toString();
    for (const auto& [name, usual] : viewerDefaults())
        m_viewers.insert(name, m_settings->value(u"viewers/"_s + name, usual).toBool());
}
QVariantMap DesktopSettings::viewers() const
{
    QVariantMap viewers;
    for (const auto& [name, on] : m_viewers.asKeyValueRange())
        viewers.insert(name, on);
    return viewers;
}
QVariantMap DesktopSettings::shownViews() const
{
    return { { u"docx"_s, m_viewers.value(u"documents"_s) },
        { u"xlsx"_s, m_viewers.value(u"sheets"_s) },
        { u"pptx"_s, m_viewers.value(u"presentations"_s) },
        { u"pdf"_s, m_viewers.value(u"pdfs"_s) },
        { u"text"_s, m_viewers.value(u"texts"_s) } };
}
QVariantMap DesktopSettings::viewPreferences() const
{
    const auto dark = [this](const QString& name) { return QVariantMap { { u"dark"_s, m_viewers.value(name) } }; };
    return { { u"docx"_s,
                 QVariantMap { { u"pages"_s, m_viewers.value(u"documentPages"_s) },
                     { u"dark"_s, m_viewers.value(u"darkDocuments"_s) } } },
        { u"xlsx"_s, dark(u"darkSheets"_s) }, { u"pptx"_s, QVariantMap {} },
        { u"pdf"_s, dark(u"darkPdfs"_s) }, { u"text"_s, QVariantMap {} } };
}
void DesktopSettings::setViewer(const QString& name, bool on)
{
    if (!m_viewers.contains(name) || m_viewers.value(name) == on)
        return;
    m_viewers.insert(name, on);
    persist();
    emit settingsChanged();
}
QString DesktopSettings::agentOf(const QString& program)
{
    const auto agent = std::ranges::find(knownAgents(), program, &KnownAgent::id);
    return agent == knownAgents().end() ? u"shell"_s : agent->id;
}
QString DesktopSettings::agentNamed(const QString& name)
{
    const auto agent = std::ranges::find_if(
        knownAgents(), [&](const KnownAgent& known) { return name.contains(known.id, Qt::CaseInsensitive); });
    return agent == knownAgents().end() ? u"shell"_s : agent->id;
}
QString DesktopSettings::agentLabel(const QString& agent)
{
    const auto known = std::ranges::find(knownAgents(), agent, &KnownAgent::id);
    return known == knownAgents().end() ? tr("Shell") : known->label;
}
QString DesktopSettings::effortLabel(const QString& effort)
{
    if (effort == "none"_L1)
        return tr("None");
    if (effort == "minimal"_L1)
        return tr("Minimal");
    if (effort == "low"_L1)
        return tr("Low");
    if (effort == "medium"_L1)
        return tr("Medium");
    if (effort == "high"_L1)
        return tr("High");
    if (effort == "xhigh"_L1)
        return tr("Extra high");
    if (effort == "max"_L1)
        return tr("Max");
    return effort.left(1).toUpper() + effort.mid(1);
}
QString DesktopSettings::opening(bool ownChat, bool chat)
{
    if (ownChat)
        return chat ? tr("Works in the chat, in a separate conversation.") : tr("Its own app runs in the terminal.");
    return chat ? tr("You can switch to the terminal at any time.")
                : tr("You can switch to the chat at any time.");
}
QString DesktopSettings::homeDirectory() const
{
    return QDir::homePath();
}
QString DesktopSettings::effectiveWorkingDirectory() const
{
    const QFileInfo info(m_directory);
    return !m_directory.isEmpty() && info.isDir() && info.isReadable() ? info.canonicalFilePath()
                                                                       : homeDirectory();
}
bool DesktopSettings::apply(
    const QString& family, int size, int cursor, double line, int scrollback, bool blink)
{
    if (family.trimmed().isEmpty() || family.size() > 256 || family.contains(QChar::Null)
        || !terminalFontPixels.holds(size) || cursor < 0 || cursor > 2 || !terminalLineHeights.holds(line)
        || !terminalScrollbackLines.holds(scrollback)) {
        m_error = tr("Choose valid terminal settings.");
        emit settingsErrorChanged();
        return false;
    }
    m_fontFamily = family.trimmed();
    m_fontSize = size;
    m_cursor = static_cast<CursorStyle>(cursor);
    m_lineHeight = line;
    m_scrollback = scrollback;
    m_blink = blink;
    const bool saved = persist();
    emit settingsChanged();
    return saved;
}
void DesktopSettings::setWorkingDirectory(const QString& path)
{
    const QFileInfo info(path);
    if (!QDir::isAbsolutePath(path) || !info.isDir() || !info.isReadable())
        return;
    m_directory = info.canonicalFilePath();
    persist();
    emit settingsChanged();
}
void DesktopSettings::setLastComputer(const QString& computer)
{
    if (computer == m_computer)
        return;
    m_computer = computer;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setKeepRunning(bool keep)
{
    if (m_keepRunning == keep)
        return;
    m_keepRunning = keep;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setOpensCanvas(bool opens)
{
    if (opens == m_opensCanvas)
        return;
    m_opensCanvas = opens;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setNotifies(bool notifies)
{
    if (notifies == m_notifies)
        return;
    m_notifies = notifies;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setUpdatesAutomatically(bool automatic)
{
    if (automatic == m_updatesAutomatically)
        return;
    m_updatesAutomatically = automatic;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setLanguage(const QString& language)
{
    if (language == m_language)
        return;
    m_language = language;
    persist();
    emit settingsChanged();
}
QString DesktopSettings::currentLanguage() const
{
    return AppLanguage::current();
}
QString DesktopSettings::nextLanguage() const
{
    return AppLanguage::resolved(m_language);
}
QVariantList DesktopSettings::languages() const
{
    QVariantList languages;
    for (const auto& choice : AppLanguage::choices())
        languages.append(QVariantMap { { u"tag"_s, choice.tag }, { u"name"_s, choice.name } });
    return languages;
}
QString DesktopSettings::languageName(const QString& tag) const
{
    return AppLanguage::name(tag);
}
void DesktopSettings::setBranchFolder(const QString& path)
{
    const QFileInfo info(path);
    if (!path.isEmpty() && (!QDir::isAbsolutePath(path) || !info.isDir() || !info.isWritable()))
        return;
    m_branchFolder = path.isEmpty() ? QString {} : info.canonicalFilePath();
    persist();
    emit settingsChanged();
}
QStringList DesktopSettings::fixedFonts()
{
    QStringList fixed;
    for (const auto& family : QFontDatabase::families()) {
        if (!QFontDatabase::isPrivateFamily(family) && QFontDatabase::isFixedPitch(family))
            fixed.append(family);
    }
    return fixed;
}
void DesktopSettings::resetTerminal()
{
    apply(u"monospace"_s, 13, Block, 1.0, 10000, false);
}
void DesktopSettings::clearError()
{
    if (!m_error.isEmpty()) {
        m_error.clear();
        emit settingsErrorChanged();
    }
}
bool DesktopSettings::persist()
{
    m_settings->setValue(u"terminal/fontFamily"_s, m_fontFamily);
    m_settings->setValue(u"terminal/fontSize"_s, m_fontSize);
    m_settings->setValue(u"terminal/cursor"_s, static_cast<int>(m_cursor));
    m_settings->setValue(u"terminal/lineHeight"_s, m_lineHeight);
    m_settings->setValue(u"terminal/scrollback"_s, m_scrollback);
    m_settings->setValue(u"terminal/blink"_s, m_blink);
    m_settings->setValue(u"terminal/directory"_s, m_directory);
    m_settings->setValue(u"terminal/branchFolder"_s, m_branchFolder);
    m_settings->setValue(u"terminal/computer"_s, m_computer);
    if (m_keepRunning)
        m_settings->setValue(u"app/keepRunning"_s, *m_keepRunning);
    m_settings->setValue(u"canvas/opensItself"_s, m_opensCanvas);
    m_settings->setValue(u"app/notifies"_s, m_notifies);
    m_settings->setValue(u"app/updatesAutomatically"_s, m_updatesAutomatically);
    if (m_language.isEmpty())
        m_settings->remove(u"app/language"_s);
    else
        m_settings->setValue(u"app/language"_s, m_language);
    for (const auto& [name, on] : m_viewers.asKeyValueRange())
        m_settings->setValue(u"viewers/"_s + name, on);
    m_settings->sync();
    if (m_settings->status() != QSettings::NoError) {
        m_error = tr("Kodosi could not save its settings.");
        emit settingsErrorChanged();
        return false;
    }
    clearError();
    return true;
}
}
