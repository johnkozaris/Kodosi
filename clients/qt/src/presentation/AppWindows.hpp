#pragma once

#include "presentation/WindowPlace.hpp"

#include <QHash>
#include <QObject>
#include <QPointer>
#include <QSize>

#include <optional>

class QSettings;
class QWindow;
Q_MOC_INCLUDE("QWindow")

namespace kodosi {

/// The windows of the app, and what of them the person has before them.
class AppWindows final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool modalOpen READ modalOpen NOTIFY modalOpenChanged FINAL)
    Q_PROPERTY(bool notesOnTop READ notesOnTop WRITE setNotesOnTop NOTIFY notesOnTopChanged FINAL)

public:
    explicit AppWindows(QSettings& settings);

    [[nodiscard]] QWindow* main() const;
    void attachMain(QWindow* window, std::optional<QSize> size);
    void attachNotes(QWindow* window);
    [[nodiscard]] bool notesOnTop() const { return m_notesOnTop; }
    void setNotesOnTop(bool value);

    /// The person looks at the main window.
    [[nodiscard]] bool watching() const;
    /// The person can see the main window.
    [[nodiscard]] bool onScreen() const;
    /// Minimizes a window or gives it the full screen, or ends that. It stays maximized, unlike with
    /// `showMinimized`, `showNormal` or `show`.
    Q_INVOKABLE static void setState(QWindow* window, Qt::WindowState state, bool on);
    Q_INVOKABLE void bringToFront(const QString& activationToken = {});
    /// Tells someone who is elsewhere that the main window needs them.
    void askForAttention();
    /// A command shows something in the main window. Someone who is in another app or in Notes stays there.
    void answerShowRequest();

    [[nodiscard]] bool modalOpen() const { return !m_modals.isEmpty(); }
    Q_INVOKABLE void setModalVisible(QObject* modal, bool visible);
    void dismissDialogs();

signals:
    void watchingChanged();
    void onScreenChanged();
    void notesOnTopChanged();
    void modalOpenChanged();
    void dialogsDismissed();

private:
    QSettings& m_settings;
    WindowPlace m_mainPlace;
    WindowPlace m_notesPlace;
    QPointer<QWindow> m_main;
    QPointer<QWindow> m_notes;
    bool m_notesOnTop;
    QHash<QObject*, QMetaObject::Connection> m_modals;
};

}
