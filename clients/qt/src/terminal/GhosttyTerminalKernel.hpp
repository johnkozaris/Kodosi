#pragma once

#include "runtime/RuntimeBridge.hpp"
#include "terminal/TerminalFrame.hpp"
#include "terminal/TerminalKeys.hpp"
#include "terminal/TerminalSettings.hpp"

#include <QByteArray>
#include <QString>

#include <expected>
#include <memory>
#include <optional>
#include <utility>
#include <vector>

namespace kodosi {

/// The actions and buttons have Ghostty's numbers.
enum class TerminalKeyAction {
    Release,
    Press,
    Repeat,
};

struct TerminalScroll {
    enum class By {
        Rows,
        Prompts,
        ToTop,
        ToBottom,
    };

    By by;
    int count = 0;
};

struct TerminalSelectionPointer {
    std::uint16_t column = 0;
    std::uint16_t row = 0;
    double x = 0;
    double y = 0;
};

struct TerminalSelectionPress {
    TerminalSelectionPointer pointer;
    std::uint64_t timeNs = 0;
    std::uint64_t repeatIntervalNs = 0;
    double repeatDistance = 0;
    bool output = false;
};

struct TerminalSelectionDrag {
    TerminalSelectionPointer pointer;
    std::uint32_t cellWidth = 0;
    std::uint32_t screenHeight = 0;
    bool rectangle = false;
};

struct TerminalKeyEvent {
    TerminalKey key;
    TerminalKeyAction action;
    QString text;
    Qt::KeyboardModifiers modifiers;
};

enum class TerminalMouseAction {
    Press,
    Release,
    Motion,
};

enum class TerminalMouseButton {
    None,
    Left,
    Right,
    Middle,
    WheelUp,
    WheelDown,
};

struct TerminalMouseEvent {
    TerminalMouseAction action;
    TerminalMouseButton button;
    Qt::KeyboardModifiers modifiers;
    float x = 0;
    float y = 0;
    std::uint32_t screenWidth = 0;
    std::uint32_t screenHeight = 0;
    std::uint32_t cellWidth = 0;
    std::uint32_t cellHeight = 0;
    bool anyButtonPressed = false;
};

struct TerminalClipboardOperation {
    bool selection = false;
    std::optional<QString> write;
    QByteArray answerPrefix;
    QByteArray answerTerminator;
};

using TerminalClipboardOperations = std::vector<TerminalClipboardOperation>;

void appendClipboardOperation(
    TerminalClipboardOperations& operations,
    TerminalClipboardOperation operation);

class GhosttyTerminalKernel final {
public:
    struct Failure {
        enum class Code {
            MissingCheckpoint,
            StaleFrame,
            SequenceMismatch,
            ResourceLimit,
            GhosttyRejected,
        };

        Code code;
        QString message;
    };

    using Frame = std::shared_ptr<const TerminalFrame>;
    using Result = std::expected<Frame, Failure>;

    explicit GhosttyTerminalKernel(TerminalKernelSettings settings = {});
    ~GhosttyTerminalKernel();

    GhosttyTerminalKernel(const GhosttyTerminalKernel&) = delete;
    GhosttyTerminalKernel& operator=(const GhosttyTerminalKernel&) = delete;
    GhosttyTerminalKernel(GhosttyTerminalKernel&&) = delete;
    GhosttyTerminalKernel& operator=(GhosttyTerminalKernel&&) = delete;

    [[nodiscard]] Result installCheckpoint(const TerminalCheckpoint& checkpoint);
    /// Answers whether there is something new to show.
    [[nodiscard]] std::expected<bool, Failure> writeData(const TerminalData& data);
    [[nodiscard]] Result latestFrame();
    [[nodiscard]] TerminalClipboardOperations takeClipboardOperations();
    [[nodiscard]] Result applyResize(
        std::uint64_t atSequence,
        std::uint16_t rows,
        std::uint16_t columns,
        std::uint32_t cellWidth,
        std::uint32_t cellHeight);
    [[nodiscard]] std::expected<QByteArray, Failure> encodeKey(TerminalKeyEvent event);
    [[nodiscard]] std::expected<QByteArray, Failure> encodePaste(QByteArray text);
    [[nodiscard]] std::expected<QByteArray, Failure> encodeMouse(TerminalMouseEvent event);
    [[nodiscard]] Result scroll(TerminalScroll scroll);
    [[nodiscard]] std::expected<QString, Failure> linkAt(
        std::uint64_t viewportRevision,
        std::uint16_t column,
        std::uint16_t row);
    [[nodiscard]] Result pressSelection(std::uint64_t viewportRevision, const TerminalSelectionPress& press);
    [[nodiscard]] Result dragSelection(std::uint64_t viewportRevision, const TerminalSelectionDrag& drag);
    void releaseSelection();
    [[nodiscard]] Result clearSelection();
    [[nodiscard]] Result refreshFrame();
    [[nodiscard]] std::expected<QString, Failure> selectedText();
    /// The frame is empty before the first checkpoint.
    [[nodiscard]] Result configure(const TerminalKernelSettings& settings);
    [[nodiscard]] std::optional<std::uint64_t> nextSequence() const;
    /// Answers whether there is more to compress.
    [[nodiscard]] bool compressHistory();

private:
    class Impl;
    std::unique_ptr<Impl> m_impl;
};

}
