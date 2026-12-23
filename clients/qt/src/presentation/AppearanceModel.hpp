#pragma once

#include <QFont>
#include <QObject>
#include <QString>

namespace kodosi {

class DesktopSettings;

/// How the app looks, from what the person chose and what the system says.
class AppearanceModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool dark READ dark NOTIFY changed FINAL)
    Q_PROPERTY(QString terminalLook READ terminalLook NOTIFY changed FINAL)
    Q_PROPERTY(bool reduceMotion READ reduceMotion NOTIFY changed FINAL)
    Q_PROPERTY(bool systemReducesMotion READ systemReducesMotion NOTIFY changed FINAL)
    Q_PROPERTY(qreal textScale READ textScale NOTIFY changed FINAL)
    Q_PROPERTY(QString fontFamily READ fontFamily NOTIFY changed FINAL)
    Q_PROPERTY(QString initialsFamily MEMBER m_initialsFamily CONSTANT FINAL)

public:
    explicit AppearanceModel(DesktopSettings& settings);

    [[nodiscard]] bool dark() const;
    [[nodiscard]] QString terminalLook() const;
    [[nodiscard]] bool reduceMotion() const;
    [[nodiscard]] bool systemReducesMotion() const;
    [[nodiscard]] qreal textScale() const;
    [[nodiscard]] QString fontFamily() const;

    /// A number between 0 and the count that is the same for a key on every computer.
    Q_INVOKABLE [[nodiscard]] static int stableIndex(const QString& key, int count);
    Q_INVOKABLE [[nodiscard]] static int stableBits(const QString& key);

    static QString loadFont(const QString& path);

signals:
    void changed();

private:
    DesktopSettings& m_settings;
    const QFont m_systemFont;
    const QString m_kodosiFamily;
    QString m_initialsFamily;

    void follow();
};

}
