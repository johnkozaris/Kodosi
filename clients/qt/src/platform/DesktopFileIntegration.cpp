#include "platform/DesktopFileIntegration.hpp"
#include <QClipboard>
#include <QDesktopServices>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QGuiApplication>
#include <QSaveFile>
#include <QStandardPaths>
#include <QWindow>
#ifdef Q_OS_WIN
#include <QProcess>
#else
#include <QDBusConnection>
#include <QDBusError>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDebug>
#endif

using namespace Qt::StringLiterals;

namespace kodosi {

DesktopFileIntegration::~DesktopFileIntegration()
{
    delete m_dialog.data();
}

bool DesktopFileIntegration::busy() const
{
    return m_dialog;
}

void DesktopFileIntegration::setTransientParent(QWindow* window)
{
    m_window = window;
}

void DesktopFileIntegration::setNotesWindow(QWindow* window)
{
    m_notesWindow = window;
}

QString DesktopFileIntegration::here(const QString& path)
{
    const QFileInfo info(path);
    // An address is no path, although Windows reads the first letter of one as a drive.
    const bool plain = QDir::isAbsolutePath(path) && !path.contains(QChar::Null) && QUrl(path).scheme().size() <= 1;
    return plain && info.isReadable() && (info.isDir() ? info.isExecutable() : info.isFile()) ? info.canonicalFilePath() : QString {};
}

QFileDialog* DesktopFileIntegration::makeDialog(const QString& title, const QString& directoryPurpose)
{
    if (m_dialog) {
        emit failed(directoryPurpose.isEmpty() ? tr("A file dialog is already open.") : tr("A folder picker is already open."));
        return nullptr;
    }
    m_dialog = new QFileDialog;
    m_directoryPurpose = directoryPurpose;
    m_dialog->setWindowTitle(title);
    m_dialog->setAccessibleName(title);
    m_dialog->setSupportedSchemes({ u"file"_s });
    m_dialog->setWindowModality(Qt::ApplicationModal);
    return m_dialog;
}

void DesktopFileIntegration::present(QFileDialog* dialog, QWindow* over, Picked picked)
{
    connect(dialog, &QDialog::finished, this, [this, dialog, picked = std::move(picked)](int result) {
        const auto urls = result == QDialog::Accepted ? dialog->selectedUrls() : QList<QUrl> {};
        dialog->deleteLater();
        m_dialog.clear();
        m_directoryPurpose.clear();
        emit busyChanged();
        picked(urls);
    });
    dialog->setAttribute(Qt::WA_NativeWindow);
    if (dialog->windowHandle() && over)
        dialog->windowHandle()->setTransientParent(over);
    dialog->show();
    emit busyChanged();
}

bool DesktopFileIntegration::requestDirectory(const QString& purpose, const QString& initial)
{
    auto* dialog = makeDialog(tr("Choose a folder"), purpose);
    if (!dialog)
        return false;
    dialog->setFileMode(QFileDialog::Directory);
    dialog->setOption(QFileDialog::ShowDirsOnly, true);
    const auto path = here(initial);
    dialog->setDirectory(path.isEmpty() ? QDir::homePath() : path);
    present(dialog, m_window, [this, purpose](const QList<QUrl>& urls) {
        if (urls.isEmpty())
            return;
        const auto selected = here(urls.first().toLocalFile());
        if (!QFileInfo(selected).isDir())
            emit failed(tr("Choose a readable local folder."));
        else
            emit directoryPicked(purpose, selected);
    });
    return true;
}

void DesktopFileIntegration::cancelDirectory(const QString& purpose)
{
    if (m_dialog && purpose == m_directoryPurpose)
        m_dialog->reject();
}

bool DesktopFileIntegration::requestFiles(const QString& sessionId)
{
    return pickFiles(tr("Add files to the canvas"), true, [this, sessionId](const QList<QUrl>& files) {
        if (!files.isEmpty())
            emit filesPicked(sessionId, files);
    });
}

bool DesktopFileIntegration::requestPageFiles(const QString& sessionId, const QString& chooser, bool several)
{
    return pickFiles(tr("Choose files for this page"), several,
        [this, sessionId, chooser](const QList<QUrl>& files) { emit pageFilesPicked(sessionId, chooser, files); });
}

bool DesktopFileIntegration::requestDosiFiles(quint64 draftVersion)
{
    return pickFiles(QCoreApplication::translate("DosiComposer", "Attach files"), true,
        [this, draftVersion](const QList<QUrl>& files) { emit dosiFilesPicked(files, draftVersion); });
}

bool DesktopFileIntegration::requestNoteFiles(bool markdown, int most)
{
    return pickFiles(markdown ? tr("Import Markdown") : QCoreApplication::translate("DosiComposer", "Attach files"), true,
        [this, markdown, most](const QList<QUrl>& files) { emit noteFilesPicked(markdown, most, files); },
        markdown ? QStringList { u"text/markdown"_s, u"text/plain"_s } : QStringList {}, m_notesWindow);
}

bool DesktopFileIntegration::pickFiles(const QString& title, bool several, Picked picked, const QStringList& kinds, QWindow* over)
{
    auto* dialog = makeDialog(title);
    if (!dialog)
        return false;
    dialog->setFileMode(several ? QFileDialog::ExistingFiles : QFileDialog::ExistingFile);
    if (!kinds.isEmpty())
        dialog->setMimeTypeFilters(kinds);
    dialog->setDirectory(QDir::homePath());
    present(dialog, over ? over : m_window.data(), std::move(picked));
    return true;
}

bool DesktopFileIntegration::openPath(const QString& path)
{
    const auto file = here(path);
    if (!file.isEmpty() && QDesktopServices::openUrl(QUrl::fromLocalFile(file)))
        return true;
    emit failed(file.isEmpty() ? tr("This local file or folder is missing, or Kodosi cannot open it.")
                               : tr("No application could open this file."));
    return false;
}

void DesktopFileIntegration::showInFolder(const QString& path)
{
    const auto file = here(path);
    if (file.isEmpty()) {
        emit failed(tr("This local file or folder is missing, or Kodosi cannot open it."));
        return;
    }
    const auto folder = QFileInfo(file).absolutePath();
#ifdef Q_OS_WIN
    QProcess explorer;
    explorer.setProgram(u"explorer.exe"_s);
    explorer.setNativeArguments(u"/select,\"%1\""_s.arg(QDir::toNativeSeparators(file)));
    if (!explorer.startDetached())
        openPath(folder);
#else
    const auto openFolder = [this, folder](const QString& reason) {
        qInfo().noquote() << "the file manager did not show the file, so its folder opens:" << reason;
        openPath(folder);
    };
    auto call = QDBusMessage::createMethodCall(u"org.freedesktop.FileManager1"_s,
        u"/org/freedesktop/FileManager1"_s, u"org.freedesktop.FileManager1"_s,
        u"ShowItems"_s);
    call << QStringList { QUrl::fromLocalFile(file).toString(QUrl::FullyEncoded) } << QString();
    auto* pending = new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(call), this);
    connect(pending, &QDBusPendingCallWatcher::finished, this, [openFolder](QDBusPendingCallWatcher* answer) {
        answer->deleteLater();
        if (answer->isError())
            openFolder(answer->error().message());
    });
#endif
}

