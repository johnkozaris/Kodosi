#pragma once

#include "runtime/RuntimeBridge.hpp"
#include "terminal/TerminalRasterizer.hpp"
#include "terminal/TerminalSessionRegistry.hpp"

#include <QClipboard>
#include <QDropEvent>
#include <QFont>
#include <QJsonObject>
#include <QMimeData>
#include <QKeySequence>
#include <QList>
#include <QPoint>
#include <QQuickItem>
#include <QSet>
#include <QStringList>
#include <QTimer>
#include <QUrl>
#include <QVariant>

#include <atomic>
#include <cstdint>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <utility>
#include <variant>

namespace kodosi {

namespace detail {

class TerminalFrameMailbox final {
public:
    struct EnqueueResult {
        bool accepted = false;
        bool queueDrain = false;
    };

    void reset(std::uint64_t incarnation);
    [[nodiscard]] EnqueueResult enqueue(
        std::uint64_t incarnation,
        GhosttyTerminalKernel::Frame frame);
    [[nodiscard]] GhosttyTerminalKernel::Frame take(std::uint64_t incarnation);
    [[nodiscard]] bool markOutput(std::uint64_t incarnation);
    [[nodiscard]] bool takeOutput(std::uint64_t incarnation);

private:
    std::mutex m_mutex;
    GhosttyTerminalKernel::Frame m_pendingFrame;
    std::uint64_t m_incarnation = 0;
    std::uint64_t m_highestDisplayRevision = 0;
    bool m_drainQueued = false;
    bool m_outputPending = false;
};

}

class TerminalView : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(QString fontFamily READ fontFamily WRITE setFontFamily NOTIFY fontFamilyChanged FINAL)
    Q_PROPERTY(int fontPixelSize READ fontPixelSize WRITE setFontPixelSize NOTIFY fontPixelSizeChanged FINAL)
    Q_PROPERTY(double lineHeight READ lineHeight WRITE setLineHeight NOTIFY lineHeightChanged FINAL)
    Q_PROPERTY(int cursorStyle READ cursorStyle WRITE setCursorStyle NOTIFY cursorStyleChanged FINAL)
    Q_PROPERTY(bool cursorBlink READ cursorBlink WRITE setCursorBlink NOTIFY cursorBlinkChanged FINAL)
    Q_PROPERTY(int scrollbackLines READ scrollbackLines WRITE setScrollbackLines NOTIFY scrollbackLinesChanged FINAL)
    Q_PROPERTY(bool dark READ dark WRITE setDark NOTIFY darkChanged FINAL)
    Q_PROPERTY(bool terminalReady READ terminalReady NOTIFY terminalReadyChanged FINAL)
    Q_PROPERTY(bool hasSelection READ hasSelection NOTIFY frameChanged FINAL)
    Q_PROPERTY(bool asksBeforeClipboardRead MEMBER m_asksBeforeClipboardRead NOTIFY asksBeforeClipboardReadChanged FINAL)
    Q_PROPERTY(QString otherComputer MEMBER m_otherComputer NOTIFY otherComputerChanged FINAL)

public:
    explicit TerminalView(QQuickItem* parent = nullptr);
    ~TerminalView() override;

