#include "canvas/StreamVideo.hpp"
#include "canvas/ViewerKeys.hpp"
#include "presentation/canvas/CanvasDocuments.hpp"

#include <QClipboard>
#include <QGuiApplication>
#include <QMimeData>
#include <QQuickWindow>

#include <algorithm>
#include <cmath>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qint64 againWithin = 450;
constexpr qreal againNear = 5;
constexpr int mostClicks = 3;
constexpr qsizetype mostTyped = 16 * 1024;
constexpr qsizetype mostClipboardBytes = 1024 * 1024;
}

QJsonObject StreamVideo::sizeMessage() const
{
    const auto scale = QQuickItem::window() ? QQuickItem::window()->devicePixelRatio() : 1.0;
    return { { u"width"_s, qRound(width()) }, { u"height"_s, qRound(height()) },
        { u"scale"_s, scale } };
}

void StreamVideo::input(const QJsonObject& event)
{
    const auto kind = event.value(u"kind"_s).toString();
    const auto action = event.value(u"action"_s).toString();
    const bool releases = (kind == "key"_L1 && action == "up"_L1)
        || (m_holding && kind == "mouse"_L1 && action == "release"_L1);
    if (!takesInput() && !(releases && (!windowOnly() || m_authorized > 0)))
        return;
    if (windowOnly() && !m_generation && kind == "mouse"_L1 && action == "move"_L1 && !m_holding)
        return;
    const bool motion = kind == "mouse"_L1 && (action == "move"_L1 || action == "wheel"_L1);
    if (windowOnly())
        post({ { u"type"_s, u"windowInput"_s }, { u"input"_s, event },
                 { u"generation"_s, m_authorized } }, motion);
    else
        post({ { u"type"_s, u"input"_s }, { u"input"_s, event } }, motion);
    if (kind == "cancelInput"_L1) {
        m_holding = false;
    } else if (kind == "mouse"_L1) {
        if (action == "move"_L1 && event.value(u"button"_s).toString() == "none"_L1)
            return;
        if (action == "press"_L1)
            m_holding = true;
        else if (action == "release"_L1)
            m_holding = false;
    }
    sendSize();
}

void StreamVideo::sendSize()
{
    const auto size = sizeMessage();
    if (m_holding || size == m_sentSize)
        return;
    m_sentSize = size;
    post({ { u"type"_s, u"size"_s }, { u"size"_s, size } });
}

qreal StreamVideo::scaleOf(const QRectF& look) const
{
    return std::min(width() / look.width(), height() / look.height());
}

QPointF StreamVideo::viewPoint(QPointF point, const QRectF& look) const
{
    return QPointF(width() / 2, height() / 2) + (point - look.center()) * scaleOf(look);
}

std::optional<QPointF> StreamVideo::streamPoint(QPointF point, bool clamped) const
{
    const auto shown = look();
    if (shown.isEmpty() || size().isEmpty())
        return std::nullopt;
    const auto whole = contentSize();
    auto at = shown.center() + (point - QPointF(width() / 2, height() / 2)) / scaleOf(shown);
    if (clamped)
        at = { std::clamp(at.x(), 0.0, std::nextafter(whole.width(), 0.0)), std::clamp(at.y(), 0.0, std::nextafter(whole.height(), 0.0)) };
    if (at.x() < 0 || at.y() < 0 || at.x() >= whole.width() || at.y() >= whole.height())
        return std::nullopt;
    return at;
}

void StreamVideo::step(const QVariantMap& input)
{
    this->input(QJsonObject::fromVariantMap(input));
}

void StreamVideo::pointer(const QString& action, qreal x, qreal y, int buttons, int modifiers)
{
    const QPointF point(x, y);
    if (action == "press"_L1) {
        const auto away = point - m_press.at;
        const bool again = m_press.since.isValid() && m_press.since.elapsed() < againWithin
            && std::abs(away.x()) < againNear && std::abs(away.y()) < againNear;
        m_press.clicks = again ? std::min(m_press.clicks + 1, mostClicks) : 1;
        m_press.at = point;
        m_press.button = buttons;
        m_press.since.start();
    }
    const auto at = streamPoint(point, m_holding);
    if (!at)
        return;
    const auto name = buttons & Qt::LeftButton ? u"left"_s
        : buttons & Qt::RightButton            ? u"right"_s
        : buttons & Qt::MiddleButton           ? u"middle"_s
                                               : u"none"_s;
    input({ { u"kind"_s, u"mouse"_s }, { u"action"_s, action },
        { u"x"_s, at->x() }, { u"y"_s, at->y() }, { u"button"_s, name },
        { u"clicks"_s, action == "move"_L1 ? 0 : m_press.clicks },
        { u"modifiers"_s, viewerModifiers(modifiers) } });
}

