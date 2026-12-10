pragma ComponentBehavior: Bound

import QtQuick
import app.kourier

// The moving preview while the pointer rests on a video: no item until then (a chat holds many
// pictures), made over `target` after a moment and removed when the pointer leaves.
QtObject {
    id: root

    required property Item target
    required property real attachment
    // The pointer is over a video that is here and has its still frame.
    property bool wanted: false
    property bool crop: false
    property VideoStrip preview: null

    property Timer delay: Timer {
        interval: 400
        running: root.wanted && root.preview === null
        onTriggered: root.preview = root.make.createObject(root.target, {
            "attachment": root.attachment,
            "crop": root.crop
        }) as VideoStrip
    }

    property Component make: Component {
        VideoStrip {
            anchors.fill: parent
        }
    }

    function end(): void {
        if (root.preview !== null) {
            root.preview.destroy();
            root.preview = null;
        }
    }

    onWantedChanged: {
        if (!root.wanted) {
            root.end();
        }
    }
    // A tile of an album is reused by its place: another video, another preview.
    onAttachmentChanged: root.end()
    Component.onDestruction: root.end()
}