    [[nodiscard]] QString fontFamily() const;
    [[nodiscard]] int fontPixelSize() const noexcept;
    [[nodiscard]] double lineHeight() const noexcept { return m_lineHeight; }
    [[nodiscard]] QSizeF terminalCellSize() const;
    static void setAppKeys(const QList<QKeySequence>& keys);
    [[nodiscard]] static QJsonObject startSize(
        QSizeF view, const QString& fontFamily, int fontPixelSize, double lineHeight, qreal devicePixelRatio);
    [[nodiscard]] int cursorStyle() const noexcept;
    [[nodiscard]] bool cursorBlink() const noexcept { return m_cursorBlink; }
    [[nodiscard]] int scrollbackLines() const noexcept { return m_scrollbackLines; }
    [[nodiscard]] bool dark() const noexcept { return m_look == TerminalLook::Dark; }
    [[nodiscard]] qreal viewportScale() const;
    [[nodiscard]] QSizeF gridSize() const;
    [[nodiscard]] bool terminalReady() const noexcept { return m_frame != nullptr; }
    [[nodiscard]] bool readOnly() const noexcept { return !m_canSendInput; }
    [[nodiscard]] bool hasSelection() const;
    [[nodiscard]] QString accessibleText() const;
    [[nodiscard]] int accessibleCursorPosition() const;
    [[nodiscard]] std::pair<int, int> accessibleSelection() const;
    [[nodiscard]] QRect accessibleCharacterRect(int offset) const;
    [[nodiscard]] int accessibleOffsetAt(const QPoint& globalPoint) const;
    void setFontFamily(const QString& family);
    void setFontPixelSize(int size);
    void setLineHeight(double lineHeight);
    void setCursorStyle(int style);
    void setCursorBlink(bool enabled);
    void setScrollbackLines(int lines);
    void setDark(bool dark);
    void setCanSendInput(bool canSendInput);

    [[nodiscard]] bool attach(
        TerminalSessionRegistry& registry,
        TerminalCommandDispatcher& runtime,
        TerminalSubscription subscription,
        QString expectedRuntimeIncarnationId,
        std::uint64_t surfaceGeneration = 1);
    void detach();
    Q_INVOKABLE [[nodiscard]] bool copySelectionToClipboard();
    Q_INVOKABLE void pasteFromClipboard();
    Q_INVOKABLE void answerClipboardRead(bool allowed);
    Q_INVOKABLE void copyText(const QString& text);

signals:
    void fontFamilyChanged();
    void fontPixelSizeChanged();
    void lineHeightChanged();
    void cursorStyleChanged();
    void cursorBlinkChanged();
    void scrollbackLinesChanged();
    void darkChanged();
    void terminalReadyChanged();
    void asksBeforeClipboardReadChanged();
    void otherComputerChanged();
    void frameChanged();
    void focused();
    void terminalError(QString message);
    void operationError(QString message);
    void contextMenuRequested(qreal x, qreal y);
    void connectionCompleted(bool connected, std::int32_t result);
    void terminalClosed(QString reason);
    void clipboardReadRequested();
    void linkQuestionRequested(QUrl link, QString target);
    void linkRefused(QString target, QString reason);
    void picturePasted(QString path);
    void filesPasted(QStringList paths);

protected:
    bool event(QEvent* event) override;
    QSGNode* updatePaintNode(
        QSGNode* oldNode,
        UpdatePaintNodeData* updateData) override;
    void geometryChange(const QRectF& newGeometry, const QRectF& oldGeometry) override;
    void itemChange(ItemChange change, const ItemChangeData& value) override;
    void keyPressEvent(QKeyEvent* event) override;
    void keyReleaseEvent(QKeyEvent* event) override;
    void inputMethodEvent(QInputMethodEvent* event) override;
    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;
    void focusInEvent(QFocusEvent* event) override;
    void focusOutEvent(QFocusEvent* event) override;
    void mousePressEvent(QMouseEvent* event) override;
    void mouseMoveEvent(QMouseEvent* event) override;
    void mouseReleaseEvent(QMouseEvent* event) override;
    void mouseDoubleClickEvent(QMouseEvent* event) override;
    void hoverMoveEvent(QHoverEvent* event) override;
    void hoverLeaveEvent(QHoverEvent* event) override;
    void wheelEvent(QWheelEvent* event) override;
    void dragEnterEvent(QDragEnterEvent* event) override;
    void dragMoveEvent(QDragMoveEvent* event) override;
    void dropEvent(QDropEvent* event) override;

private:
    enum class CellHitTest {
        Strict,
        ClampToViewport,
    };

