#pragma once

#include <chrono>
#include <functional>
#include <memory>

namespace kodosi {

/// Tells whether nobody has touched this computer for a while.
class IdleWatch {
public:
    using Quiet = std::function<void(bool quiet)>;

    virtual ~IdleWatch() = default;
    virtual void watch(std::chrono::milliseconds quietTime) = 0;
};

/// In a file of its own, because the names of X11 do not go together with those of Qt.
[[nodiscard]] std::unique_ptr<IdleWatch> x11IdleWatch(IdleWatch::Quiet quiet);

}
