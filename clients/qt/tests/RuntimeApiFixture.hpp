#pragma once
#include "runtime/RuntimeBridge.hpp"
#include <QByteArray>
#include <QStringList>
#include <kodosi_runtime.h>
#include <optional>
#include <utility>

namespace runtime_fixture {
inline kodosi_callbacks_t callbacks {};
inline void* userdata = nullptr;
inline QByteArray lastCommand;
inline bool allowStart = false;
inline std::optional<kodosi_start_failure_t> startFailure;
inline int hostStops = 0;
inline QStringList videoCalls;
/// What the runtime says, with the pipe that a frame comes through.
inline QList<std::pair<QByteArray, QByteArray>> events;
inline void sendEvent(const QByteArray& event, const QByteArray& pipe = {})
{
    events.append({ pipe, event });
    if (callbacks.on_events)
        callbacks.on_events(userdata);
}
inline void reset()
{
    callbacks = {};
    userdata = nullptr;
    lastCommand.clear();
    events.clear();
    allowStart = false;
    startFailure.reset();
    hostStops = 0;
    videoCalls.clear();
}
}
