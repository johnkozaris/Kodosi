#pragma once

#include <QString>

#include <optional>

namespace kodosi {

/// A key as a page in the browser and a Windows desktop name it.
struct ViewerKey {
    QString code;
    QString named;
    int windows = 0;
};

[[nodiscard]] std::optional<ViewerKey> viewerKey(int key);
[[nodiscard]] int viewerModifiers(int modifiers);

}