void StreamVideo::letGo()
{
    const auto down = std::exchange(m_down, {});
    if (m_key == "browser"_L1) {
        input({ { u"kind"_s, u"cancelInput"_s } });
        return;
    }
    for (const auto& lift : down)
        input(lift);
    if (m_holding)
        pointer(u"release"_s, m_press.at.x(), m_press.at.y(), m_press.button, 0);
}

void StreamVideo::wheel(qreal x, qreal y, QPoint pixels, QPoint angle, int phase, int modifiers)
{
    const auto at = streamPoint(QPointF(x, y), false);
    if (!at)
        return;
    const bool notch = phase == Qt::NoScrollPhase && !angle.isNull();
    const auto delta = notch || pixels.isNull() ? angle * 100 / 120 : pixels;
    input({ { u"kind"_s, u"mouse"_s }, { u"action"_s, u"wheel"_s },
        { u"x"_s, at->x() }, { u"y"_s, at->y() }, { u"deltaX"_s, -delta.x() },
        { u"deltaY"_s, -delta.y() }, { u"modifiers"_s, viewerModifiers(modifiers) } });
}

bool StreamVideo::key(int key, const QString& text, int modifiers, bool down)
{
    const bool command = modifiers & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier);
    const auto printable = !text.isEmpty() && std::ranges::all_of(text, [](QChar character) { return character.isPrint(); });
    if (!viewerKey(key)) {
        if (down && printable && !command)
            type(text);
        return down && printable && !command;
    }
    QString typed = printable ? text : QString {};
    if (key >= Qt::Key_A && key <= Qt::Key_Z && !printable)
        typed = modifiers & Qt::ShiftModifier ? QChar(u'A' + (key - Qt::Key_A)) : QChar(u'a' + (key - Qt::Key_A));
    else if (key >= Qt::Key_0 && key <= Qt::Key_9 && !printable)
        typed = QChar(u'0' + (key - Qt::Key_0));
    press(key, typed, down, modifiers);
    return true;
}

void StreamVideo::press(int key, const QString& typed, bool down, int modifiers)
{
    const auto found = viewerKey(key);
    const bool command = modifiers & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier);
    QJsonObject event { { u"kind"_s, u"key"_s }, { u"action"_s, u"up"_s },
        { u"key"_s, found->named.isEmpty() ? typed : found->named }, { u"code"_s, found->code },
        { u"keyCode"_s, found->windows }, { u"modifiers"_s, 0 } };
    if (down)
        m_down.insert(key, event);
    else
        m_down.remove(key);
    event[u"modifiers"_s] = viewerModifiers(modifiers);
    if (down) {
        event[u"action"_s] = u"down"_s;
        if (found->code == "Space"_L1)
            event[u"text"_s] = u" "_s;
        else if (found->named == "Enter"_L1)
            event[u"text"_s] = u"\r"_s;
        else if (found->named.isEmpty() && !command && !typed.isEmpty())
            event[u"text"_s] = typed;
    }
    input(event);
}

void StreamVideo::type(const QString& text)
{
    if (!text.isEmpty() && text.size() <= mostTyped)
        input({ { u"kind"_s, u"text"_s }, { u"text"_s, text } });
}

std::optional<QString> StreamVideo::clipboardText()
{
    const auto ready = [this] {
        return !windowOnly() && watching() && takesInput() && m_documents;
    };
    if (!ready())
        return std::nullopt;
    // Reading another application's clipboard can run a nested event loop or renew the pipe.
    const QPointer<const StreamVideo> alive(this);
    const auto connection = m_documents->connection(m_pipe);
    if (connection.isEmpty())
        return std::nullopt;
    const auto* board = QGuiApplication::clipboard();
    const QPointer<const QMimeData> data(board->mimeData());
    const auto text = data ? data->text() : QString {};
    if (board->mimeData() != data || !alive || !ready() || connection != m_documents->connection(m_pipe)
        || text.contains(QChar::Null) || !text.isValidUtf16())
        return std::nullopt;
    if (text.size() > mostClipboardBytes || text.toUtf8().size() > mostClipboardBytes) {
        emit pasteTooLarge();
        return std::nullopt;
    }
    return text;
}
}
