#pragma once

#include "presentation/TerminalSettings.hpp"
#include "terminal/TerminalRasterizer.hpp"
#include "terminal/TerminalSessionRegistry.hpp"

#include <QClipboard>
#include <QFont>
#include <QImage>
#include <QJsonObject>
#include <QKeySequence>
#include <QList>
#include <QPoint>
#include <QQuickItem>
#include <QSet>
#include <QStringList>
#include <QTimer>
#include <QUrl>

#include <cstdint>
#include <deque>
#include <memory>
#include <optional>
#include <utility>

class QMimeData;

namespace kodosi {

/// Shows a terminal, and gives it what the person types.
class TerminalView : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(kodosi::TerminalSettings settings MEMBER m_settings WRITE setSettings NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool dark READ dark WRITE setDark NOTIFY darkChanged FINAL)
    Q_PROPERTY(bool terminalReady READ terminalReady NOTIFY terminalReadyChanged FINAL)
    Q_PROPERTY(bool canType READ canType NOTIFY canTypeChanged FINAL)
    Q_PROPERTY(bool hasSelection READ hasSelection NOTIFY frameChanged FINAL)
    Q_PROPERTY(bool asksBeforeClipboardRead MEMBER m_asksBeforeClipboardRead NOTIFY asksBeforeClipboardReadChanged FINAL)
    Q_PROPERTY(QString otherComputer MEMBER m_otherComputer NOTIFY otherComputerChanged FINAL)

public:
    explicit TerminalView(QQuickItem* parent = nullptr);
    ~TerminalView() override;

    /// The size that a terminal gets when it starts in a view this large.
    [[nodiscard]] static QJsonObject startSize(QSizeF view, const TerminalSettings& settings, qreal devicePixelRatio);
    /// The keys that a terminal leaves to the app.
    static void setAppKeys(const QList<QKeySequence>& keys);

    void setSettings(const TerminalSettings& settings);
    [[nodiscard]] bool dark() const { return m_look == TerminalLook::Dark; }
    void setDark(bool dark);
    [[nodiscard]] bool canType() const { return m_canType; }
    void setCanType(bool canType);
    [[nodiscard]] bool terminalReady() const { return m_frame != nullptr; }
    [[nodiscard]] QSizeF terminalCellSize() const;
    /// How much smaller the terminal is drawn, because another view gave it more cells than fit here.
    [[nodiscard]] qreal viewportScale() const;

    [[nodiscard]] bool attach(TerminalSessionRegistry& registry, TerminalChannel& runtime, const TerminalSubscription& subscription,
        const QString& incarnationId, std::uint64_t surfaceGeneration = 1);
    void detach();

    [[nodiscard]] bool hasSelection() const;
    Q_INVOKABLE void copySelectionToClipboard() { copySelection(QClipboard::Clipboard); }
    Q_INVOKABLE void pasteFromClipboard() { paste(QClipboard::Clipboard); }
    Q_INVOKABLE void answerClipboardRead(bool allowed);
    Q_INVOKABLE void copyText(const QString& text);

    [[nodiscard]] QString accessibleText() const;
    [[nodiscard]] int accessibleCursorPosition() const;
    [[nodiscard]] std::pair<int, int> accessibleSelection() const;
    [[nodiscard]] QRect accessibleCharacterRect(int offset) const;
    [[nodiscard]] int accessibleOffsetAt(const QPoint& globalPoint) const;

signals:
    void settingsChanged();
    void darkChanged();
    void terminalReadyChanged();
    void canTypeChanged();
    void asksBeforeClipboardReadChanged();
    void otherComputerChanged();
    void frameChanged();
    void focused();
    void terminalError(const QString& message);
    void operationError(const QString& message);
    void contextMenuRequested(qreal x, qreal y);
    void connectionCompleted(bool connected, std::int32_t result);
    void terminalClosed(const QString& reason);
    void clipboardReadRequested();
    void linkQuestionRequested(const QUrl& link, const QString& target);
    void linkRefused(const QString& target, const QString& reason);
    void picturePasted(const QString& path);
    void filesPasted(const QStringList& paths);

protected:
    bool event(QEvent* event) override;
    QSGNode* updatePaintNode(QSGNode* oldNode, UpdatePaintNodeData* updateData) override;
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
    struct ViewGrid {
        std::uint16_t columns;
        std::uint16_t rows;
        std::uint32_t cellWidthPixels;
        std::uint32_t cellHeightPixels;
        bool operator==(const ViewGrid&) const = default;
    };
    /// The terminal that the view shows, and what its runtime was told. All of it goes when the view lets the terminal go.
    struct Attachment {
        TerminalSessionRegistry& registry;
        TerminalChannel& runtime;
        TerminalSurfaceIdentity surface;
        QString incarnationId;
        std::shared_ptr<GhosttyTerminalKernel> kernel = nullptr;
        TerminalInbox inbox = {};

        bool focused = false;
        bool returning = false;
        QString focusRequest = {};
        std::optional<ViewGrid> grid = {};
        QString sizeRequest = {};
        std::deque<QByteArray> input = {};
        qsizetype inputBytes = 0;
        bool inputWaits = false;
    };

    std::shared_ptr<Attachment> m_terminal;
    GhosttyTerminalKernel::Frame m_frame;
    bool m_canType = false;
    bool m_asksBeforeClipboardRead = true;
    QString m_otherComputer;

