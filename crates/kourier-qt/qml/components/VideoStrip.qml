pragma ComponentBehavior: Bound

import QtQuick

// The moving preview of a downloaded video, over its still frame: the provider's row of frames
// (`image://kourier/strip/…`), one shown at a time, silent. Nothing shows until the row is made
// (it takes seconds for a large video), and nothing at all when it cannot be.
Item {
    id: root

    required property real attachment
    // Fill the item and cut what sticks out (a square tile), else the whole picture.
    property bool crop: false
    // The pictures in the row (`STRIP_FRAMES` of the core).
    readonly property int frames: 8
    property int frame: 0
    // (A row that could not be made arrives as one clear pixel.)
    readonly property bool ready: row.status === Image.Ready && row.implicitWidth > 1

    readonly property real frameW: row.implicitWidth / root.frames
    readonly property real frameH: row.implicitHeight
    readonly property real factor: root.frameW > 0 && root.frameH > 0 ? (root.crop ? Math.max(root.width / root.frameW, root.height / root.frameH) : Math.min(root.width / root.frameW, root.height / root.frameH)) : 0

    objectName: "videoStrip"

    Item {
        anchors.centerIn: parent
        // A pixel of rounding is the picture's own, not a line of the still beside it.
        width: Math.min(root.width, Math.ceil(root.frameW * root.factor))
        height: Math.min(root.height, Math.ceil(root.frameH * root.factor))
        clip: true
        visible: root.ready

        Image {
            id: row
            source: "image://kourier/strip/" + root.attachment
            asynchronous: true
            smooth: true
            width: root.frameW * root.factor * root.frames
            height: root.frameH * root.factor
            x: (parent.width - root.frameW * root.factor) / 2 - root.frame * root.frameW * root.factor
            y: (parent.height - row.height) / 2
        }
    }

    Timer {
        interval: 600
        repeat: true
        running: root.ready
        onTriggered: root.frame = (root.frame + 1) % root.frames
    }
}
