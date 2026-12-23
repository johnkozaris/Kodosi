pragma Singleton

import QtQuick

QtObject {
    /// Where an item stands in one of those around it. A binding that asks hears of every move on the way up.
    function within(item: Item, around: Item): point {
        let x = 0;
        let y = 0;
        for (let at = item; at && at !== around; at = at.parent) {
            x += at.x;
            y += at.y;
        }
        return Qt.point(x, y);
    }
}
