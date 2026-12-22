#pragma once

#include <QMimeData>
#include <QPointer>
#include <QtEndian>

namespace kodosi::clipboard {

inline const auto kdeHint = QStringLiteral("x-kde-passwordManagerHint");
#ifdef Q_OS_WIN
inline const auto exclude = QStringLiteral("ExcludeClipboardContentFromMonitorProcessing");
inline const auto history = QStringLiteral("CanIncludeInClipboardHistory");
inline const auto cloud = QStringLiteral("CanUploadToCloudClipboard");
#endif

inline void markPrivate(QMimeData& data)
{
#ifdef Q_OS_WIN
    const auto format = [](const QString& name) {
        return QStringLiteral("application/x-qt-windows-mime;value=\"%1\"").arg(name);
    };
    data.setData(format(exclude), QByteArrayLiteral("1"));
    const QByteArray disallow(4, '\0');
    data.setData(format(history), disallow);
    data.setData(format(cloud), disallow);
#else
    data.setData(kdeHint, QByteArrayLiteral("secret"));
#endif
}

// Native clipboard reads may run a nested event loop that replaces the offer.
inline QString shareableText(const QPointer<const QMimeData>& data)
{
    if (!data)
        return {};
    const auto formats = data->formats();
    if (formats.contains(kdeHint))
        return {};
#ifdef Q_OS_WIN
    for (const auto& format : formats) {
        if (!data || format.contains(exclude) || format.contains(QStringLiteral("Clipboard Viewer Ignore")))
            return {};
        if (format.contains(history) || format.contains(cloud)) {
            const auto value = data->data(format);
            if (value.size() < 4 || qFromLittleEndian<quint32>(value.constData()) != 1)
                return {};
        }
    }
#endif
    return data ? data->text() : QString {};
}

}
