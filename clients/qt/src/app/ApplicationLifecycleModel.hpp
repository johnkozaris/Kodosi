#pragma once

#include "runtime/RuntimeBridge.hpp"

#include <QObject>
#include <QString>

#include <functional>
#include <optional>

namespace kodosi {

/// Starts the runtime, starts it again when it stopped, restarts the app for an update, and quits it.
class ApplicationLifecycleModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(State state READ state NOTIFY stateChanged FINAL)
    Q_PROPERTY(QString errorText READ errorText NOTIFY stateChanged FINAL)
    /// A host of an earlier version still runs.
    Q_PROPERTY(bool hostOutdated READ hostOutdated NOTIFY stateChanged FINAL)
    Q_PROPERTY(int hostSessions READ hostSessions NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool hostForeground READ hostForeground NOTIFY hostForegroundChanged FINAL)
    Q_PROPERTY(bool updateInstalled READ updateInstalled NOTIFY updateInstalledChanged FINAL)
    /// How many sessions a restart would stop.
    Q_PROPERTY(int restartStops MEMBER m_restartStops NOTIFY restartStopsChanged FINAL)
    /// How many pages still keep what the person wrote last.
    Q_PROPERTY(int writing MEMBER m_writing NOTIFY writingChanged FINAL)

public:
    enum class State { Starting, Ready, Failed };
    Q_ENUM(State)

    explicit ApplicationLifecycleModel(RuntimeBridge& runtime);

    [[nodiscard]] State state() const { return m_state; }
    [[nodiscard]] QString errorText() const { return m_errorText; }
    [[nodiscard]] bool hostOutdated() const { return m_outdatedHost.has_value(); }
    [[nodiscard]] int hostSessions() const { return m_outdatedHost ? static_cast<int>(m_outdatedHost->terminals) : 0; }
    [[nodiscard]] bool hostForeground() const { return m_outdatedHost ? m_outdatedHost->foreground : m_runtime.hostForeground(); }
    [[nodiscard]] bool updateInstalled() const { return m_updateInstalled; }
    [[nodiscard]] bool restartRequested() const { return m_restart == Restart::Manual || restartsQuietly(); }
    [[nodiscard]] bool restartsQuietly() const { return m_restart == Restart::Quiet; }

    /// Whether nobody would notice a restart now.
    void setQuietRestartCheck(std::function<bool()> check) { m_locallyQuiet = std::move(check); }
    /// Whether the installed update is still there.
    void setUpdateCheck(std::function<bool()> check) { m_updateCheck = std::move(check); }
    void setUpdatesAutomatically(bool automatic);
    void setUpdateInstalled(bool installed);
    /// A start of another version of the app found this one.
    void offerRestart(const QString& launched, const QString& running);

    void start();
    void stop();
    /// All pages keep what the person wrote last, and `then` follows, after two seconds at the most.
    void finishWriting(std::function<void()> then);
    Q_INVOKABLE void quit();
    Q_INVOKABLE void retry();
    Q_INVOKABLE void restartHost();
    Q_INVOKABLE void restart() { requestRestart(false); }

signals:
    void stateChanged();
    void hostForegroundChanged();
    void updateInstalledChanged();
    void restartStopsChanged();
    void restartOffered();
    void finishing();
    void writingChanged();

private:
    enum class Restart { Idle, Checking, Manual, Quiet };

    RuntimeBridge& m_runtime;
    State m_state = State::Starting;
    QString m_errorText;
    std::optional<OutdatedHost> m_outdatedHost;
    bool m_outdatedHostRestarted = false;
    /// The earlier host refused to stop although it runs no session. It records a meeting, for example.
    bool m_outdatedHostBusy = false;
    /// A later attempt, or the end of the app, takes the place of one that is underway.
    int m_attempt = 0;
    bool m_stopping = false;
    Restart m_restart = Restart::Idle;
    bool m_restartQuiet = false;
    int m_restartStops = 0;
    int m_writing = 0;
    bool m_updateInstalled = false;
    bool m_updatesAutomatically = true;
    std::function<bool()> m_locallyQuiet;
    std::function<bool()> m_updateCheck;

    void setState(State state, const QString& error = {});
    void finishStart(const RuntimeBridge::Started& result);
    void finishHostStop(HostStop result);
    void restartIfQuiet();
    void requestRestart(bool quiet);
    [[nodiscard]] static QString describe(const OutdatedHost& host);
};

}
