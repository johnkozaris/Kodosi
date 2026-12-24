#pragma once

#include <QCoreApplication>
#include <QJsonObject>
#include <QString>
#include <QStringList>
#include <QVariantMap>

namespace kodosi {

/// A path of Windows with slashes, as Qt writes it. Others stay as they are.
[[nodiscard]] QString withSlashes(QString path);

/// A session as the runtime describes it, and what the views show of it.
struct Session {
    Q_DECLARE_TR_FUNCTIONS(kodosi::Session)

public:
    QString id;
    QString incarnationId;
    QString name;
    QString kind;
    QString status;
    QString connectionState;
    QString message;
    QString program;
    /// What the session waits for, and the words that say it.
    QString waiting;
    QString attentionText;
    QString workingDirectory;
    QString repositoryDirectory;
    QString ownerUserId;
    QString ownerName;
    QString hostDeviceId;
    QString hostName;
    QString projectId;
    QStringList sharedWith;
    QString restoredFrom;
    QJsonObject canvas;
    /// What the runtime says of it.
    QJsonObject entry;
    bool isOwner = false;
    bool attention = false;
    bool unread = false;
    bool hidden = false;
    bool dosi = false;
    /// What a person can do with it, as the runtime says: open it, type in it, and let an agent work with its windows.
    bool canOpen = false;
    bool canControl = false;
    bool hasPrivateDesktop = false;
    /// The computer that it runs on, as a person calls it.
    QString hostLabel;
    /// What the views show of it.
    QVariantMap fields;

    [[nodiscard]] static Session read(const QJsonObject& entry);

    [[nodiscard]] bool local() const;
    [[nodiscard]] bool blocked() const;
    [[nodiscard]] bool closing() const;
    [[nodiscard]] bool away() const;
    /// It runs on another computer that this one can connect to.
    [[nodiscard]] bool connectable() const { return !local() && !blocked() && live(); }
    /// Its terminal reaches this computer.
    [[nodiscard]] bool connected() const;

    /// What a sign says in words.
    [[nodiscard]] static QString signLabel(const QString& form);
    [[nodiscard]] static QString folderName(const QString& path);

private:
    [[nodiscard]] bool live() const;
};

}
