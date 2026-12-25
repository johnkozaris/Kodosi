#include "terminal/TerminalFeed.hpp"

#include <QJsonDocument>
#include <QJsonObject>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

TerminalFeed::TerminalFeed(const TerminalKernelSettings& settings, std::function<void()> wake)
    : kernel(settings)
    , m_wake(std::move(wake))
{
}

TerminalFeed::News TerminalFeed::take(bool withFrame)
{
    const std::scoped_lock lock(m_mutex);
    m_woken = false;
    auto taken = std::exchange(m_news, {});
    if (!withFrame) {
        m_news.output = std::exchange(taken.output, false);
        m_news.frame = std::exchange(taken.frame, {});
    }
    return taken;
}

void TerminalFeed::leave()
{
    const std::scoped_lock lock(m_mutex);
    m_wake = nullptr;
}

void TerminalFeed::wake()
{
    if (m_wake && !std::exchange(m_woken, true))
        m_wake();
}

bool TerminalFeed::show(GhosttyTerminalKernel::Result made)
{
    const std::scoped_lock lock(m_mutex);
    if (made)
        m_news.frame = std::move(*made);
    else
        m_news.failure = std::move(made.error().message);
    wake();
    return made.has_value();
}

bool TerminalFeed::restore(const Checkpoint& checkpoint) noexcept
{
    return show(kernel.installCheckpoint(checkpoint));
}

void TerminalFeed::data(QByteArrayView bytes) noexcept
{
    auto written = kernel.writeData(bytes);
    auto clipboard = kernel.takeClipboardOperations();
    if (!written) {
        show(std::unexpected(std::move(written.error())));
        return;
    }
    const std::scoped_lock lock(m_mutex);
    // A view that is out of sight leaves the output here, and more of it does not wake the view again.
    const bool firstOutput = *written && !std::exchange(m_news.output, true);
    for (auto& operation : clipboard)
        appendClipboardOperation(m_news.clipboard, std::move(operation));
    if (firstOutput || !clipboard.empty())
        wake();
}

void TerminalFeed::control(QByteArrayView json) noexcept
{
    const auto fields = QJsonDocument::fromJson(json.toByteArray()).object();
    const auto type = fields["type"_L1].toString();
    if (type == "term.resize"_L1) {
        const auto number = [&fields](QLatin1StringView name) { return fields[name].toInteger(); };
        show(kernel.applyResize(static_cast<std::uint16_t>(number("rows"_L1)), static_cast<std::uint16_t>(number("cols"_L1)),
            static_cast<std::uint32_t>(number("cellWidthPixels"_L1)), static_cast<std::uint32_t>(number("cellHeightPixels"_L1))));
        return;
    }
    const std::scoped_lock lock(m_mutex);
    if (type == "term.resizeRejected"_L1)
        m_news.refusedSize = fields["requestId"_L1].toString();
    else if (type == "term.closed"_L1)
        m_news.closed = fields["reason"_L1].toString();
    else
        return;
    wake();
}

void TerminalFeed::connected(std::int32_t result) noexcept
{
    const std::scoped_lock lock(m_mutex);
    m_news.connected = result;
    wake();
}

}