    struct ViewGrid {
        std::uint16_t columns;
        std::uint16_t rows;
        std::uint32_t cellWidthPixels;
        std::uint32_t cellHeightPixels;
        bool operator==(const ViewGrid&) const = default;
    };
    struct Resize {
        ViewGrid grid;
        QString requestId;
    };

    [[nodiscard]] static ViewGrid gridOfView(QSizeF view, QSizeF cell, qreal devicePixelRatio);
    [[nodiscard]] QRectF cellRect(int column, int row, int width = 1) const;
    [[nodiscard]] QPointF gridPoint(const QPointF& point) const;
    [[nodiscard]] qreal devicePixelRatio() const;
    QFont m_font;
    qreal m_lineHeight = 1.1;
    TerminalCursorStyle m_cursorStyle = TerminalCursorStyle::Block;
    bool m_cursorBlink = false;
    int m_scrollbackLines = 10'000;
    TerminalLook m_look = TerminalLook::Dark;
    TerminalRasterizer::Palette m_palette = TerminalRasterizer::palette(TerminalLook::Dark);
    QTimer m_cursorBlinkTimer;
    QTimer m_historyCompressionTimer;
    QTimer m_refreshTimer;
    QMetaObject::Connection m_windowVisibilityConnection;
    bool m_cursorPhaseVisible = true;
    GhosttyTerminalKernel::Frame m_frame;
    GhosttyTerminalKernel::Frame m_renderedFrame;
    TerminalSessionRegistry* m_registry = nullptr;
    TerminalCommandDispatcher* m_runtime = nullptr;
    std::shared_ptr<GhosttyTerminalKernel> m_kernel;
    TerminalSubscription m_subscription;
    QString m_expectedRuntimeIncarnationId;
    qreal m_renderedDevicePixelRatio = 0.0;
    qreal m_renderedViewportScale = 0.0;
    QFont m_renderedFont;
    TerminalRasterizer::Options m_renderedOptions;
    QImage m_renderedImage;
    QString m_preedit;
    QChar m_highSurrogate;
    std::uint64_t m_surfaceGeneration = 0;
    bool m_resizeQueued = false;
    std::optional<Resize> m_resize;
    QString m_pendingFocusRequestId;
    bool m_focusClaimed = false;
    bool m_focusMovedHere = false;
    bool m_focusReturning = false;
    std::optional<bool> m_focusRetry;
    bool m_resizeRetryQueued = false;
    bool m_desiredFocus = false;
    bool m_canSendInput = false;
    bool m_asksBeforeClipboardRead = true;
    QString m_otherComputer;
    std::deque<QByteArray> m_inputQueue;
    std::deque<QString> m_pictures;
    void pastePicture(const QMimeData& mime);
    [[nodiscard]] bool takesFiles(const QDropEvent& event) const;
    qsizetype m_queuedInputBytes = 0;
    bool m_inputRetryQueued = false;
    std::size_t m_inputBackoffStep = 0;
    std::atomic<std::uint64_t> m_attachmentEpoch {0};
    detail::TerminalFrameMailbox m_frameMailbox;
    struct Closed {
        QString reason;
    };
    using GuiEvent = std::variant<GhosttyTerminalKernel::Failure, std::int32_t,
        TerminalFocusOutcome, TerminalResizeOutcome, TerminalClipboardOperations, Closed>;
    std::mutex m_guiEventMutex;
    std::deque<GuiEvent> m_guiEvents;
    std::optional<TerminalClipboardOperation> m_clipboardRead;
    bool m_guiDrainQueued = false;
    bool m_guiOverflow = false;
    std::uint64_t m_inputGeneration = 0;
    bool m_selecting = false;
    quint64 m_pressedAt = 0;
    Qt::MouseButton m_reportedMouseButton = Qt::NoButton;
    /// The keys that the app took. The program does not hear that they were let go.
    QSet<int> m_takenKeys;
    std::optional<QString> m_pressedLink;
    std::optional<QPointF> m_hoverPosition;
    int m_wheelAngleRemainder = 0;
    qreal m_wheelPixelRemainder = 0.0;

