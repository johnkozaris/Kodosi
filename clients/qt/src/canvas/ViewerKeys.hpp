#pragma once

#include <QString>

#include <optional>

namespace kodosi {

/// A key as a page in the browser names it.
struct ViewerKey {
    QString code;
    QString named;
};

[[nodiscard]] std::optional<ViewerKey> viewerKey(int key);
[[nodiscard]] int viewerModifiers(int modifiers);

}