void DesktopFileIntegration::saveCopy(const QString& name, const QByteArray& content)
{
    save(name, content, m_window);
}

void DesktopFileIntegration::saveEncodedCopy(const QString& name, const QString& base64)
{
    save(name, QByteArray::fromBase64(base64.toLatin1()), m_notesWindow ? m_notesWindow : m_window);
}

void DesktopFileIntegration::save(const QString& name, const QByteArray& content, QWindow* over)
{
    auto* dialog = makeDialog(tr("Save a copy"));
    if (!dialog)
        return;
    dialog->setAcceptMode(QFileDialog::AcceptSave);
    dialog->setFileMode(QFileDialog::AnyFile);
    dialog->setDirectory(QStandardPaths::writableLocation(QStandardPaths::DownloadLocation));
    dialog->selectFile(QFileInfo(name).fileName());
    present(dialog, over, [this, content](const QList<QUrl>& urls) {
        if (urls.size() != 1 || !urls.first().isLocalFile())
            return;
        QSaveFile file(urls.first().toLocalFile());
        if (!file.open(QIODevice::WriteOnly) || file.write(content) != content.size() || !file.commit())
            emit failed(tr("Kodosi could not save the copy."));
    });
}

void DesktopFileIntegration::copyText(const QString& text)
{
    QGuiApplication::clipboard()->setText(text);
}

bool DesktopFileIntegration::openWebUrl(const QString& value)
{
    const QUrl url(value, QUrl::StrictMode);
    const bool local = url.scheme() == "http"_L1
        && (url.host() == "127.0.0.1"_L1 || url.host() == "localhost"_L1 || url.host() == "::1"_L1);
    // The engine checks the address before it tells it. This is the app's own door to the system, which opens files and
    // other programs for other kinds of address: only https, or http on this computer, without a name and password.
    if (!url.isValid() || (url.scheme() != "https"_L1 && !local) || url.host().isEmpty() || !url.userInfo().isEmpty())
        return false;
    if (QDesktopServices::openUrl(url))
        return true;
    emit failed(tr("The browser could not open the sign-in address."));
    return false;
}

}
