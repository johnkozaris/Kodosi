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
    /// The person can open the page of Notes on this computer.
    Q_PROPERTY(bool offered READ offered NOTIFY notebookChanged FINAL)
    Q_PROPERTY(qulonglong notebook READ notebook NOTIFY notebookChanged FINAL)

public:
    /// `drawn` says that this computer can show the page.
    Notes(CommandSink& commands, bool drawn);

    [[nodiscard]] bool open() const { return m_notebook.has_value(); }
    [[nodiscard]] bool offered() const { return m_drawn && open(); }
    [[nodiscard]] qulonglong notebook() const { return m_notebook.value_or(0); }

    Q_INVOKABLE void send(qulonglong notebook, const QString& frame);
    Q_INVOKABLE void add(const QString& words);
    /// A file with more than `most` bytes goes by its name only, unless it is a picture.
    void read(bool markdown, int most, const QList<QUrl>& files);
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
    const bool m_drawn;
    std::optional<qulonglong> m_notebook;
};

}
