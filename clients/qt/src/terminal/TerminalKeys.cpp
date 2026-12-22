#include "terminal/TerminalKeys.hpp"

#include <ghostty/vt.h>

#include <QHash>
#include <QKeyEvent>

namespace kodosi {

std::optional<TerminalKey> terminalKey(const QKeyEvent& event)
{
    static const QHash<int, TerminalKey> keys {
        {Qt::Key_ParenRight, {GHOSTTY_KEY_DIGIT_0, '0'}}, {Qt::Key_Exclam, {GHOSTTY_KEY_DIGIT_1, '1'}},
        {Qt::Key_At, {GHOSTTY_KEY_DIGIT_2, '2'}}, {Qt::Key_NumberSign, {GHOSTTY_KEY_DIGIT_3, '3'}},
        {Qt::Key_Dollar, {GHOSTTY_KEY_DIGIT_4, '4'}}, {Qt::Key_Percent, {GHOSTTY_KEY_DIGIT_5, '5'}},
        {Qt::Key_AsciiCircum, {GHOSTTY_KEY_DIGIT_6, '6'}}, {Qt::Key_Ampersand, {GHOSTTY_KEY_DIGIT_7, '7'}},
        {Qt::Key_Asterisk, {GHOSTTY_KEY_DIGIT_8, '8'}}, {Qt::Key_ParenLeft, {GHOSTTY_KEY_DIGIT_9, '9'}},
        {Qt::Key_QuoteLeft, {GHOSTTY_KEY_BACKQUOTE, '`'}}, {Qt::Key_AsciiTilde, {GHOSTTY_KEY_BACKQUOTE, '`'}},
        {Qt::Key_Backslash, {GHOSTTY_KEY_BACKSLASH, '\\'}}, {Qt::Key_Bar, {GHOSTTY_KEY_BACKSLASH, '\\'}},
        {Qt::Key_BracketLeft, {GHOSTTY_KEY_BRACKET_LEFT, '['}}, {Qt::Key_BraceLeft, {GHOSTTY_KEY_BRACKET_LEFT, '['}},
        {Qt::Key_BracketRight, {GHOSTTY_KEY_BRACKET_RIGHT, ']'}}, {Qt::Key_BraceRight, {GHOSTTY_KEY_BRACKET_RIGHT, ']'}},
        {Qt::Key_Comma, {GHOSTTY_KEY_COMMA, ','}}, {Qt::Key_Less, {GHOSTTY_KEY_COMMA, ','}},
        {Qt::Key_Equal, {GHOSTTY_KEY_EQUAL, '='}}, {Qt::Key_Plus, {GHOSTTY_KEY_EQUAL, '='}},
        {Qt::Key_Minus, {GHOSTTY_KEY_MINUS, '-'}}, {Qt::Key_Underscore, {GHOSTTY_KEY_MINUS, '-'}},
        {Qt::Key_Period, {GHOSTTY_KEY_PERIOD, '.'}}, {Qt::Key_Greater, {GHOSTTY_KEY_PERIOD, '.'}},
        {Qt::Key_Apostrophe, {GHOSTTY_KEY_QUOTE, '\''}}, {Qt::Key_QuoteDbl, {GHOSTTY_KEY_QUOTE, '\''}},
        {Qt::Key_Semicolon, {GHOSTTY_KEY_SEMICOLON, ';'}}, {Qt::Key_Colon, {GHOSTTY_KEY_SEMICOLON, ';'}},
        {Qt::Key_Slash, {GHOSTTY_KEY_SLASH, '/'}}, {Qt::Key_Question, {GHOSTTY_KEY_SLASH, '/'}},
        {Qt::Key_Space, {GHOSTTY_KEY_SPACE, ' '}},
        {Qt::Key_Return, {GHOSTTY_KEY_ENTER}}, {Qt::Key_Enter, {GHOSTTY_KEY_ENTER}},
        {Qt::Key_Backspace, {GHOSTTY_KEY_BACKSPACE}}, {Qt::Key_Escape, {GHOSTTY_KEY_ESCAPE}},
        {Qt::Key_Tab, {GHOSTTY_KEY_TAB}}, {Qt::Key_Backtab, {GHOSTTY_KEY_TAB}},
        {Qt::Key_Insert, {GHOSTTY_KEY_INSERT}}, {Qt::Key_Delete, {GHOSTTY_KEY_DELETE}},
        {Qt::Key_Home, {GHOSTTY_KEY_HOME}}, {Qt::Key_End, {GHOSTTY_KEY_END}},
        {Qt::Key_PageUp, {GHOSTTY_KEY_PAGE_UP}}, {Qt::Key_PageDown, {GHOSTTY_KEY_PAGE_DOWN}},
        {Qt::Key_Up, {GHOSTTY_KEY_ARROW_UP}}, {Qt::Key_Down, {GHOSTTY_KEY_ARROW_DOWN}},
        {Qt::Key_Left, {GHOSTTY_KEY_ARROW_LEFT}}, {Qt::Key_Right, {GHOSTTY_KEY_ARROW_RIGHT}},
    };
    static const QHash<int, GhosttyKey> keypad {
        {Qt::Key_Plus, GHOSTTY_KEY_NUMPAD_ADD}, {Qt::Key_Minus, GHOSTTY_KEY_NUMPAD_SUBTRACT},
        {Qt::Key_Asterisk, GHOSTTY_KEY_NUMPAD_MULTIPLY}, {Qt::Key_Slash, GHOSTTY_KEY_NUMPAD_DIVIDE},
        {Qt::Key_Period, GHOSTTY_KEY_NUMPAD_DECIMAL}, {Qt::Key_Comma, GHOSTTY_KEY_NUMPAD_DECIMAL},
        {Qt::Key_Enter, GHOSTTY_KEY_NUMPAD_ENTER}, {Qt::Key_Return, GHOSTTY_KEY_NUMPAD_ENTER},
        {Qt::Key_Equal, GHOSTTY_KEY_NUMPAD_EQUAL},
    };
    const auto key = event.key();
    const auto onKeypad = event.modifiers().testFlag(Qt::KeypadModifier);
    const auto letter = [](const char first, const int place) { return static_cast<std::uint32_t>(first + place); };
    if (key >= Qt::Key_A && key <= Qt::Key_Z) {
        return TerminalKey {GHOSTTY_KEY_A + (key - Qt::Key_A), letter('a', key - Qt::Key_A)};
    }
    if (key >= Qt::Key_0 && key <= Qt::Key_9) {
        const auto digit = key - Qt::Key_0;
        return TerminalKey {(onKeypad ? GHOSTTY_KEY_NUMPAD_0 : GHOSTTY_KEY_DIGIT_0) + digit, letter('0', digit)};
    }
    if (key >= Qt::Key_F1 && key <= Qt::Key_F12) {
        return TerminalKey {GHOSTTY_KEY_F1 + (key - Qt::Key_F1)};
    }
    auto known = keys.constFind(key);
    if (known == keys.cend()) {
        return std::nullopt;
    }
    return TerminalKey {onKeypad ? keypad.value(key, static_cast<GhosttyKey>(known->name)) : known->name, known->character};
}

}
