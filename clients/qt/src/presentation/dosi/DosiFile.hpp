#pragma once

#include <QJsonObject>
#include <QObject>
#include <QString>

#include <optional>

namespace kodosi {
class DosiModel;

class DosiFile final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString name READ name CONSTANT FINAL)
    Q_PROPERTY(QString text READ text WRITE setText NOTIFY changed FINAL)
    Q_PROPERTY(bool edited READ edited NOTIFY changed FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY changed FINAL)
    Q_PROPERTY(bool dirty READ dirty NOTIFY changed FINAL)
    Q_PROPERTY(bool saving READ saving NOTIFY changed FINAL)
    Q_PROPERTY(QString message READ message NOTIFY changed FINAL)

public:
    DosiFile(DosiModel& owner, QString name);

    QString name() const { return m_name; }
    QString text() const { return m_text; }
    void setText(const QString& text);
    bool edited() const { return m_stored && m_stored->edited; }
    bool loaded() const { return m_stored.has_value(); }
    bool dirty() const { return m_stored && (!m_problem.isEmpty() || m_text != m_stored->text); }
    bool saving() const { return m_saving; }
    QString message() const { return m_message.isEmpty() ? m_problem : m_message; }

    Q_INVOKABLE void load(bool discardEdits = false);
    Q_INVOKABLE void save();
    Q_INVOKABLE void restore();

signals:
    void changed();

private:
    friend class DosiModel;
    DosiModel& m_owner;
    const QString m_name;
    QString m_text;
    struct Stored {
        QString text;
        QString revision;
        bool edited;
    };
    std::optional<Stored> m_stored;
    QString m_request;
    QString m_message;
    QString m_problem;
    bool m_saving = false;

    void submit(QJsonValue text);
    void finish(const QJsonObject& event, const QString& submitted);
    void clear();
};

}
