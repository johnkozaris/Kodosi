#include "platform/DesktopFileIntegration.hpp"

#include <QDesktopServices>
#include <QFile>
#include <QTemporaryDir>
#include <QtTest/QTest>

using namespace Qt::StringLiterals;

class DesktopFilesTest final : public QObject {
    Q_OBJECT

public slots:
    void open(const QUrl& url) { m_opened.append(url); }

private:
    QList<QUrl> m_opened;

private slots:
    void onlyAFileThatIsHereAndASafeAddressOpenOutsideTheApp()
    {
        QTemporaryDir directory;
        const auto path = directory.filePath(u"provider-config.json"_s);
        QFile file(path);
        QVERIFY(file.open(QIODevice::WriteOnly));
        file.close();
        for (const auto& scheme : { u"file"_s, u"http"_s, u"https"_s })
            QDesktopServices::setUrlHandler(scheme, this, "open");
        kodosi::DesktopFileIntegration files;
        const auto signIn = u"http://127.0.0.1:18080/realms/kodosi/auth"_s;
        QVERIFY(files.openPath(path) && files.openWebUrl(signIn));
        for (const auto& address : { u"https://example.com/config"_s, directory.filePath(u"missing"_s) })
            QVERIFY(!files.openPath(address));
        for (const auto& address : { u"file:///tmp/example"_s, u"https://user:password@example.com"_s, u"http://example.com/auth"_s })
            QVERIFY(!files.openWebUrl(address));
        QCOMPARE(m_opened, (QList<QUrl> { QUrl::fromLocalFile(path), QUrl(signIn) }));
    }
};
QTEST_MAIN(DesktopFilesTest)
#include "tst_desktop_file_integration.moc"