    void enqueueFrame(std::uint64_t epoch, GhosttyTerminalKernel::Frame frame);
    void enqueueOutput(std::uint64_t epoch);
    void enqueueGuiEvent(std::uint64_t epoch, GuiEvent event);
    void drainGuiEvents(std::uint64_t epoch);
    [[nodiscard]] bool interactionAvailable() const;
    [[nodiscard]] bool takesInput() const { return m_canSendInput && terminalReady() && interactionAvailable(); }
    void watchWindow(QQuickWindow* window);
    void synchronizeInteraction();
    void clearPendingInput();
    /// Drops what is being composed here. A composition in another box stays.
    void dropComposition();
    /// Runs the work, unless the view shows another terminal by then.
    void later(int milliseconds, std::function<void()> work);
    void drainFrame(std::uint64_t epoch);
    void presentFrame(GhosttyTerminalKernel::Frame frame);
    /// Shows the frame that the kernel made for this view, or says that the terminal cannot go on. A click on a
    /// frame that is gone is neither.
    bool show(GhosttyTerminalKernel::Result made);
    void presentFailure(const GhosttyTerminalKernel::Failure& failure);
    void refuse(const GhosttyTerminalKernel::Failure& failure);
    [[nodiscard]] TerminalSurfaceIdentity surfaceIdentity() const;
    void sendText(const QString& text);
    [[nodiscard]] auto clipboardTarget();
    void pasteClipboard(QClipboard::Mode mode = QClipboard::Clipboard);
    void applyClipboard(const TerminalClipboardOperations& operations);
    [[nodiscard]] bool sendKey(QKeyEvent* event, TerminalKeyAction action);
    [[nodiscard]] bool roomForInput(qsizetype bytes);
    [[nodiscard]] bool enqueueInput(QByteArray bytes);
    static constexpr int inputBackoffMilliseconds[] {4, 8, 16, 32, 64};
    void drainInputQueue();
    void drainInputQueueLater(int milliseconds);
    void sendFocus(bool focused, bool returning = false);
    void dispatchFocus(bool focused);
    void retryFocus(bool focused);
    [[nodiscard]] bool blurWaits() const { return m_focusRetry == false; }
    void handleFocusOutcome(TerminalFocusOutcome outcome);
    void handleResizeOutcome(TerminalResizeOutcome outcome);
    void scheduleResize();
    void dispatchResize();
    [[nodiscard]] std::optional<QPoint> terminalCellAt(
        const QPointF& position,
        CellHitTest hitTest = CellHitTest::Strict) const;
    [[nodiscard]] std::optional<QString> linkAtCell(const QPoint& cell);
    [[nodiscard]] bool opensLinks(Qt::KeyboardModifiers modifiers) const;
    void activateLink(const QString& link);
    void updateHoverLink(const QPointF& position, Qt::KeyboardModifiers modifiers);
    void refreshHoverLink(const QKeyEvent* event);
    void showTerminalPointer();
    [[nodiscard]] int wheelRows(QWheelEvent* event);
    [[nodiscard]] TerminalSelectionPointer selectionPointer(const QPoint& cell, const QPointF& position) const;
    void pressSelection(const QMouseEvent* event, const QPoint& cell);
    void dragSelection(const QPointF& position, Qt::KeyboardModifiers modifiers);
    [[nodiscard]] bool copySelection(QClipboard::Mode mode = QClipboard::Clipboard);
    [[nodiscard]] bool sendMouseEvent(
        TerminalMouseAction action,
        TerminalMouseButton button,
        const QPointF& position,
        Qt::KeyboardModifiers modifiers,
        bool anyButtonPressed);
    [[nodiscard]] TerminalKernelSettings kernelSettings() const;
    void configureAttachedKernel();
    void updateBlinkTimer();
    [[nodiscard]] bool blinkEligible() const;
    void invalidateMetrics();
    void forgetRaster();
};

}
