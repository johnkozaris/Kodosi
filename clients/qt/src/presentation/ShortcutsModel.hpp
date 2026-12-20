#pragma once

#include <QKeyCombination>
#include <QKeySequence>
#include <QList>
#include <QObject>
#include <QSettings>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include <memory>

class QKeyEvent;

namespace kodosi {

/// Every command of the app, with its name and its keys. The keys, Go to and the menus all name a command here.
class ShortcutsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap titles READ titles CONSTANT FINAL)
    Q_PROPERTY(QVariantMap keys READ keys NOTIFY keysChanged FINAL)
    Q_PROPERTY(QVariantMap hints READ hints NOTIFY keysChanged FINAL)
    Q_PROPERTY(QVariantList rows READ rows NOTIFY keysChanged FINAL)
    Q_PROPERTY(QVariantList bindings READ bindings NOTIFY keysChanged FINAL)
    Q_PROPERTY(bool changed READ changed NOTIFY keysChanged FINAL)

public:
    explicit ShortcutsModel(std::unique_ptr<QSettings> settings, QObject* parent = nullptr);

    [[nodiscard]] QVariantMap titles() const;
    [[nodiscard]] QVariantMap keys() const;
    [[nodiscard]] QVariantMap hints() const;
    [[nodiscard]] QVariantList rows() const;
    /// What the window listens for: a command, its digit for "Session 1 to 9", and the keys that run it.
    [[nodiscard]] QVariantList bindings() const;
    [[nodiscard]] bool changed() const;
    /// The keys a terminal leaves to the app.
    [[nodiscard]] QList<QKeySequence> taken() const;

    Q_INVOKABLE QString bind(const QString& action, const QString& sequence, const QString& old = {});
    Q_INVOKABLE void remove(const QString& action, const QString& sequence);
    Q_INVOKABLE void reset();
    [[nodiscard]] static QString sequence(const QKeyEvent& event);
    [[nodiscard]] static QString sequence(QKeyCombination pressed, const QList<QKeyCombination>& possible);

signals:
    void keysChanged();

private:
    struct Binding;

    std::unique_ptr<QSettings> m_settings;

    [[nodiscard]] QStringList keysOf(const QString& action) const;
    [[nodiscard]] QList<Binding> bound() const;
    void store(const QString& action, const QStringList& keys);
};

}
