#include "terminal/TerminalView.hpp"

#include "presentation/Link.hpp"
#include "terminal/TerminalLink.hpp"

#include <QCursor>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QHoverEvent>
#include <QMouseEvent>
#include <QStyleHints>
#include <QWheelEvent>

#include <algorithm>
#include <cmath>
#include <utility>

namespace kodosi {
namespace {

TerminalMouseButton mouseButton(Qt::MouseButton button)
{
    return button == Qt::LeftButton ? TerminalMouseButton::Left
        : button == Qt::RightButton ? TerminalMouseButton::Right
        : button == Qt::MiddleButton ? TerminalMouseButton::Middle
                                     : TerminalMouseButton::None;
}

}

void TerminalView::mousePressEvent(QMouseEvent* event)
{
    m_pressedAt = event->timestamp();
    event->setAccepted(terminalReady() && interactionAvailable() && pressMouse(*event));
}

void TerminalView::mouseDoubleClickEvent(QMouseEvent* event)
{
    // Qt says the second press twice.
    if (event->timestamp() != m_pressedAt)
        mousePressEvent(event);
}

void TerminalView::mouseMoveEvent(QMouseEvent* event)
{
    event->setAccepted(moveMouse(*event));
}

void TerminalView::mouseReleaseEvent(QMouseEvent* event)
{
    event->setAccepted(releaseMouse(*event));
}

bool TerminalView::pressMouse(const QMouseEvent& event)
{
    forceActiveFocus(Qt::MouseFocusReason);
    m_pressedLink.reset();
    m_selecting = false;
    if (reportMouse(TerminalMouseAction::Press, mouseButton(event.button()), event.position(), event.modifiers(), true)) {
        m_reportedMouseButton = event.button();
        return true;
    }
    if (event.button() == Qt::RightButton) {
        emit contextMenuRequested(event.position().x(), event.position().y());
        return true;
    }
    if (event.button() == Qt::MiddleButton && QGuiApplication::clipboard()->supportsSelection()) {
        paste(QClipboard::Selection);
        return true;
    }
    const auto cell = cellAt(event.position());
    if (event.button() != Qt::LeftButton || !cell || !m_terminal)
        return false;
    if (opensLinks(event.modifiers()))
        m_pressedLink = linkAt(*cell);
    if (m_pressedLink)
        return true;
    constexpr std::uint64_t nanoseconds = 1'000'000;
    const auto interval = static_cast<std::uint64_t>(QGuiApplication::styleHints()->mouseDoubleClickInterval());
    m_selecting = show(m_terminal->kernel->pressSelection(m_frame->viewportRevision,
        { .pointer = selectionPointer(*cell, event.position()), .timeNs = event.timestamp() * nanoseconds,
            .repeatIntervalNs = interval * nanoseconds, .repeatDistance = terminalCellSize().width() * devicePixelRatio(),
            .output = event.modifiers().testFlag(Qt::ControlModifier) }));
    return true;
}

bool TerminalView::moveMouse(const QMouseEvent& event)
{
    if (m_reportedMouseButton != Qt::NoButton
        && reportMouse(TerminalMouseAction::Motion, mouseButton(m_reportedMouseButton), event.position(), event.modifiers(),
            event.buttons() != Qt::NoButton))
        return true;
    if (!event.buttons().testFlag(Qt::LeftButton) || (!m_pressedLink && !m_selecting))
        return false;
    if (!m_pressedLink)
        dragSelection(event.position(), event.modifiers());
    return true;
}

bool TerminalView::releaseMouse(const QMouseEvent& event)
{
    if (event.button() == m_reportedMouseButton) {
        (void)reportMouse(TerminalMouseAction::Release, mouseButton(event.button()), event.position(), event.modifiers(), false);
        m_reportedMouseButton = Qt::NoButton;
        return true;
    }
    if (event.button() != Qt::LeftButton)
        return false;
    if (const auto pressed = std::exchange(m_pressedLink, std::nullopt)) {
        if (const auto cell = cellAt(event.position()); cell && linkAt(*cell) == pressed)
            openLink(*pressed);
        return true;
    }
    if (!m_selecting)
        return false;
    dragSelection(event.position(), event.modifiers());
    m_selecting = false;
    if (m_terminal)
        m_terminal->kernel->releaseSelection();
    if (QGuiApplication::clipboard()->supportsSelection())
        copySelection(QClipboard::Selection);
    return true;
}

void TerminalView::dragSelection(const QPointF& position, Qt::KeyboardModifiers modifiers)
{
    const auto terminal = m_terminal;
    const auto cell = cellAt(position, true);
    if (!cell || !terminal)
        return;
    const auto size = terminalCellSize() * devicePixelRatio();
    m_selecting = show(terminal->kernel->dragSelection(m_frame->viewportRevision,
        { .pointer = selectionPointer(*cell, position), .cellWidth = static_cast<std::uint32_t>(std::lround(size.width())),
            .screenHeight = static_cast<std::uint32_t>(std::lround(size.height() * m_frame->rows)),
            .rectangle = modifiers.testFlags(Qt::ControlModifier | Qt::AltModifier) }));
    if (!m_selecting)
        show(terminal->kernel->clearSelection());
}

TerminalSelectionPointer TerminalView::selectionPointer(const QPoint& cell, const QPointF& position) const
{
    const auto point = gridPoint(position) * devicePixelRatio();
    return { .column = static_cast<std::uint16_t>(cell.x()), .row = static_cast<std::uint16_t>(cell.y()), .x = point.x(), .y = point.y() };
}

void TerminalView::hoverMoveEvent(QHoverEvent* event)
{
    m_hoverPosition = event->position();
    (void)reportMouse(TerminalMouseAction::Motion, TerminalMouseButton::None, event->position(), event->modifiers(), false);
    updatePointer(event->modifiers());
    event->accept();
}

void TerminalView::hoverLeaveEvent(QHoverEvent* event)
{
    m_hoverPosition.reset();
    showTerminalPointer();
    event->accept();
}

void TerminalView::wheelEvent(QWheelEvent* event)
{
    const bool turned = event->pixelDelta().y() != 0 || event->angleDelta().y() != 0;
    event->setAccepted(turned && terminalReady() && interactionAvailable());
    const auto rows = event->isAccepted() ? wheelRows(*event) : 0;
    const auto button = rows < 0 ? TerminalMouseButton::WheelUp : TerminalMouseButton::WheelDown;
    const auto report = [&] { return reportMouse(TerminalMouseAction::Press, button, event->position(), event->modifiers(), false); };
    if (rows == 0)
        return;
    if (!report()) {
        show(m_terminal->kernel->scroll({ TerminalScroll::By::Rows, rows }));
        return;
    }
    for (int row = 1; row < std::abs(rows); ++row)
        (void)report();
}

/// A smooth wheel turns by pixels, another one by notches of three rows. What is less than a row waits for the next turn.
int TerminalView::wheelRows(const QWheelEvent& event)
{
    constexpr qreal most = 100;
    const auto pixels = event.pixelDelta().y();
    const auto turned = pixels != 0 ? pixels / terminalCellSize().height() : event.angleDelta().y() * 3.0 / 120;
    m_wheelRest += std::clamp(turned, -most, most);
    const auto rows = static_cast<int>(m_wheelRest);
    m_wheelRest -= rows;
    return -rows;
}

/// Tells the program about the mouse, if it wants to know. With Shift, the mouse is the person's.
bool TerminalView::reportMouse(TerminalMouseAction action, TerminalMouseButton button, const QPointF& position,
    Qt::KeyboardModifiers modifiers, bool anyButtonPressed)
{
    const bool releases = action == TerminalMouseAction::Release;
    if (!takesInput() || (!releases && modifiers.testFlag(Qt::ShiftModifier) && !m_frame->mouseShiftCapture))
        return false;
    const auto cell = terminalCellSize();
    const auto grid = gridSize();
    auto point = gridPoint(position);
    // A drag can end beyond the grid. The program still owns the button that it heard of.
    if (releases)
        point = { std::clamp(point.x(), 0.0, std::max(0.0, grid.width() - 1)), std::clamp(point.y(), 0.0, std::max(0.0, grid.height() - 1)) };
    if (cell.isEmpty() || point.x() < 0 || point.y() < 0 || point.x() >= grid.width() || point.y() >= grid.height())
        return false;
    const auto pixels = [](qreal size) { return static_cast<std::uint32_t>(std::ceil(size)); };
    auto encoded = m_terminal->kernel->encodeMouse({ .action = action, .button = button, .modifiers = modifiers,
        .x = static_cast<float>(point.x()), .y = static_cast<float>(point.y()), .screenWidth = pixels(grid.width()),
        .screenHeight = pixels(grid.height()), .cellWidth = pixels(cell.width()), .cellHeight = pixels(cell.height()),
        .anyButtonPressed = anyButtonPressed });
    if (!encoded)
        refuse(encoded.error());
    else if (!encoded->isEmpty())
        enqueueInput(std::move(*encoded));
    else
        return false;
    return true;
}

std::optional<QPoint> TerminalView::cellAt(const QPointF& position, bool clamped) const
{
    const auto cell = terminalCellSize();
    if (!m_frame || cell.isEmpty())
        return std::nullopt;
    const auto point = gridPoint(position);
    const QPoint at(static_cast<int>(std::floor(point.x() / cell.width())), static_cast<int>(std::floor(point.y() / cell.height())));
    const QPoint inside(std::clamp(at.x(), 0, m_frame->columns - 1), std::clamp(at.y(), 0, m_frame->rows - 1));
    return clamped || (contains(position) && inside == at) ? std::optional(inside) : std::nullopt;
}

std::optional<QString> TerminalView::linkAt(const QPoint& cell) const
{
    const auto column = static_cast<std::uint16_t>(cell.x());
    const auto row = static_cast<std::uint16_t>(cell.y());
    if (m_frame->cell(column, row)->hyperlink) {
        auto link = m_terminal->kernel->linkAt(m_frame->viewportRevision, column, row);
        if (!link)
            return std::nullopt;
        if (!link->isEmpty())
            return *link;
    }
    return terminalTextLinkAt(*m_frame, column, row);
}

/// A program that takes the mouse gets a click with Control, unless Shift says that it is the person's.
bool TerminalView::opensLinks(Qt::KeyboardModifiers modifiers) const
{
    if (m_frame && m_frame->mouseTracking) {
        if (m_frame->mouseShiftCapture || !modifiers.testFlag(Qt::ShiftModifier))
            return false;
        modifiers.setFlag(Qt::ShiftModifier, false);
    }
    return m_canSendInput && modifiers == Qt::ControlModifier;
}

void TerminalView::openLink(const QString& link)
{
    const auto decision = decideLink(link, m_otherComputer);
    switch (decision.action) {
    case LinkDecision::Action::Open:
        if (!QDesktopServices::openUrl(decision.url))
            emit operationError(tr("Kodosi could not open the link."));
        break;
    case LinkDecision::Action::Ask:
        emit linkQuestionRequested(decision.url, decision.shown);
        break;
    case LinkDecision::Action::Refuse:
        emit linkRefused(decision.shown, decision.reason);
        break;
    }
}

void TerminalView::updatePointer(Qt::KeyboardModifiers modifiers)
{
    if (!m_hoverPosition)
        return;
    const auto cell = opensLinks(modifiers) ? cellAt(*m_hoverPosition) : std::nullopt;
    if (cell && linkAt(*cell))
        setCursor(Qt::PointingHandCursor);
    else
        showTerminalPointer();
}

void TerminalView::showTerminalPointer()
{
    if (!m_frame)
        unsetCursor();
    else
        setCursor(m_frame->programPointer.value_or(m_frame->mouseTracking && m_canSendInput ? Qt::ArrowCursor : Qt::IBeamCursor));
}

}
