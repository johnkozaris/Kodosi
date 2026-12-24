#include "terminal/TerminalLink.hpp"

#include "presentation/Link.hpp"
#include "terminal/TerminalFrame.hpp"

#include <QRegularExpression>
#include <QStringView>
#include <QUrl>

using namespace Qt::StringLiterals;

namespace kodosi {

std::optional<QString> terminalTextLinkAt(
    const TerminalFrame& frame,
    const std::uint16_t column,
    const std::uint16_t row)
{
    if (column >= frame.columns || row >= frame.lines.size()) {
        return std::nullopt;
    }
    std::size_t first = row;
    while (first > 0 && frame.lines[first - 1]->wrapped) {
        --first;
    }
    std::size_t last = row;
    while (last + 1 < frame.lines.size() && frame.lines[last]->wrapped) {
        ++last;
    }
    QString text;
    qsizetype target = -1;
    for (auto y = first; y <= last; ++y) {
        const auto& cells = frame.lines[y]->cells;
        for (std::size_t x = 0; x < cells.size(); ++x) {
            const bool spacer = cells[x].width == 0;
            if (y == row && x == column) {
                target = spacer ? text.size() - 1 : text.size();
            }
            if (!spacer) {
                text += cells[x].grapheme.isEmpty() ? u" "_s : cells[x].grapheme;
            }
        }
    }
    static const QRegularExpression address(
        uR"(https?://[^\s<>"'`{}|\\^\x{2500}-\x{259F}]+)"_s,
        QRegularExpression::CaseInsensitiveOption);
    for (auto matches = address.globalMatch(text); matches.hasNext();) {
        const auto match = matches.next();
        const auto start = match.capturedStart();
        auto end = match.capturedEnd();
        const auto unbalanced = [&](const QChar open, const QChar close) {
            const auto span = QStringView(text).sliced(start, end - start);
            return span.count(close) > span.count(open);
        };
        while (end > start) {
            const auto ending = text.at(end - 1);
            if (QStringView(u".,;:!?").contains(ending)
                || (ending == u')' && unbalanced(u'(', u')'))
                || (ending == u']' && unbalanced(u'[', u']'))) {
                --end;
            } else {
                break;
            }
        }
        if (target < start || target >= end) {
            continue;
        }
        auto value = text.sliced(start, end - start);
        const QUrl url(value, QUrl::StrictMode);
        if (value.size() > maximumLinkCharacters || !url.isValid() || url.host().isEmpty()) {
            return std::nullopt;
        }
        return value;
    }
    return std::nullopt;
}

}
