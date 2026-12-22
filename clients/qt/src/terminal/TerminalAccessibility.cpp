#include "terminal/TerminalAccessibility.hpp"
#include "accessibility/AccessibilityScope.hpp"
#include "terminal/TerminalView.hpp"

#include <QAccessible>
#include <QAccessibleObject>
#include <QCoreApplication>
#include <QQuickWindow>

#include <algorithm>
#include <tuple>
#include <type_traits>
#include <utility>

namespace kodosi {
namespace {

/// The terminal as a text that a screen reader can go through.
class TerminalAccessible final : public QAccessibleObject, public QAccessibleTextInterface {
public:
    explicit TerminalAccessible(TerminalView* view)
        : QAccessibleObject(view)
    {
    }

    QAccessibleInterface* parent() const override
    {
        const auto* view = terminalView();
        if (!view)
            return nullptr;
        for (auto* parent = view->parentItem(); parent; parent = parent->parentItem()) {
            if (auto* accessible = QAccessible::queryAccessibleInterface(parent))
                return accessible;
        }
        return view->window() ? QAccessible::queryAccessibleInterface(view->window()) : nullptr;
    }
    QAccessibleInterface* child(int) const override { return nullptr; }
    int childCount() const override { return 0; }
    int indexOfChild(const QAccessibleInterface*) const override { return -1; }

    QString text(QAccessible::Text type) const override
    {
        switch (terminalView() ? type : QAccessible::UserText) {
        case QAccessible::Name:
            return QCoreApplication::translate("TerminalAccessible", "Terminal");
        case QAccessible::Value:
            return words();
        case QAccessible::Description:
            return QCoreApplication::translate("TerminalAccessible", "Live terminal");
        default:
            return {};
        }
    }
    QAccessible::Role role() const override { return QAccessible::Terminal; }
    QAccessible::State state() const override
    {
        QAccessible::State state;
        const auto* view = terminalView();
        const bool visible = view && view->isVisible() && view->opacity() > 0 && view->window() && view->window()->isVisible();
        state.invalid = !object();
        state.invisible = !visible;
        state.offscreen = !visible || !rect().intersects(view->window()->geometry());
        state.disabled = !view || !view->isEnabled() || !view->terminalReady();
        if (view) {
            state.focusable = true;
            state.focused = view->hasActiveFocus();
            state.active = view->hasActiveFocus();
            state.readOnly = view->readOnly();
            state.editable = !view->readOnly();
            state.multiLine = true;
            state.selectableText = true;
        }
        return state;
    }
    QRect rect() const override
    {
        const auto* view = terminalView();
        if (!view || !view->window())
            return {};
        const auto place = view->mapRectToScene(view->boundingRect());
        return { view->window()->mapToGlobal(place.topLeft().toPoint()), place.size().toSize() };
    }
    void* interface_cast(QAccessible::InterfaceType type) override
    {
        return type == QAccessible::TextInterface ? static_cast<QAccessibleTextInterface*>(this)
                                                  : QAccessibleObject::interface_cast(type);
    }

    void selection(int index, int* start, int* end) const override
    {
        std::tie(*start, *end) = index == 0 ? ask(&TerminalView::accessibleSelection, { -1, -1 }) : std::pair { -1, -1 };
    }
    int selectionCount() const override { return ask(&TerminalView::accessibleSelection, { -1, -1 }).first >= 0 ? 1 : 0; }
    void addSelection(int, int) override { }
    void removeSelection(int) override { }
    void setSelection(int, int, int) override { }
    int cursorPosition() const override { return ask(&TerminalView::accessibleCursorPosition, 0); }
    void setCursorPosition(int) override { }
    QString text(int start, int end) const override
    {
        const auto all = words();
        const auto from = std::clamp<qsizetype>(start, 0, all.size());
        return all.sliced(from, std::clamp<qsizetype>(end, from, all.size()) - from);
    }
    int characterCount() const override { return static_cast<int>(words().size()); }
    QRect characterRect(int offset) const override { return ask(&TerminalView::accessibleCharacterRect, {}, offset); }
    int offsetAtPoint(const QPoint& point) const override { return ask(&TerminalView::accessibleOffsetAt, -1, point); }
    void scrollToSubstring(int, int) override { }
    QString attributes(int offset, int* start, int* end) const override
    {
        *start = *end = std::clamp(offset, 0, characterCount());
        return {};
    }

private:
    /// Nothing when the terminal is gone or a dialog covers it.
    [[nodiscard]] TerminalView* terminalView() const
    {
        auto* view = qobject_cast<TerminalView*>(object());
        return view && !AccessibilityScope::isSuppressed(view) ? view : nullptr;
    }
    template <typename Answer, typename... Asked>
    [[nodiscard]] Answer ask(Answer (TerminalView::*question)(Asked...) const, std::type_identity_t<Answer> otherwise,
        std::type_identity_t<Asked>... asked) const
    {
        const auto* view = terminalView();
        return view ? (view->*question)(asked...) : otherwise;
    }
    [[nodiscard]] QString words() const { return ask(&TerminalView::accessibleText, {}); }
};

}

void installTerminalAccessibility()
{
    QAccessible::installFactory([](const QString&, QObject* object) -> QAccessibleInterface* {
        auto* view = qobject_cast<TerminalView*>(object);
        return view ? new TerminalAccessible(view) : nullptr;
    });
}

}
