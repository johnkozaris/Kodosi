#pragma once

#include "runtime/CommandSink.hpp"

#include <QList>
#include <QObject>
#include <QString>
#include <QUrl>

#include <optional>

namespace kodosi {

/// The line between the page of Notes and the notebook that the runtime keeps.
class Notes final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool open READ open NOTIFY notebookChanged FINAL)
    Q_PROPERTY(qulonglong notebook READ notebook NOTIFY notebookChanged FINAL)

public:
    explicit Notes(CommandSink& commands);

    [[nodiscard]] bool open() const { return m_notebook.has_value(); }
    [[nodiscard]] qulonglong notebook() const { return m_notebook.value_or(0); }

    Q_INVOKABLE void send(qulonglong notebook, const QString& frame);
    Q_INVOKABLE void add(const QString& words);
    void read(bool markdown, const QList<QUrl>& files);
    /// No notebook is open while the runtime is stopped.
    void reset() { turn(std::nullopt); }

signals:
    void received(const QString& frame);
    void filesRead(bool markdown, const QString& files);
    /// The host is another one, or came back. The page opens its notebook again.
    void lost();
    void notebookChanged();

private:
    void turn(std::optional<qulonglong> notebook);

    CommandSink& m_commands;
    std::optional<qulonglong> m_notebook;
};

}
