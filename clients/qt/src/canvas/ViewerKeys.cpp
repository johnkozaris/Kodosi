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
        return ViewerKey { u"Key"_s + QChar(u'A' + (key - Qt::Key_A)), {}, 65 + key - Qt::Key_A };
    if (key >= Qt::Key_0 && key <= Qt::Key_9)
        return ViewerKey { u"Digit"_s + QChar(u'0' + (key - Qt::Key_0)), {}, 48 + key - Qt::Key_0 };
    if (key >= Qt::Key_F1 && key <= Qt::Key_F12) {
        const auto name = u"F%1"_s.arg(key - Qt::Key_F1 + 1);
        return ViewerKey { name, name, 112 + key - Qt::Key_F1 };
    }
    struct Entry {
        int key;
        const char16_t* code;
        const char16_t* named;
        int windows;
    };
    static constexpr std::array entries {
        Entry { Qt::Key_Exclam, u"Digit1", nullptr, 49 }, Entry { Qt::Key_At, u"Digit2", nullptr, 50 },
        Entry { Qt::Key_NumberSign, u"Digit3", nullptr, 51 }, Entry { Qt::Key_Dollar, u"Digit4", nullptr, 52 },
        Entry { Qt::Key_Percent, u"Digit5", nullptr, 53 }, Entry { Qt::Key_AsciiCircum, u"Digit6", nullptr, 54 },
        Entry { Qt::Key_Ampersand, u"Digit7", nullptr, 55 }, Entry { Qt::Key_Asterisk, u"Digit8", nullptr, 56 },
        Entry { Qt::Key_ParenLeft, u"Digit9", nullptr, 57 }, Entry { Qt::Key_ParenRight, u"Digit0", nullptr, 48 },
        Entry { Qt::Key_Minus, u"Minus", nullptr, 189 }, Entry { Qt::Key_Underscore, u"Minus", nullptr, 189 },
        Entry { Qt::Key_Equal, u"Equal", nullptr, 187 }, Entry { Qt::Key_Plus, u"Equal", nullptr, 187 },
        Entry { Qt::Key_BracketLeft, u"BracketLeft", nullptr, 219 }, Entry { Qt::Key_BraceLeft, u"BracketLeft", nullptr, 219 },
        Entry { Qt::Key_BracketRight, u"BracketRight", nullptr, 221 },
        Entry { Qt::Key_BraceRight, u"BracketRight", nullptr, 221 }, Entry { Qt::Key_Backslash, u"Backslash", nullptr, 220 },
        Entry { Qt::Key_Bar, u"Backslash", nullptr, 220 }, Entry { Qt::Key_Semicolon, u"Semicolon", nullptr, 186 },
        Entry { Qt::Key_Colon, u"Semicolon", nullptr, 186 }, Entry { Qt::Key_Apostrophe, u"Quote", nullptr, 222 },
        Entry { Qt::Key_QuoteDbl, u"Quote", nullptr, 222 }, Entry { Qt::Key_QuoteLeft, u"Backquote", nullptr, 192 },
        Entry { Qt::Key_AsciiTilde, u"Backquote", nullptr, 192 }, Entry { Qt::Key_Comma, u"Comma", nullptr, 188 },
        Entry { Qt::Key_Less, u"Comma", nullptr, 188 }, Entry { Qt::Key_Period, u"Period", nullptr, 190 },
        Entry { Qt::Key_Greater, u"Period", nullptr, 190 }, Entry { Qt::Key_Slash, u"Slash", nullptr, 191 },
        Entry { Qt::Key_Question, u"Slash", nullptr, 191 }, Entry { Qt::Key_Return, u"Enter", u"Enter", 13 },
        Entry { Qt::Key_Enter, u"NumpadEnter", u"Enter", 13 }, Entry { Qt::Key_Escape, u"Escape", u"Escape", 27 },
        Entry { Qt::Key_Backspace, u"Backspace", u"Backspace", 8 }, Entry { Qt::Key_Tab, u"Tab", u"Tab", 9 },
        Entry { Qt::Key_Backtab, u"Tab", u"Tab", 9 }, Entry { Qt::Key_Space, u"Space", u" ", 32 },
        Entry { Qt::Key_Insert, u"Insert", u"Insert", 45 }, Entry { Qt::Key_Delete, u"Delete", u"Delete", 46 },
        Entry { Qt::Key_Home, u"Home", u"Home", 36 }, Entry { Qt::Key_End, u"End", u"End", 35 },
        Entry { Qt::Key_PageUp, u"PageUp", u"PageUp", 33 }, Entry { Qt::Key_PageDown, u"PageDown", u"PageDown", 34 },
        Entry { Qt::Key_Left, u"ArrowLeft", u"ArrowLeft", 37 }, Entry { Qt::Key_Up, u"ArrowUp", u"ArrowUp", 38 },
        Entry { Qt::Key_Right, u"ArrowRight", u"ArrowRight", 39 }, Entry { Qt::Key_Down, u"ArrowDown", u"ArrowDown", 40 },
    };
    const auto found = std::ranges::find(entries, key, &Entry::key);
    if (found == entries.end())
        return std::nullopt;
    return ViewerKey { QString::fromUtf16(found->code), found->named ? QString::fromUtf16(found->named) : QString {},
        found->windows };
}

}
