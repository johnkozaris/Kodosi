#include "presentation/ShortcutsModel.hpp"

#include <QKeyEvent>
#include <QHash>
#include <QtGui/private/qkeymapper_p.h>

#include <algorithm>
#include <array>
#include <ranges>
#include <utility>

namespace kodosi {
namespace {

enum Group { Session, Moving, App };

struct Action {
    QString id;
    Group group = Session;
    const char* title = nullptr;
    QStringList keys;
    /// Works from every window of Kodosi and brings the main one forward.
    bool everywhere = false;
    /// Keys that run it too, where no terminal has the keyboard. Settings does not list them.
    QStringList also = {};
};

const auto numbered = QStringLiteral("numberedTerminal");

const QList<Action>& actions()
{
    using namespace Qt::StringLiterals;
    static const QList<Action> list {
        { u"newTerminal"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "New session"), { u"Ctrl+Shift+N"_s }, true },
        { u"sameAgent"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Same agent"), { u"Ctrl+Shift+T"_s }, true },
        { u"quickTerminal"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Quick terminal"),
            { u"Ctrl+Shift+O"_s, u"Ctrl+Shift+E"_s }, true },
        { u"resume"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Resume a conversation"), { u"Ctrl+Shift+R"_s }, true },
        { u"close"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Close session"), { u"Ctrl+Shift+W"_s } },
        { u"minimize"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Minimize"), { u"Ctrl+Shift+M"_s } },
        { u"zoom"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Zoom"), { u"Ctrl+Shift+Return"_s } },
        { u"details"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Details"), { u"Ctrl+Shift+I"_s } },
        { u"share"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Share"), { u"Ctrl+Shift+S"_s } },
        { u"findInChat"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Find in chat"), { u"Ctrl+Shift+F"_s } },
        { u"face"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Chat or terminal"), { u"Ctrl+Alt+C"_s } },
        { u"canvas"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Show or hide the canvas"), { u"Ctrl+Alt+B"_s } },
        { u"canvasFiles"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Files on the canvas"), {} },
        { u"canvasBrowser"_s, Session, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Browser on the canvas"), {} },
        { u"previousTerminal"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Previous session"),
            { u"Ctrl+Shift+["_s, u"Ctrl+Shift+Left"_s, u"Ctrl+PgUp"_s, u"Ctrl+Shift+Tab"_s } },
        { u"nextTerminal"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Next session"),
            { u"Ctrl+Shift+]"_s, u"Ctrl+Shift+Right"_s, u"Ctrl+PgDown"_s, u"Ctrl+Tab"_s } },
        { u"leftTerminal"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Session on the left"), { u"Ctrl+Alt+Left"_s } },
        { u"rightTerminal"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Session on the right"), { u"Ctrl+Alt+Right"_s } },
        { u"upTerminal"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Session above"), { u"Ctrl+Alt+Up"_s } },
        { u"downTerminal"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Session below"), { u"Ctrl+Alt+Down"_s } },
        { numbered, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Session 1 to 9"), { u"Alt+1"_s } },
        { u"layout"_s, Moving, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Single or grid view"), { u"Ctrl+Alt+G"_s } },
        { u"goTo"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Go to"), { u"Ctrl+Shift+K"_s }, true, { u"Ctrl+K"_s } },
        { u"newProject"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "New project"), {} },
        { u"sidebar"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Show or hide the sidebar"), { u"Ctrl+Shift+B"_s } },
        { u"dosi"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Dosi"), { u"Ctrl+Shift+J"_s } },
        { u"stopDosi"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Stop Dosi"), { u"Ctrl+Shift+."_s } },
        { u"notes"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Notes"), { u"Ctrl+Shift+P"_s } },
        { u"machines"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Machines"), {} },
        { u"friends"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Friends"), {} },
        { u"settings"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Settings"), { u"Ctrl+Shift+,"_s }, true, { u"Ctrl+,"_s } },
        { u"fullScreen"_s, App, QT_TRANSLATE_NOOP("kodosi::ShortcutsModel", "Full screen"), { u"Ctrl+Shift+F11"_s } },
    };
    return list;
}

const Action* find(const QString& id)
{
    const auto found = std::ranges::find(actions(), id, &Action::id);
    return found == actions().end() ? nullptr : &*found;
}

QString settingsKey(const QString& action)
{
    return QStringLiteral("shortcuts/") + action;
}

QString nativeText(const QString& sequence)
{
    return QKeySequence(sequence).toString(QKeySequence::NativeText);
}

}

struct ShortcutsModel::Table {
    QVariantMap keys;
    QHash<QString, const Action*> owners;
    std::array<QStringList, 9> numberedKeys;
    QHash<QString, QString> ranges;

    void assign(const Action& action, const QStringList& chords)
    {
        keys.insert(action.id, chords);
        if (action.id != numbered) {
            for (const auto& chord : chords)
                owners.insert(chord, &action);
        }
    }

    // One explicit shortcut takes just its own digit out of the range.
    void expand(const QString& key)
    {
        const auto* group = find(numbered);
        QStringList spans;
        int previous = 0;
        for (int digit = 1; digit <= 9; ++digit) {
            const auto number = QString::number(digit);
            const auto chord = key.chopped(1) + number;
            if (owners.contains(chord))
                continue;
            numberedKeys[digit - 1].append(chord);
            owners.insert(chord, group);
            if (previous && digit == previous + 1)
                spans.last() = spans.last().first(1) + QChar(u'–') + number;
            else
                spans.append(number);
            previous = digit;
        }
        ranges.insert(key, nativeText(key).chopped(1) + (spans.isEmpty() ? QStringLiteral("—") : spans.join(u',')));
    }
};

ShortcutsModel::ShortcutsModel(std::unique_ptr<QSettings> settings, QObject* parent)
    : QObject(parent)
    , m_settings(std::move(settings))
{
}

bool ShortcutsModel::isDigit(const QString& sequence)
{
    const auto chord = QKeySequence::fromString(sequence, QKeySequence::PortableText);
    return chord.count() == 1 && chord[0].key() >= Qt::Key_0 && chord[0].key() <= Qt::Key_9;
}

void ShortcutsModel::store(const QString& action, const QStringList& keys)
{
    const auto* known = find(action);
    if (known != nullptr && known->keys == keys)
        m_settings->remove(settingsKey(action));
    else
        m_settings->setValue(settingsKey(action), keys);
}

ShortcutsModel::Table ShortcutsModel::resolved() const
{
    Table table;
    for (const auto& action : actions()) {
        const auto key = settingsKey(action.id);
        if (!m_settings->contains(key))
            continue;
        auto chords = m_settings->value(key).toStringList();
        if (action.id == numbered)
            chords.removeIf([](const QString& sequence) { return !isDigit(sequence); });
        table.assign(action, chords);
    }
    for (const auto& action : actions()) {
        if (table.keys.contains(action.id))
            continue;
        auto defaults = action.keys;
        if (action.id != numbered)
            defaults.removeIf([&](const QString& key) { return table.owners.contains(key); });
        table.assign(action, defaults);
    }
    for (const auto& key : table.keys.value(numbered).toStringList())
        table.expand(key);
    return table;
}

QVariantMap ShortcutsModel::titles() const
{
    QVariantMap map;
    for (const auto& action : actions())
        map.insert(action.id, tr(action.title));
    return map;
}

QVariantMap ShortcutsModel::keys() const
{
    return resolved().keys;
}

QVariantMap ShortcutsModel::hints() const
{
    const auto table = resolved();
    QVariantMap map;
    for (const auto& action : actions()) {
        const auto first = table.keys.value(action.id).toStringList().value(0);
        map.insert(action.id, action.id == numbered ? table.ranges.value(first) : nativeText(first));
    }
    return map;
}

QVariantList ShortcutsModel::rows() const
{
    const auto table = resolved();
    QVariantList rows;
    for (const auto& action : actions()) {
        QVariantList keys;
        for (const auto& key : table.keys.value(action.id).toStringList()) {
            const auto label = action.id == numbered ? table.ranges.value(key) : nativeText(key);
            keys.append(QVariantMap { { QStringLiteral("sequence"), key }, { QStringLiteral("label"), label } });
        }
        rows.append(QVariantMap { { QStringLiteral("action"), action.id }, { QStringLiteral("group"), int { action.group } },
            { QStringLiteral("title"), tr(action.title) }, { QStringLiteral("keys"), keys } });
    }
    return rows;
}

QVariantList ShortcutsModel::bindings() const
{
    const auto table = resolved();
    QVariantList list;
    for (const auto& action : actions()) {
        const auto add = [&](int number, const QStringList& sequences) {
            list.append(QVariantMap { { QStringLiteral("action"), action.id }, { QStringLiteral("number"), number },
                { QStringLiteral("sequences"), sequences }, { QStringLiteral("everywhere"), action.everywhere },
                { QStringLiteral("repeats"), action.group == Moving } });
        };
        if (action.id == numbered) {
            for (int digit = 1; digit <= 9; ++digit)
                add(digit, table.numberedKeys[digit - 1]);
            continue;
        }
        auto sequences = table.keys.value(action.id).toStringList();
        for (const auto& key : action.also) {
            if (!table.owners.contains(key))
                sequences.append(key);
        }
        add(0, sequences);
    }
    return list;
}

bool ShortcutsModel::changed() const
{
    return std::ranges::any_of(actions(), [this](const Action& action) { return m_settings->contains(settingsKey(action.id)); });
}

QList<QKeySequence> ShortcutsModel::taken() const
{
    QList<QKeySequence> taken;
    for (const auto& key : resolved().owners.keys())
        taken.append(QKeySequence(key));
    return taken;
}

QString ShortcutsModel::bind(const QString& action, const QString& sequence, const QString& old)
{
    if (find(action) == nullptr || sequence.isEmpty() || (action == numbered && !isDigit(sequence)))
        return {};
    const auto chord = action == numbered ? sequence.chopped(1) + QLatin1Char('1') : sequence;
    const auto table = resolved();
    const auto* previous = action == numbered ? nullptr : table.owners.value(chord);
    if (previous && previous->id != action && previous->id != numbered) {
        auto remaining = table.keys.value(previous->id).toStringList();
        remaining.removeAll(chord);
        store(previous->id, remaining);
    }
    auto keys = table.keys.value(action).toStringList();
    if (const auto at = keys.indexOf(old); !old.isEmpty() && at >= 0)
        keys[at] = chord;
    else
        keys.append(chord);
    keys.removeDuplicates();
    store(action, keys);
    emit keysChanged();
    return previous && previous->id != action ? tr(previous->title) : QString {};
}

void ShortcutsModel::remove(const QString& action, const QString& sequence)
{
    auto keys = this->keys().value(action).toStringList();
    if (keys.removeAll(sequence) > 0) {
        store(action, keys);
        emit keysChanged();
    }
}

void ShortcutsModel::reset()
{
    for (const auto& action : actions())
        m_settings->remove(settingsKey(action.id));
    emit keysChanged();
}

QString ShortcutsModel::sequence(const QKeyEvent& event)
{
    return sequence(event.keyCombination(), QKeyMapper::possibleKeys(&event));
}

QString ShortcutsModel::sequence(const QKeyCombination pressed, const QList<QKeyCombination>& possible)
{
    switch (pressed.key()) {
    case Qt::Key_Control:
    case Qt::Key_Shift:
    case Qt::Key_Alt:
    case Qt::Key_AltGr:
    case Qt::Key_Meta:
    case Qt::Key_Super_L:
    case Qt::Key_Super_R:
    case Qt::Key_unknown:
        return {};
    default:
        break;
    }
    const auto flags = pressed.keyboardModifiers()
        & (Qt::ControlModifier | Qt::AltModifier | Qt::ShiftModifier | Qt::MetaModifier);
    const auto function = pressed.key() >= Qt::Key_F1 && pressed.key() <= Qt::Key_F35;
    if (!function && (flags & ~Qt::KeyboardModifiers(Qt::ShiftModifier)) == Qt::NoModifier)
        return {};
    const auto key = possible.isEmpty() ? pressed.key() : possible.first().key();
    return QKeySequence(QKeyCombination(flags, key)).toString(QKeySequence::PortableText);
}

}
