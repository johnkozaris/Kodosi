#pragma once

#include <QObject>
#include <QPointer>
#include <QString>
#include <QStringList>
#include <QUrl>

#include <functional>

class QFileDialog;
class QWindow;

namespace kodosi {

/// The files and addresses of this computer that a person picks, saves or opens in another app.
class DesktopFileIntegration final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged FINAL)

public:
    using QObject::QObject;
    ~DesktopFileIntegration() override;

    [[nodiscard]] bool busy() const { return m_dialog; }
    void setTransientParent(QWindow* window) { m_window = window; }
    void setNotesWindow(QWindow* window) { m_notesWindow = window; }

    Q_INVOKABLE bool requestDirectory(const QString& purpose, const QString& initialDirectory = {});
    Q_INVOKABLE void cancelDirectory(const QString& purpose);
    Q_INVOKABLE bool requestFiles(const QString& sessionId);
    Q_INVOKABLE bool requestDosiFiles(quint64 draftVersion);
    Q_INVOKABLE bool requestPageFiles(const QString& sessionId, const QString& chooser, bool several);
    Q_INVOKABLE bool requestNoteFiles(bool markdown);
    void saveCopy(const QString& name, const QByteArray& content);
    Q_INVOKABLE void saveEncodedCopy(const QString& name, const QString& base64);

    Q_INVOKABLE [[nodiscard]] bool isHere(const QString& path) const { return !here(path).isEmpty(); }
    Q_INVOKABLE bool openPath(const QString& path);
    Q_INVOKABLE void showInFolder(const QString& path);
    Q_INVOKABLE bool openWebUrl(const QString& url);
    Q_INVOKABLE void copyText(const QString& text);

signals:
    void busyChanged();
    /// Something could not be done, and a person should read it.
    void failed(const QString& message);
    void directoryPicked(const QString& purpose, const QString& path);
    void filesPicked(const QString& sessionId, const QList<QUrl>& files);
    void dosiFilesPicked(const QList<QUrl>& files, quint64 draftVersion);
    void pageFilesPicked(const QString& sessionId, const QString& chooser, const QList<QUrl>& files);
    void noteFilesPicked(bool markdown, const QList<QUrl>& files);

private:
    using Picked = std::function<void(const QList<QUrl>& files)>;

    QPointer<QFileDialog> m_dialog;
    QString m_directoryPurpose;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_notesWindow;

    /// The path of a file or a folder that this computer can read, without links. Empty when there is none.
    [[nodiscard]] static QString here(const QString& path);
    [[nodiscard]] QFileDialog* makeDialog(const QString& title, const QString& directoryPurpose = {});
    void present(QFileDialog* dialog, QWindow* over, Picked picked);
    bool pickFiles(const QString& title, bool several, Picked picked, const QStringList& kinds = {}, QWindow* over = nullptr);
    void save(const QString& name, const QByteArray& content, QWindow* over);
};

}
