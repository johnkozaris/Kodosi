#pragma once

#include <QObject>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class CommandSink;
class DesktopStateModel;

/// The questions that Kodosi asks the owner before it gives anyone new access, in the order they came.
class SharingModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap question READ question NOTIFY questionChanged FINAL)

public:
    SharingModel(CommandSink& commands, DesktopStateModel& desktop);

    [[nodiscard]] QVariantMap question() const { return m_questions.value(0).toMap(); }
    Q_INVOKABLE void answer(const QString& approvalId, bool allow);
    void reset();

signals:
    void questionChanged();

private:
    CommandSink& m_commands;
    QVariantList m_questions;

    [[nodiscard]] qsizetype placeOf(const QString& approvalId) const;
    void forget(const QString& approvalId);
};
}
