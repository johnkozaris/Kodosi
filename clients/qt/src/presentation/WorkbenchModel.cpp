#include "presentation/WorkbenchModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"

#include <QSettings>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr qreal railWidth = 78;

qreal listWidth(qreal width)
{
    return std::clamp(width, 220.0, 380.0);
}

qreal dosiWidth(qreal width)
{
    return std::clamp(width, 340.0, 640.0);
}

}

WorkbenchModel::WorkbenchModel(QSettings& settings, SessionCatalogModel& sessions)
    : m_settings(settings)
    , m_sessions(sessions)
    , m_sidebarOpen(settings.value(u"window/sidebar"_s, true).toBool())
    , m_listWidth(listWidth(settings.value(u"window/sidebarWidth"_s, 252.0).toDouble()))
    , m_dosiWidth(dosiWidth(settings.value(u"window/dosiWidth"_s, 420.0).toDouble()))
    , m_projectsCollapsed(settings.value(u"window/projectsCollapsed"_s, false).toBool())
    , m_dosiOpen(settings.value(u"window/dosi"_s, false).toBool())
{
    connect(&sessions, &SessionCatalogModel::received, this, &WorkbenchModel::followSessions);
}

bool WorkbenchModel::keep(bool& held, bool value, const QString& key)
{
    if (std::exchange(held, value) == value)
        return false;
    m_settings.setValue(key, value);
    return true;
}

void WorkbenchModel::setPage(Page value)
{
    if (m_page == value)
        return;
    if (m_page == Sessions || m_page == Projects)
        m_workPage = m_page;
    m_page = value;
    setDosiCanvasShown(false);
    emit pageChanged();
}

void WorkbenchModel::togglePage(Page page)
{
    if (m_page == page)
        leavePage();
    else
        setPage(page);
}

void WorkbenchModel::leavePage()
{
    if (m_page == Settings || m_page == People)
        setPage(m_workPage);
}

void WorkbenchModel::showSettings(SettingsSection section, bool focusesDeviceCode)
{
    if (std::exchange(m_settingsSection, section) != section)
        emit settingsSectionChanged();
    if (std::exchange(m_focusesDeviceCode, focusesDeviceCode) != focusesDeviceCode)
        emit focusesDeviceCodeChanged();
    setPage(Settings);
}

void WorkbenchModel::setSidebarOpen(bool value)
{
    if (!keep(m_sidebarOpen, value, u"window/sidebar"_s))
        return;
    emit sidebarOpenChanged();
    emit sidebarWidthChanged();
}

qreal WorkbenchModel::sidebarWidth() const
{
    return !m_sidebarOpen ? railWidth : m_dosiOpen ? m_dosiWidth : m_listWidth;
}

void WorkbenchModel::resizeSidebar(qreal width)
{
    if (!m_sidebarOpen)
        return;
    auto& held = m_dosiOpen ? m_dosiWidth : m_listWidth;
    const auto next = m_dosiOpen ? dosiWidth(width) : listWidth(width);
    if (qFuzzyCompare(held, next))
        return;
    held = next;
    m_settings.setValue(m_dosiOpen ? u"window/dosiWidth"_s : u"window/sidebarWidth"_s, next);
    emit sidebarWidthChanged();
}

void WorkbenchModel::setProjectsCollapsed(bool value)
{
    if (keep(m_projectsCollapsed, value, u"window/projectsCollapsed"_s))
        emit projectsCollapsedChanged();
}

void WorkbenchModel::setDosiOpen(bool value)
{
    if (!keep(m_dosiOpen, value, u"window/dosi"_s))
        return;
    if (!value)
        setDosiCanvasShown(false);
    emit dosiOpenChanged();
    emit sidebarWidthChanged();
}

void WorkbenchModel::openDosi()
{
    setSidebarOpen(true);
    setDosiOpen(true);
}

void WorkbenchModel::toggleDosi()
{
    if (showsDosi())
        setDosiOpen(false);
    else
        openDosi();
}

void WorkbenchModel::setDosiCanvasShown(bool value)
{
    if (std::exchange(m_dosiCanvasShown, value) != value)
        emit dosiCanvasChanged();
}

void WorkbenchModel::setDosiCanvasComputer(const QString& value)
{
    if (std::exchange(m_dosiCanvasComputer, value) != value)
        emit dosiCanvasChanged();
}

void WorkbenchModel::showDosiCanvas(const QString& computer)
{
    setDosiCanvasComputer(computer);
    openDosi();
    setDosiCanvasShown(true);
}

void WorkbenchModel::noteOutside(const QString& id)
{
    if (m_notedOutside.contains(id))
        return;
    m_notedOutside.append(id);
    emit notedOutsideChanged();
}

void WorkbenchModel::dismissNote(const QString& id, const QString& note)
{
    if (std::exchange(m_dismissedNotes[id], note) != note)
        emit dismissedNotesChanged();
}

void WorkbenchModel::reset()
{
    setDosiCanvasShown(false);
    setDosiCanvasComputer({});
    if (std::exchange(m_focusesDeviceCode, false))
        emit focusesDeviceCodeChanged();
    m_notedOutside.clear();
    emit notedOutsideChanged();
    m_dismissedNotes.clear();
    emit dismissedNotesChanged();
}

void WorkbenchModel::followSessions()
{
    if (m_notedOutside.removeIf([this](const QString& id) { return !m_sessions.session(id); }) > 0)
        emit notedOutsideChanged();
    if (m_dismissedNotes.removeIf([this](QVariantMap::iterator note) { return !m_sessions.session(note.key()); }) > 0)
        emit dismissedNotesChanged();
}

}
