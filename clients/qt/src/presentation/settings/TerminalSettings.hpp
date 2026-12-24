#pragma once

#include <QMetaType>
#include <QString>

#include <algorithm>

namespace kodosi {

/// How the person wants every terminal to look, and how many lines it keeps.
struct TerminalSettings {
    Q_GADGET
    Q_PROPERTY(QString fontFamily MEMBER fontFamily FINAL)
    Q_PROPERTY(int fontSize MEMBER fontSize FINAL)
    Q_PROPERTY(double lineHeight MEMBER lineHeight FINAL)
    Q_PROPERTY(int cursor MEMBER cursor FINAL)
    Q_PROPERTY(bool blink MEMBER blink FINAL)
    Q_PROPERTY(int scrollback MEMBER scrollback FINAL)

public:
    QString fontFamily = QStringLiteral("monospace");
    int fontSize = 13;
    double lineHeight = 1;
    /// A block, a bar or a line below.
    int cursor = 0;
    bool blink = false;
    int scrollback = 10'000;

    bool operator==(const TerminalSettings&) const = default;

    /// The same within what a terminal can show.
    [[nodiscard]] TerminalSettings bounded() const
    {
        auto bounded = *this;
        bounded.fontSize = std::clamp(fontSize, 8, 32);
        bounded.lineHeight = lineHeight >= 0.8 ? std::min(lineHeight, 2.0) : 0.8;
        bounded.cursor = std::clamp(cursor, 0, 2);
        bounded.scrollback = std::clamp(scrollback, 100, 100'000);
        return bounded;
    }
};

}
