#include "canvas/ViewerKeys.hpp"

#include <algorithm>
#include <array>

using namespace Qt::StringLiterals;

namespace kodosi {

int viewerModifiers(int modifiers)
{
    return (modifiers & Qt::AltModifier ? 1 : 0) | (modifiers & Qt::ControlModifier ? 2 : 0)
        | (modifiers & Qt::MetaModifier ? 4 : 0) | (modifiers & Qt::ShiftModifier ? 8 : 0);
}

std::optional<ViewerKey> viewerKey(int key)
{
    if (key >= Qt::Key_A && key <= Qt::Key_Z)
        return ViewerKey { u"Key"_s + QChar(u'A' + (key - Qt::Key_A)), {} };
    if (key >= Qt::Key_0 && key <= Qt::Key_9)
        return ViewerKey { u"Digit"_s + QChar(u'0' + (key - Qt::Key_0)), {} };
    if (key >= Qt::Key_F1 && key <= Qt::Key_F12) {
        const auto name = u"F%1"_s.arg(key - Qt::Key_F1 + 1);
        return ViewerKey { name, name };
    }
    struct Entry {
        int key;
        const char16_t* code;
        const char16_t* named;
    };
    static constexpr std::array entries {
        Entry { Qt::Key_Exclam, u"Digit1", nullptr }, Entry { Qt::Key_At, u"Digit2", nullptr },
        Entry { Qt::Key_NumberSign, u"Digit3", nullptr }, Entry { Qt::Key_Dollar, u"Digit4", nullptr },
        Entry { Qt::Key_Percent, u"Digit5", nullptr }, Entry { Qt::Key_AsciiCircum, u"Digit6", nullptr },
        Entry { Qt::Key_Ampersand, u"Digit7", nullptr }, Entry { Qt::Key_Asterisk, u"Digit8", nullptr },
        Entry { Qt::Key_ParenLeft, u"Digit9", nullptr }, Entry { Qt::Key_ParenRight, u"Digit0", nullptr },
        Entry { Qt::Key_Minus, u"Minus", nullptr }, Entry { Qt::Key_Underscore, u"Minus", nullptr },
        Entry { Qt::Key_Equal, u"Equal", nullptr }, Entry { Qt::Key_Plus, u"Equal", nullptr },
        Entry { Qt::Key_BracketLeft, u"BracketLeft", nullptr }, Entry { Qt::Key_BraceLeft, u"BracketLeft", nullptr },
        Entry { Qt::Key_BracketRight, u"BracketRight", nullptr },
        Entry { Qt::Key_BraceRight, u"BracketRight", nullptr }, Entry { Qt::Key_Backslash, u"Backslash", nullptr },
        Entry { Qt::Key_Bar, u"Backslash", nullptr }, Entry { Qt::Key_Semicolon, u"Semicolon", nullptr },
        Entry { Qt::Key_Colon, u"Semicolon", nullptr }, Entry { Qt::Key_Apostrophe, u"Quote", nullptr },
        Entry { Qt::Key_QuoteDbl, u"Quote", nullptr }, Entry { Qt::Key_QuoteLeft, u"Backquote", nullptr },
        Entry { Qt::Key_AsciiTilde, u"Backquote", nullptr }, Entry { Qt::Key_Comma, u"Comma", nullptr },
        Entry { Qt::Key_Less, u"Comma", nullptr }, Entry { Qt::Key_Period, u"Period", nullptr },
        Entry { Qt::Key_Greater, u"Period", nullptr }, Entry { Qt::Key_Slash, u"Slash", nullptr },
        Entry { Qt::Key_Question, u"Slash", nullptr }, Entry { Qt::Key_Return, u"Enter", u"Enter" },
        Entry { Qt::Key_Enter, u"NumpadEnter", u"Enter" }, Entry { Qt::Key_Escape, u"Escape", u"Escape" },
        Entry { Qt::Key_Backspace, u"Backspace", u"Backspace" }, Entry { Qt::Key_Tab, u"Tab", u"Tab" },
        Entry { Qt::Key_Backtab, u"Tab", u"Tab" }, Entry { Qt::Key_Space, u"Space", u" " },
        Entry { Qt::Key_Insert, u"Insert", u"Insert" }, Entry { Qt::Key_Delete, u"Delete", u"Delete" },
        Entry { Qt::Key_Home, u"Home", u"Home" }, Entry { Qt::Key_End, u"End", u"End" },
        Entry { Qt::Key_PageUp, u"PageUp", u"PageUp" }, Entry { Qt::Key_PageDown, u"PageDown", u"PageDown" },
        Entry { Qt::Key_Left, u"ArrowLeft", u"ArrowLeft" }, Entry { Qt::Key_Up, u"ArrowUp", u"ArrowUp" },
        Entry { Qt::Key_Right, u"ArrowRight", u"ArrowRight" }, Entry { Qt::Key_Down, u"ArrowDown", u"ArrowDown" },
    };
    const auto found = std::ranges::find(entries, key, &Entry::key);
    if (found == entries.end())
        return std::nullopt;
    return ViewerKey { QString::fromUtf16(found->code), found->named ? QString::fromUtf16(found->named) : QString {} };
}

}
