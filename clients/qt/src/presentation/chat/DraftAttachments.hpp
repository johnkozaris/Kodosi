#pragma once

#include <QList>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QUrl>
#include <QVariantList>

#include <functional>
#include <memory>
#include <optional>

class QFileInfo;
class QIODevice;
class QMimeData;

namespace kodosi {

/// The pictures and files of a message that is not sent yet. A picture is made ready when it is added, so its size
/// counts as it will be sent. A file that Kodosi cannot read does not cost the others.
class DraftAttachments : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList pictures READ pictures NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList files READ files NOTIFY changed FINAL)
    Q_PROPERTY(int preparing READ preparing NOTIFY changed FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY changed FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY changed FINAL)
    Q_PROPERTY(quint64 version READ version NOTIFY changed FINAL)

public:
    struct Contents {
        QStringList pictures;
        QStringList files;

        bool operator==(const Contents&) const = default;
    };

    using QObject::QObject;
    ~DraftAttachments() override;

    [[nodiscard]] QVariantList pictures() const;
    [[nodiscard]] QVariantList files() const;
    [[nodiscard]] int preparing() const { return static_cast<int>(m_waiting.size()); }
    [[nodiscard]] bool empty() const { return m_pictures.isEmpty() && m_waiting.isEmpty() && m_files.isEmpty(); }
    [[nodiscard]] bool sending() const { return m_sending; }
    /// A new number retires what someone still picks for the draft that left.
    [[nodiscard]] quint64 version() const { return m_version; }
    [[nodiscard]] Contents contents() const;

    Q_INVOKABLE void addFiles(const QList<QUrl>& files);
    Q_INVOKABLE bool paste();
    Q_INVOKABLE bool canAddInk(const QString& encoded) const;
    Q_INVOKABLE bool addInk(const QString& encoded);
    Q_INVOKABLE void removePicture(int index);
    Q_INVOKABLE void removeFile(int index);

    /// What the box holds goes with a message. It stays in the box until the receipt.
    void beginSend();
    void endSend(bool accepted);
    void clear();

signals:
    void changed();
    /// Says why something was not taken. Empty when the person tries again.
    void refused(const QString& reason);

private:
    struct Picture {
        QString file;
        qint64 bytes = 0;
        QString thumbnail;
    };
    struct File {
        QString path;
        QString name;
        qint64 bytes = 0;
    };
    struct Waiting {
        std::function<std::unique_ptr<QIODevice>()> open;
        QString file;
    };

    [[nodiscard]] static std::optional<Picture> ready(QIODevice& source, const QString& file);
    [[nodiscard]] bool add(const QMimeData& mime);
    [[nodiscard]] bool takes(qint64 bytes);
    [[nodiscard]] QByteArray inkFor(const QString& encoded) const;
    [[nodiscard]] qint64 bytes() const;
    void attach(const QFileInfo& file);
    void prepare(Waiting waiting);
    void prepareNext();
    void take(const std::optional<Picture>& picture, const QString& file);

    QList<Picture> m_pictures;
    QList<Waiting> m_waiting;
    QList<File> m_files;
    Contents m_sent;
    bool m_sending = false;
    quint64 m_version = 0;
};

}