    TerminalSettings m_settings;
    QFont m_font;
    TerminalLook m_look = TerminalLook::Dark;
    TerminalRasterizer::Palette m_palette = TerminalRasterizer::palette(TerminalLook::Dark);
    bool m_cursorPhaseVisible = true;
    GhosttyTerminalKernel::Frame m_renderedFrame;
    qreal m_renderedDevicePixelRatio = 0;
    qreal m_renderedViewportScale = 0;
    QFont m_renderedFont;
    TerminalRasterizer::Options m_renderedOptions;
    QImage m_renderedImage;

    QTimer m_cursorBlinkTimer;
    QTimer m_historyCompressionTimer;
    QTimer m_refreshTimer;
    /// Tells the runtime what it does not know yet: at the end of this turn, or later when its queue was full.
    QTimer m_catchUp;
    int m_busyWait = 0;
    QMetaObject::Connection m_windowVisibilityConnection;

    /// The person moved the keyboard here, and the runtime does not know it yet.
    bool m_focusMovedHere = false;
    /// The keys that the app took. The program does not hear that they were let go.
    QSet<int> m_takenKeys;
    QChar m_highSurrogate;
    QString m_preedit;
    /// Grows when what was typed or pasted for the terminal has no place any more.
    std::uint64_t m_inputGeneration = 0;
    std::deque<QString> m_pictures;
    std::optional<TerminalClipboardOperation> m_clipboardRead;
    bool m_selecting = false;
    quint64 m_pressedAt = 0;
    Qt::MouseButton m_reportedMouseButton = Qt::NoButton;
    std::optional<QString> m_pressedLink;
    std::optional<QPointF> m_hoverPosition;
    qreal m_wheelRest = 0;

    [[nodiscard]] static ViewGrid gridOfView(QSizeF view, QSizeF cell, qreal devicePixelRatio);
    [[nodiscard]] QSizeF gridSize() const;
    [[nodiscard]] QRectF cellRect(int column, int row, int width = 1) const;
    [[nodiscard]] QPointF gridPoint(const QPointF& point) const;
    [[nodiscard]] qreal devicePixelRatio() const;
    [[nodiscard]] bool onScreen() const;
    [[nodiscard]] bool interactionAvailable() const;
    [[nodiscard]] bool takesInput() const { return m_canType && m_terminal && m_frame && interactionAvailable(); }

    void takeEvents();
    void present(GhosttyTerminalKernel::Frame frame);
    /// Shows the frame that the kernel made for this view, or says that the terminal cannot go on. A click on a
    /// frame that is gone is neither.
    bool show(const GhosttyTerminalKernel::Result& made);
    void fail(const GhosttyTerminalKernel::Failure& failure);
    void refuse(const GhosttyTerminalKernel::Failure& failure);
    void announce(const QString& textBefore, bool readyChanged);
    void configureKernel();
    [[nodiscard]] TerminalKernelSettings kernelSettings() const;
    void invalidateMetrics();
    void forgetRaster();
    [[nodiscard]] bool blinks() const;
    void updateBlinkTimer();

    void followWindow(QQuickWindow* window);
    void synchronizeInteraction();
    /// What the person began here ends: typed input, a drag, a composition.
    void endInteraction();
    /// Drops what is being composed here. A composition in another box stays.
    void dropComposition();

    void catchUpLater();
    void tellFocus(bool returning = false);
    void sendFocus(Attachment& terminal, bool focused);
    void tellSize();
    void sendInput();
    void notTaken(const Refusal& refusal);

    bool pressKey(QKeyEvent& event);
    [[nodiscard]] bool sendKey(const QKeyEvent& event, TerminalKeyAction action);
    [[nodiscard]] bool roomForInput(qsizetype bytes);
    bool enqueueInput(QByteArray bytes);
    void clearInput();
    [[nodiscard]] auto inputTarget();
    bool copySelection(QClipboard::Mode mode);
    void paste(QClipboard::Mode mode);
    void pastePicture(const QMimeData& mime);
    [[nodiscard]] bool takesFiles(const QDropEvent& event) const;
    void applyClipboard(const TerminalClipboardOperations& operations);

    bool pressMouse(const QMouseEvent& event);
    bool moveMouse(const QMouseEvent& event);
    bool releaseMouse(const QMouseEvent& event);
    [[nodiscard]] bool reportMouse(TerminalMouseAction action, TerminalMouseButton button, const QPointF& position,
        Qt::KeyboardModifiers modifiers, bool anyButtonPressed);
    [[nodiscard]] std::optional<QPoint> cellAt(const QPointF& position, bool clamped = false) const;
    [[nodiscard]] TerminalSelectionPointer selectionPointer(const QPoint& cell, const QPointF& position) const;
    void dragSelection(const QPointF& position, Qt::KeyboardModifiers modifiers);
    [[nodiscard]] int wheelRows(const QWheelEvent& event);
    [[nodiscard]] std::optional<QString> linkAt(const QPoint& cell) const;
    [[nodiscard]] bool opensLinks(Qt::KeyboardModifiers modifiers) const;
    void openLink(const QString& link);
    void updatePointer(Qt::KeyboardModifiers modifiers);
    void showTerminalPointer();
};

}
