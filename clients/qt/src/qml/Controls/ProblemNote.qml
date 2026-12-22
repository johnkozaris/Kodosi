import Kodosi 1.0
import QtQuick

/// Says in place what went wrong. It takes no room while nothing did.
PlainLabel {
    visible: text.length > 0
    wrapMode: Text.WordWrap
    padding: 10
    leftPadding: 12
    background: Raised { radius: KodosiTheme.radiusMd }
}
